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
    /// The number of a new file while it is made and has no name yet.
    made: Option<u64>,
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
    let is_same = |last: &Opened| last.session == session && last.made.is_none() && last.item == *item && !last.ready;
    let is_made = |last: &Opened| last.made.is_some();
    let held = match s.display_mut().opened.take() {
        // What they pressed while this was still made.
        Some(last) if is_same(&last) => last.held,
        // They made another one after it, and type for that.
        Some(last) if is_made(&last) => {
            s.display_mut().opened = Some(last);
            return;
        }
        last => {
            last.into_iter().for_each(|last| lose(s, last));
            Vec::new()
        }
    };
    let since = SystemTime::now();
    let opened =
        Opened { session: session.to_owned(), item: item.clone(), until, since, held, made: None, ready: false };
    if takes {
        s.display_mut().opened = Some(opened);
    } else {
        lose(s, opened);
    }
    let state = s.display_mut();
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

/// The user makes a new file on the display of `session`. It has no name yet, so it is known by the number that this returns:
/// [`made`] says its name, or [`not_made`] that there is none.
pub fn makes<H: DisplayHost>(s: &mut H, session: &str) -> u64 {
    let_go(s);
    let (until, since) = (s.clock() + OPENS, SystemTime::now());
    let state = s.display_mut();
    state.makes += 1;
    let (made, item) = (Some(state.makes), Item::File { path: String::new(), lines: None });
    let session = session.to_owned();
    state.opened = Some(Opened { session, item, until, since, held: Vec::new(), made, ready: false });
    state.makes
}

/// The new file number `made` is at `path` now. [`by_user`] comes next.
pub fn made<H: DisplayHost>(s: &mut H, made: u64, path: &str) {
    if let Some(opened) = s.display_mut().opened.as_mut().filter(|opened| opened.made == Some(made)) {
        (opened.made, opened.item) = (None, Item::File { path: path.to_owned(), lines: None });
    }
}

/// There is no new file number `made`, and whoever makes it says why.
pub fn not_made<H: DisplayHost>(s: &mut H, made: u64) {
    if s.display().opened.as_ref().is_some_and(|opened| opened.made == Some(made)) {
        let_go(s);
    }
}

/// The user went on elsewhere, such as with a click.
pub fn let_go<H: DisplayHost>(s: &mut H) {
    if let Some(opened) = s.display_mut().opened.take() {
        lose(s, opened);
    }
}

/// What was typed for `opened` goes nowhere any more, and the user hears that. They can write it again from there, but what is
/// typed for a terminal may be a password.
fn lose<H: DisplayHost>(s: &mut H, opened: Opened) {
    let words = |key: &KeyEvent| match &key.key {
        Key::Text(words) if !key.mods.cmd && !key.mods.ctrl => Some(words.clone()),
        Key::Enter | Key::Tab => Some(" ".to_owned()),
        _ => None,
    };
    let words: String = opened.held.iter().filter_map(words).collect();
    if words.trim().is_empty() {
        return;
    }
    s.say(match opened.item {
        Item::File { .. } => format!("What you typed is lost, because its file wasn't there yet: {}", words.trim()),
        _ => "What you opened isn't there yet, so what you typed for it is lost.".to_owned(),
    });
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
        return lose(s, opened);
    }
    if !opened.ready {
        match focus(s, &opened, tx) {
            Focus::None => return lose(s, opened),
            Focus::Later if now >= opened.until => return lose(s, opened),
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
        lose(s, opened);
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
        Item::File { .. } if opened.made.is_some() => Focus::Later,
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
