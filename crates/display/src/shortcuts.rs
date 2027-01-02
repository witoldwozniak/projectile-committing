//! What the keys of the window do on the display (`host::keys`).

use host::keys::{self, Shortcut};
use rune::Tx;
use types::agents::{Since, Terminal};
use types::{Command, Item};

use crate::canvas::Ask;
use crate::{DisplayHost, files, folder, offers, opened, terminals, web};

/// What the app does after a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// It is no key of the display, or no conversation is open.
    No,
    Done,
    /// The user goes back from the terminal, to what had the keyboard at this path of Rune's.
    Back(Option<String>),
}

/// How many closed tabs can be opened again.
const CLOSED: usize = 30;

/// Where the user was before they went to the terminal with its key.
#[derive(Default)]
pub struct Before {
    session: String,
    tab: Option<String>,
    path: Option<String>,
}

/// Does what `key` is for. `path` leads to what has the keyboard.
pub fn press<H: DisplayHost>(s: &mut H, key: Shortcut, path: Option<&str>, tx: &mut Tx) -> Pressed {
    let Some(session) = s.here() else { return Pressed::No };
    match key {
        keys::CHANGES => bring(s, &session, Item::Changes { since: Since::LastCommit }, tx),
        keys::FILES => {
            bring(s, &session, Item::Folder { path: String::new() }, tx);
            // The arrow keys go through the files at once.
            s.display_mut().browse.looks(&session, "");
            tx.focus_when_shown(folder::tree_key(""), false);
        }
        keys::ADDRESS => {
            s.bring_forward();
            let state = s.display_mut();
            let front = state.canvases.get(&session).filter(|canvas| !canvas.sides.is_empty()).map(|one| one.front);
            // Without a tab, the page with the field is all that the display has.
            match front {
                Some(front) => _ = state.plus.insert(session, front),
                None => _ = state.asked_for.insert(session),
            }
            tx.focus_when_shown(offers::ADDRESS, false);
        }
        keys::TERMINAL if path.is_some_and(crate::term::leads_here) => return back(s, &session),
        keys::TERMINAL => {
            let tab = front(s, &session);
            s.display_mut().before = Before { session: session.clone(), tab, path: path.map(str::to_owned) };
            let latest = latest(s, &session).map(|one| (one.name.clone(), one.id.clone()));
            match latest {
                Some((name, id)) => bring(s, &session, Item::Terminal { name, id: Some(id) }, tx),
                None => start(s, &session, tx),
            }
        }
        keys::NEW_TERMINAL => start(s, &session, tx),
        keys::REOPEN => reopen(s, &session, tx),
        keys::CLOSE => {
            let canvas = s.display().canvases.get(&session);
            let tab = canvas.and_then(|canvas| canvas.sides.get(canvas.front)).map(|side| side.front().clone());
            tab.into_iter().for_each(|tab| close(s, &session, &tab.id, &tab.item));
        }
        _ => return Pressed::No,
    }
    Pressed::Done
}

/// Shows `item`. What has a tab comes to the front before the server knows.
pub fn bring<H: DisplayHost>(s: &mut H, session: &str, item: Item, tx: &mut Tx) {
    let canvas = s.display().canvases.get(session);
    let tab = canvas.and_then(|canvas| canvas.tabs().find(|tab| terminals::is_same(&tab.item, &item)));
    let Some(tab) = tab.map(|tab| tab.id.clone()) else {
        return crate::show(s, session, item, host::Beside::Tab, tx);
    };
    s.display_mut().plus.remove(session);
    s.bring_forward();
    open(s, session, &tab, &item);
}

/// The user goes to the tab `tab`, which has `item`.
pub fn open<H: DisplayHost>(s: &mut H, session: &str, tab: &str, item: &Item) {
    s.display_mut().canvases.open(session, tab);
    crate::ask(s, session, Ask::Open { tab: tab.to_owned() });
    opened::by_user(s, session, item);
}

/// The user closes the tab `tab`, which has `item`.
pub fn close<H: DisplayHost>(s: &mut H, session: &str, tab: &str, item: &Item) {
    // A page that has nothing to lose, or whose user says so, comes back with `close_asked`.
    if !web::asks_first(s, session, tab) {
        close_now(s, session, tab, item);
    }
}

/// The page on the tab `tab` was asked, and closes.
#[cfg(not(target_arch = "wasm32"))]
pub fn close_asked<H: DisplayHost>(s: &mut H, session: &str, tab: &str) {
    let canvas = s.display().canvases.get(session);
    let item = canvas.and_then(|canvas| canvas.tabs().find(|one| one.id == tab)).map(|one| one.item.clone());
    // Without the tab, somebody else closed it meanwhile.
    item.into_iter().for_each(|item| close_now(s, session, tab, &item));
}

fn close_now<H: DisplayHost>(s: &mut H, session: &str, tab: &str, item: &Item) {
    files::closes(s, session, item);
    let closed = &mut s.display_mut().closed;
    closed.retain(|one| *one != (session.to_owned(), item.clone()));
    closed.push((session.to_owned(), item.clone()));
    let over = closed.len().saturating_sub(CLOSED);
    closed.drain(..over);
    opened::close(s, session, tab);
    opened::closed(s, item);
}

/// Opens what the user closed last, where nothing else has it open again.
pub fn reopen<H: DisplayHost>(s: &mut H, session: &str, tx: &mut Tx) {
    let state = s.display_mut();
    let canvas = state.canvases.get(session);
    let is_open =
        |item: &Item| canvas.is_some_and(|canvas| canvas.tabs().any(|tab| terminals::is_same(&tab.item, item)));
    let at = state.closed.iter().rposition(|(of, item)| of == session && !is_open(item));
    if let Some(at) = at {
        let (_, item) = state.closed.remove(at);
        crate::show(s, session, item, host::Beside::Tab, tx);
    }
}

/// Starts a terminal under the next free name, and shows it.
pub fn start<H: DisplayHost>(s: &mut H, session: &str, tx: &mut Tx) {
    let all = s.store().talk(session).map(|talk| talk.terminals.as_slice()).unwrap_or_default();
    let name = Terminal::free_name(all);
    s.send(Command::StartTerminal { session: session.to_owned(), name: name.clone(), command: None });
    crate::show(s, session, Item::Terminal { name, id: None }, host::Beside::Tab, tx);
}

/// The terminal that was used last, or else the newest that runs.
pub fn latest<'a, H: DisplayHost>(s: &'a H, session: &str) -> Option<&'a Terminal> {
    let all = s.store().talk(session).map(|talk| talk.terminals.as_slice()).unwrap_or_default();
    let last = s.display().used.get(session);
    let runs = || all.iter().filter(|one| one.runs);
    runs().find(|one| last == Some(&one.id)).or_else(|| runs().next_back())
}

fn front<H: DisplayHost>(s: &H, session: &str) -> Option<String> {
    let canvas = s.display().canvases.get(session)?;
    Some(canvas.sides.get(canvas.front)?.open.clone())
}

fn back<H: DisplayHost>(s: &mut H, session: &str) -> Pressed {
    let before = std::mem::take(&mut s.display_mut().before);
    if before.session != session {
        return Pressed::Back(None);
    }
    let canvas = s.display().canvases.get(session);
    let tab = before.tab.filter(|tab| front(s, session).as_ref() != Some(tab));
    let tab = tab.filter(|id| canvas.is_some_and(|canvas| canvas.tabs().any(|tab| tab.id == *id)));
    if let Some(tab) = tab {
        s.display_mut().canvases.open(session, &tab);
        crate::ask(s, session, Ask::Open { tab });
    }
    Pressed::Back(before.path)
}
