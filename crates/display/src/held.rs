//! The tab in which the user is: a terminal, a web page, a chat or an editor with the keyboard. As long as that is there, agents
//! don't cover the tab or close it (`team/config/canvas/typing.ts`), and what they show waits behind it with a mark. That agents
//! don't change a file while the user types in it goes by the file's path, in `files.rs`.

use std::time::Duration;

use rune::Tx;
use types::{Item, Time};

use crate::canvas::Ask;
use crate::{DisplayHost, frame, offers, opened, term, terminals};

/// So long after the last letter agents leave the tab alone, when the keyboard is elsewhere since.
const QUIET: Time = 30_000;
/// The plugin is told again while it goes on. A window that crashed holds a tab no longer than this and [`QUIET`].
const AGAIN: Time = 60_000;

pub struct Held {
    session: String,
    tab: String,
    /// The chat in it.
    chat: Option<String>,
    /// When the user typed last, and when the plugin was told.
    typed: Time,
    told: Time,
    /// The message in it was sent.
    sent: bool,
}

impl Held {
    /// The server may have started again, and forgotten it.
    pub fn gap(&mut self) {
        self.told = Time::MIN;
    }
}

/// A message left the text box of `chat`, so the user is done there.
pub fn sent<H: DisplayHost>(s: &mut H, chat: &str) {
    let held = s.display_mut().held.as_mut().filter(|held| held.chat.as_deref() == Some(chat));
    held.into_iter().for_each(|held| held.sent = true);
}

/// The tab in which the element at Rune's path `path` stands, on the display that is on screen, and the chat in it.
fn tab_at<H: DisplayHost>(s: &H, path: &str) -> Option<(String, String, Option<String>)> {
    let session = s.here()?;
    path.split('/').any(|part| part == frame::key(&session)).then_some(())?;
    let canvas = s.display().canvases.get(&session)?;
    let fronts = frame::fronts(s.display(), canvas, &session);
    let tab = fronts.get(usize::from(path.split('/').any(|part| part == "side-1")))?;
    let chat = match &tab.item {
        Item::Chat { session } => Some(session.clone()),
        _ => None,
    };
    Some((session, tab.id.clone(), chat))
}

/// The tab with what the user just opened, which gets the keyboard as soon as it is ready.
fn opening<H: DisplayHost>(s: &H) -> Option<(String, String, Option<String>)> {
    let (session, item) = opened::opening(s)?;
    let tab = s.display().canvases.get(session)?.tabs().find(|tab| terminals::is_same(&tab.item, item))?;
    Some((session.clone(), tab.id.clone(), None))
}

/// Runs before each frame. `path` leads to the terminal, the page or the field that has the keyboard, and `types`: the user typed
/// there since the last frame.
pub fn poll<H: DisplayHost>(s: &mut H, path: Option<&str>, types: bool, tx: &mut Tx) {
    keep_sheet(s, path);
    if let Some((session, id)) = path.and_then(|path| Some((s.here()?, term::id_at(path)?))) {
        s.display_mut().used.insert(session, id);
    }
    let now = s.now();
    let at = path.and_then(|path| tab_at(s, path)).or_else(|| opening(s));
    let before = s.display_mut().held.take();
    let is = |held: &Held| at.as_ref().is_some_and(|(session, tab, _)| (&held.session, &held.tab) == (session, tab));
    let mut held = match (before, &at) {
        (Some(held), _) if is(&held) || at.is_none() => held,
        (before, Some((session, tab, chat))) => {
            before.into_iter().for_each(|held| tell(s, &held, 0));
            let (session, tab, chat) = (session.clone(), tab.clone(), chat.clone());
            Held { session, tab, chat, typed: Time::MIN, told: Time::MIN, sent: false }
        }
        (None, None) => return,
        (Some(_), None) => unreachable!("the first arm has it"),
    };
    // However long ago they typed: at a prompt for a password they may wait for minutes, and nothing goes away under their hands.
    let there = at.is_some();
    if types && there {
        (held.typed, held.sent) = (now, false);
    }
    let until = held.typed.saturating_add(QUIET);
    if !there && (held.sent || now >= until) {
        return tell(s, &held, 0);
    }
    if now >= held.told.saturating_add(AGAIN) {
        held.told = now;
        tell(s, &held, now + AGAIN + QUIET);
    }
    let next = if there { held.told + AGAIN } else { (held.told + AGAIN).min(until) };
    tx.wake_after(Duration::from_millis(u64::try_from(next - now).unwrap_or(0)));
    s.display_mut().held = Some(held);
}

/// On an empty display there is no tab to hold. While the user is in the field for an address, it stays above what an agent
/// shows, as if they had opened the sheet with "+".
fn keep_sheet<H: DisplayHost>(s: &mut H, path: Option<&str>) {
    let Some(session) = s.here() else { return };
    let state = s.display_mut();
    if state.canvases.get(&session).is_none_or(|canvas| canvas.tabs().next().is_some()) {
        return;
    }
    let writes = path.is_some_and(|path| path.contains(offers::ADDRESS));
    _ = if writes { state.plus.insert(session, 0) } else { state.plus.remove(&session) };
}

/// The field for an address takes the keyboard from nobody when it is drawn again, unless Rune's path `path` leads into it.
pub fn unfocus<H: DisplayHost>(s: &mut H, path: &str) {
    let address = &mut s.display_mut().address;
    address.focused &= path.contains(offers::ADDRESS);
}

fn tell<H: DisplayHost>(s: &mut H, held: &Held, until: Time) {
    crate::ask(s, &held.session, Ask::TypingIn { tab: held.tab.clone(), until });
}
