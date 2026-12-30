//! What the user opened has the keyboard as soon as it is there, and what an agent opened never takes it. Until then, what the
//! user presses is held for it: a command that is typed right after "New terminal" would go to the agent as a message.

use std::time::Duration;

use rune::time::SystemTime;
use rune::{Key, KeyEvent, Tx};
use types::Item;

use crate::kind::Kind;
use crate::{DisplayHost, term, web};

/// How long something may take to open, in seconds.
const OPENS: f64 = 10.0;
/// And to get the keyboard once it is there.
const TAKES: f64 = 1.0;

/// Whether a view has the keyboard: the answer of [`DisplayHost::focus`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// It isn't ready, and is asked again before the next frame.
    Later,
    /// It gets it with this frame.
    Has,
    /// It takes none.
    None,
}

/// What the user opened last, until it has the keyboard.
pub struct Opened {
    session: String,
    item: Item,
    until: f64,
    /// When they did, by the computer's clock, which a page of the web knows, too.
    since: SystemTime,
    /// What they pressed since.
    held: Vec<KeyEvent>,
    /// It is ready and was given the keyboard. Until that is so, it gets each key directly.
    ready: bool,
}

/// The user opened `item` on the display of `session`.
pub fn by_user<H: DisplayHost>(s: &mut H, session: &str, item: &Item) {
    let takes = match item {
        Item::Terminal { .. } | Item::Web { .. } => true,
        Item::File { path, .. } => s.edits(&(s.directory(session).unwrap_or_default(), path.clone())),
        _ => false,
    };
    let until = s.clock() + OPENS;
    // What they pressed while this was still made.
    let made = s.display_mut().opened.take().filter(|made| made.session == session && made.item == unnamed());
    let held = made.map(|made| made.held).unwrap_or_default();
    let opened =
        Opened { session: session.to_owned(), item: item.clone(), until, since: SystemTime::now(), held, ready: false };
    let state = s.display_mut();
    state.opened = takes.then_some(opened);
    // Whoever looks at a conversation may mean to write in that.
    let has_chats = matches!(item, Item::Chat { .. } | Item::Duel { .. });
    state.leaves_keyboard = (!takes && !has_chats).then_some(Leaves::ToAnyChat);
}

/// Its session, its tab, and what it is.
pub type Writable = (String, Option<String>, Item);

/// Closes the tab `tab` for the user. What comes to the front then may be what they type for next.
pub fn close<H: DisplayHost>(s: &mut H, session: &str, tab: &str) {
    s.display_mut().closes_over = Some(writable(s));
    crate::ask(s, session, crate::Ask::Close { tab: tab.to_owned() });
}

/// What they could write in when they closed a tab just now.
pub fn closed_over<H: DisplayHost>(s: &mut H) -> Option<Vec<Writable>> {
    s.display_mut().closes_over.take()
}

/// What the user sees on the display and could write in: pages, terminals and files with an editor or a page. A page can show a cursor
/// in a field of its own although it has no keyboard.
pub fn writable<H: DisplayHost>(s: &H) -> Vec<Writable> {
    let takes = |seen: &crate::Seen| match &seen.item {
        Item::Terminal { .. } | Item::Web { .. } => true,
        Item::File { path, .. } => {
            let file = (seen.directory.clone(), path.clone());
            s.edits(&file) || s.display().files.formatted(&file) == Some(Kind::Page)
        }
        _ => false,
    };
    crate::seen(s).into_iter().filter(takes).map(|seen| (seen.session, seen.tab, seen.item)).collect()
}

/// They closed a tab with `item`.
pub fn closed<H: DisplayHost>(s: &mut H, item: &Item) {
    let has_chats = matches!(item, Item::Chat { .. } | Item::Duel { .. });
    s.display_mut().leaves_keyboard = Some(if has_chats { Leaves::ToMainChat } else { Leaves::ToAnyChat });
}

/// The user just pressed something here that takes no keyboard, such as "×". It is still for the chat in which they wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaves {
    ToAnyChat,
    /// Those on the display may be gone with it.
    ToMainChat,
}

pub fn leaves_keyboard<H: DisplayHost>(s: &mut H) -> Option<Leaves> {
    std::mem::take(&mut s.display_mut().leaves_keyboard)
}

/// The user makes a new file on the display of `session`. It has no name yet, and [`by_user`] comes once it has.
pub fn makes<H: DisplayHost>(s: &mut H, session: &str) {
    let until = s.clock() + OPENS;
    let (since, held) = (SystemTime::now(), Vec::new());
    let opened = Opened { session: session.to_owned(), item: unnamed(), until, since, held, ready: false };
    s.display_mut().opened = Some(opened);
}

/// Stands for a file without a name.
fn unnamed() -> Item {
    Item::File { path: String::new(), lines: None }
}

/// The user went on elsewhere, such as with a click.
pub fn let_go<H: DisplayHost>(s: &mut H) {
    s.display_mut().opened = None;
}

/// Whether something is on its way to the keyboard, so that nothing else gets it meanwhile.
pub fn is_opening<H: DisplayHost>(s: &H) -> bool {
    s.display().opened.is_some()
}

/// Whether that is a page, which gets nothing of what they type before it is there.
pub fn opens_page<H: DisplayHost>(s: &H) -> bool {
    s.display().opened.as_ref().is_some_and(|opened| matches!(opened.item, Item::Web { .. }))
}

/// What that is, and in which session.
pub(crate) fn opening<H: DisplayHost>(s: &H) -> Option<(&String, &Item)> {
    s.display().opened.as_ref().map(|opened| (&opened.session, &opened.item))
}

/// Gives the keyboard to what the user opened, once it is there. Runs before each frame.
pub fn poll<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let Some(mut opened) = s.display_mut().opened.take() else { return };
    let (now, item) = (s.clock(), opened.item.clone());
    let is_front = s.here().as_ref() == Some(&opened.session);
    if !is_front || opened.ready && (now >= opened.until || has(&item, s, &opened.session, tx) != Some(false)) {
        return;
    }
    if !opened.ready {
        match focus(s, &opened, tx) {
            Focus::None => return,
            Focus::Later if now >= opened.until => {
                if !opened.held.is_empty() {
                    s.say("What you opened isn't there yet, so what you typed for it is lost.".to_owned());
                }
                return;
            }
            Focus::Later => {}
            Focus::Has => {
                (opened.ready, opened.until) = (true, now + TAKES);
                let held = std::mem::take(&mut opened.held);
                held.iter().for_each(|key| hand_on(s, &opened.session, &item, key, tx));
            }
        }
    }
    tx.wake_after(Duration::from_secs_f64((opened.until - now).clamp(0.0, 0.05)));
    s.display_mut().opened = Some(opened);
}

/// A key while something is opening. Returns whether it is for that.
pub fn press<H: DisplayHost>(s: &mut H, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(mut opened) = s.display_mut().opened.take() else { return false };
    if pressed.key == Key::Escape {
        // It would stop the agent otherwise.
        return true;
    }
    if matches!(pressed.key, Key::Function(_)) || has(&opened.item, s, &opened.session, tx) == Some(true) {
        return false;
    }
    if opened.ready {
        hand_on(s, &opened.session, &opened.item, pressed, tx);
    } else if !matches!(opened.item, Item::Web { .. }) {
        // Nobody knows yet which field of a page would get it.
        opened.held.push(pressed.clone());
    }
    s.display_mut().opened = Some(opened);
    true
}

fn focus<H: DisplayHost>(s: &mut H, opened: &Opened, tx: &mut Tx) -> Focus {
    let session = &opened.session;
    match &opened.item {
        Item::Terminal { name, id } => term::focus(s, session, name, id.as_deref(), tx),
        Item::File { path, .. } if path.is_empty() => Focus::Later,
        Item::Web { address, profile } => web::focus(s, session, address, *profile, opened.since, tx),
        Item::File { path, .. } => {
            let file = (s.directory(session).unwrap_or_default(), path.clone());
            let is = s.focus(&file, tx);
            if is == Focus::Has {
                web::focus_own(s, &file, tx);
            }
            is
        }
        _ => Focus::None,
    }
}

fn hand_on<H: DisplayHost>(s: &mut H, session: &str, item: &Item, key: &KeyEvent, tx: &mut Tx) {
    match item {
        Item::Terminal { name, id } => term::press(s, session, name, id.as_deref(), key, tx),
        Item::File { path, .. } => {
            let file = (s.directory(session).unwrap_or_default(), path.clone());
            s.pressed(&file, key, tx);
        }
        _ => {}
    }
}

/// Whether the terminal or the page has the keyboard. An editor in the browser can't be asked: a frame after it was given to it, it has it.
fn has<H: DisplayHost>(item: &Item, s: &H, session: &str, tx: &Tx) -> Option<bool> {
    match item {
        Item::Terminal { name, id } => Some(term::has_keyboard(s, session, name, id.as_deref(), tx)),
        Item::Web { address, profile } => Some(web::has_keyboard(s, session, address, *profile, tx)),
        _ => None,
    }
}
