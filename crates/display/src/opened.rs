//! What the user opened has the keyboard as soon as it is there, and what an agent opened never takes it. Until then, what the
//! user presses is held for it: a command that is typed right after "New terminal" would go to the agent as a message.

use std::time::Duration;

use rune::{Key, KeyEvent, Tx};
use types::Item;

use crate::{DisplayHost, term, terminals};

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
    /// What they pressed since.
    held: Vec<KeyEvent>,
    /// It is ready and was given the keyboard. Until that is so, it gets each key directly.
    ready: bool,
}

/// The user opened `item` on the display of `session`.
pub fn by_user<H: DisplayHost>(s: &mut H, session: &str, item: &Item) {
    if let Item::Terminal { name, id: None } = item {
        terminals::starts(s, session, name);
    }
    let takes = match item {
        Item::Terminal { .. } => true,
        Item::File { path, .. } => s.edits(&(s.directory(session).unwrap_or_default(), path.clone())),
        _ => false,
    };
    let until = s.clock() + OPENS;
    let opened = Opened { session: session.to_owned(), item: item.clone(), until, held: Vec::new(), ready: false };
    s.display_mut().opened = takes.then_some(opened);
}

/// The user went on elsewhere, such as with a click.
pub fn let_go<H: DisplayHost>(s: &mut H) {
    s.display_mut().opened = None;
}

/// Whether something is on its way to the keyboard, so that nothing else gets it meanwhile.
pub fn is_opening<H: DisplayHost>(s: &H) -> bool {
    s.display().opened.is_some()
}

/// What that is, and in which session.
pub(crate) fn opening<H: DisplayHost>(s: &H) -> Option<(&String, &Item)> {
    s.display().opened.as_ref().map(|opened| (&opened.session, &opened.item))
}

/// Whether a terminal that the user opened never got the keyboard. What they type is still meant for it.
pub fn gave_up<H: DisplayHost>(s: &mut H) -> bool {
    std::mem::take(&mut s.display_mut().gave_up)
}

/// Gives the keyboard to what the user opened, once it is there. Runs before each frame.
pub fn poll<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let Some(mut opened) = s.display_mut().opened.take() else { return };
    let (now, item) = (s.clock(), opened.item.clone());
    if s.here().as_ref() != Some(&opened.session) {
        return;
    }
    let is_terminal = matches!(item, Item::Terminal { .. });
    let has = opened.ready.then(|| has(&item, s, &opened.session, tx));
    if has.is_some_and(|has| has != Some(false) || now >= opened.until) {
        s.display_mut().gave_up = has == Some(Some(false));
        return;
    }
    if !opened.ready {
        match focus(s, &opened.session, &item, tx) {
            Focus::None => {
                s.display_mut().gave_up = is_terminal;
                return;
            }
            Focus::Later if now >= opened.until => {
                if !opened.held.is_empty() {
                    s.say("What you opened isn't there yet, so what you typed for it is lost.".to_owned());
                }
                s.display_mut().gave_up = is_terminal;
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
    if matches!(pressed.key, Key::Function(_)) || has(&opened.item, s, &opened.session, tx) == Some(true) {
        return false;
    }
    if pressed.key == Key::Escape {
        // It would stop the agent otherwise.
        s.display_mut().gave_up = matches!(opened.item, Item::Terminal { .. });
        return true;
    }
    if opened.ready {
        hand_on(s, &opened.session, &opened.item, pressed, tx);
    } else {
        opened.held.push(pressed.clone());
    }
    s.display_mut().opened = Some(opened);
    true
}

fn focus<H: DisplayHost>(s: &mut H, session: &str, item: &Item, tx: &mut Tx) -> Focus {
    match item {
        Item::Terminal { name, id } => term::focus(s, session, name, id.as_deref(), tx),
        Item::File { path, .. } => {
            let file = (s.directory(session).unwrap_or_default(), path.clone());
            s.focus(&file, tx)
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

/// Whether the terminal has the keyboard. An editor in the browser can't be asked: a frame after it was given to it, it has it.
fn has<H: DisplayHost>(item: &Item, s: &H, session: &str, tx: &Tx) -> Option<bool> {
    let Item::Terminal { name, id } = item else { return None };
    Some(term::has_keyboard(s, session, name, id.as_deref(), tx))
}
