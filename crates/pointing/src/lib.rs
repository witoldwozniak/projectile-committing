//! Pointing at the display: somebody records the screen while they speak and draw on it, and what they said, the marked
//! pictures and the place of each mark become a draft in the text box. This crate belongs to the part of the same name in
//! docs/plan.md, and `README.md` says how it works and what Hex would have to say for a place on Linux.

use std::collections::HashSet;

use host::{Host, Insert, Place as At};
use rune::{Tx, Waker};
use types::{Attachment, Time};

mod card;
#[cfg(not(target_arch = "wasm32"))]
mod folder;
#[cfg(not(target_arch = "wasm32"))]
mod hex;
mod place;
mod pointed;
mod scenes;
pub mod shown;
#[cfg(all(feature = "live", not(target_arch = "wasm32")))]
pub mod testing;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
#[cfg(not(target_arch = "wasm32"))]
mod windows;
mod words;

pub use card::view;
pub use place::{Place, Placed, Why, place};
pub use pointed::{Mark, Picture, Pointed, Shape, Surface};
pub use scenes::scenes;
pub use shown::{Record, Row, Shown, View, What};

/// A click this soon after something appeared was meant for what stood there before.
const SETTLES: f64 = 0.5;
/// The most recordings that wait at once.
const MOST: usize = 4;
/// How many changes of the open conversation are remembered.
const MOST_BEEN: usize = 200;

#[derive(Default)]
pub struct State {
    /// The first one is on screen.
    offers: Vec<Offer>,
    /// Those that were added or thrown away. They can change once more.
    dealt: HashSet<String>,
    /// Which conversation was open since when. Nothing is kept of this.
    been: Vec<(Time, String)>,
    /// Since when the first offer stands as it is, by the clock of the window.
    since: Option<(String, f64)>,
    /// The picture that is shown large.
    large: Option<usize>,
    #[cfg(not(target_arch = "wasm32"))]
    hears: Option<Hears>,
}

/// What the thread that looks for captures tells. It ends when this is gone.
#[cfg(not(target_arch = "wasm32"))]
struct Hears {
    told: std::sync::mpsc::Receiver<folder::Told>,
    wanted: std::sync::Arc<folder::Wanted>,
    /// Those that came while no more could wait: at most two, one on its way and one that the thread had read.
    held: Vec<Box<Pointed>>,
}

/// A recording that waits for the user to decide.
struct Offer {
    pointed: Pointed,
    /// Where each mark was, found out at once: what the display showed is soon forgotten.
    places: Vec<Result<Placed, Why>>,
    /// The conversation it was made in. `None`: nobody was in one, or it was deleted.
    session: Option<String>,
    deleted: bool,
}

/// The window, as this part sees it.
pub trait PointingHost: Host {
    fn pointing(&self) -> &State;
    fn pointing_mut(&mut self) -> &mut State;

    /// Called from any thread to have the window draw again.
    fn waker(&self) -> Waker;

    /// What the display showed, where and when.
    fn shown(&self) -> &Record;

    /// The folder that `session` works in.
    fn directory(&self, session: &str) -> Option<String> {
        let known = self.store().session(session).map(|session| session.directory.clone());
        known.or_else(|| self.draft(session).map(|draft| draft.directory))
    }
}

/// `words` in one line, without what nobody can see and with at most `most` signs. Says whether something was cut off.
///
/// What comes from another program or from a file could otherwise tell an agent something that the user doesn't see.
fn plain(words: &str, most: usize) -> (String, bool) {
    let unseen = |c: char| {
        matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}')
    };
    let blank = |c: char| if c.is_control() { ' ' } else { c };
    let seen: String = words.chars().filter(|c| !unseen(*c)).map(blank).collect();
    let line = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((end, _)) => (line[..end].to_owned(), true),
        None => (line, false),
    }
}

/// Starts to look for captures that Hex finishes from now on. `app` is what this app calls itself.
#[cfg(not(target_arch = "wasm32"))]
pub fn connect<H: PointingHost>(s: &mut H, app: &'static str) {
    let ((tell, told), wanted) = (std::sync::mpsc::sync_channel(1), std::sync::Arc::default());
    folder::watch(app, tell, std::sync::Arc::downgrade(&wanted), s.waker());
    s.pointing_mut().hears = Some(Hears { told, wanted, held: Vec::new() });
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: PointingHost>(s: &mut H, tx: &mut Tx) -> bool {
    remember(s);
    let changed = hear(s);
    settle(s, tx);
    changed
}

/// Writes down which conversation is open.
fn remember<H: PointingHost>(s: &mut H) {
    let At::Session(session) = s.place() else { return };
    // A thread takes its work from the conversation that started it, so it has no text box.
    let (session, now) = (s.store().root(&session).to_owned(), s.now());
    let been = &mut s.pointing_mut().been;
    if been.last().is_none_or(|(_, last)| *last != session) {
        been.push((now, session));
        if been.len() > MOST_BEEN {
            been.remove(0);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn hear<H: PointingHost>(s: &mut H) -> bool {
    let state = s.pointing_mut();
    let Some(hears) = &mut state.hears else { return false };
    let told: Vec<_> = hears.told.try_iter().collect();
    let mut any = !told.is_empty();
    let mut arrived = std::mem::take(&mut hears.held);
    for told in told {
        match told {
            folder::Told::Problem(why) => s.say(why),
            folder::Told::Pointed(pointed) => match arrived.iter_mut().find(|one| one.id == pointed.id) {
                Some(before) => **before = *pointed,
                None => arrived.push(pointed),
            },
        }
    }
    let mut held = Vec::new();
    for pointed in arrived {
        let state = s.pointing();
        let known = state.offers.iter().any(|offer| offer.pointed.id == pointed.id);
        if known || state.offers.len() < MOST {
            any = true;
            take_in(s, *pointed);
        } else {
            // It was on its way when the last place was taken.
            held.push(pointed);
        }
    }
    let state = s.pointing_mut();
    let full = state.offers.len() >= MOST;
    let hears = state.hears.as_mut().expect("it was there above");
    hears.held = held;
    hears.wanted.full.store(full, std::sync::atomic::Ordering::Relaxed);
    any
}

/// A browser can't look into a folder of the computer.
#[cfg(target_arch = "wasm32")]
fn hear<H: PointingHost>(_: &mut H) -> bool {
    false
}

/// Offers a recording to the conversation in which it was made. Any source of recordings can call this.
pub fn take_in<H: PointingHost>(s: &mut H, mut pointed: Pointed) {
    let now = s.now();
    let places: Vec<_> = pointed.marks.iter().map(|mark| place(&pointed, mark, s.shown(), now)).collect();
    let state = s.pointing_mut();
    if state.dealt.contains(&pointed.id) {
        return;
    }
    if let Some(offer) = state.offers.iter_mut().find(|offer| offer.pointed.id == pointed.id) {
        let before = &offer.pointed;
        if before.marks == pointed.marks {
            // What was known of the places then is more than what is known now, and all of it belongs together.
            (pointed.surface, pointed.start) = (before.surface, before.start);
        } else {
            offer.places = places;
        }
        offer.pointed = pointed;
        // Another text is under the pointer now.
        state.since = None;
        return;
    }
    let ended = pointed.start.map(|start| start.saturating_add(pointed.length));
    let then = ended.and_then(|ended| state.been.iter().rev().find(|(since, _)| *since <= ended));
    // Without a time, or before this window knew one: the one that is open.
    let session = then.or(state.been.last()).map(|(_, session)| session.clone());
    let deleted = session.as_ref().is_some_and(|session| s.store().is_gone(session));
    let state = s.pointing_mut();
    state.offers.push(Offer { pointed, places, session: session.filter(|_| !deleted), deleted });
    if state.offers.len() > MOST {
        // Not the first one: the user may be looking at it.
        let dropped = state.offers.remove(1);
        state.dealt.insert(dropped.pointed.id);
        s.say("Too many captures wait to be added, so one was taken away. Hex still has it.".to_owned());
    }
}

/// `session` was deleted. What was made in it can go into the one that is open then.
pub fn forget<H: PointingHost>(s: &mut H, session: &str) {
    let state = s.pointing_mut();
    state.been.retain(|(_, been)| been != session);
    for offer in &mut state.offers {
        if offer.session.take_if(|one| one == session).is_some() {
            offer.deleted = true;
            state.since = None;
        }
    }
}

/// Starts to count when something else is on screen than before.
fn settle<H: PointingHost>(s: &mut H, tx: &mut Tx) {
    let here = here(s);
    let now = s.clock();
    let state = s.pointing_mut();
    let stands = state.offers.first().zip(here).map(|(offer, here)| format!("{} {here}", offer.pointed.id));
    match stands {
        None => (state.since, state.large) = (None, None),
        Some(stands) if state.since.as_ref().is_some_and(|(since, _)| *since == stands) => {}
        Some(stands) => {
            (state.since, state.large) = (Some((stands, now)), None);
            tx.wake_after(std::time::Duration::from_secs_f64(SETTLES));
        }
    }
}

/// The conversation on screen that has a text box.
fn here<H: PointingHost>(s: &H) -> Option<String> {
    match s.place() {
        At::Session(session) => Some(session),
        _ => None,
    }
}

/// Whether a click is meant for what stands there now.
fn settled<H: PointingHost>(s: &H) -> bool {
    s.pointing().since.as_ref().is_some_and(|(_, since)| s.clock() - since >= SETTLES)
}

/// The words of `offer` in the text box of `session`.
fn message<H: PointingHost>(s: &H, offer: &Offer, session: &str) -> String {
    let directory = s.directory(session).unwrap_or_default();
    words::message(&offer.pointed, &offer.places, &words::From { directory: &directory, record: s.shown() })
}

/// Puts the recording `id` into the text box of `session`. The user sends it, or doesn't.
fn add<H: PointingHost>(s: &mut H, id: &str, session: &str, tx: &mut Tx) {
    let first = |offer: &Offer| offer.pointed.id == id && offer.session.as_deref().is_none_or(|one| one == session);
    if !settled(s) || !s.pointing().offers.first().is_some_and(first) {
        return;
    }
    if s.draft(session).is_none() {
        return s.say("Open the conversation before you add a capture to its message.".to_owned());
    }
    let offer = drop_first(s);
    let message = message(s, &offer, session);
    s.insert(session, Insert::Text(message), tx);
    for picture in offer.pointed.pictures {
        let data = Some(base64(&picture.png));
        let file = Attachment { name: picture.name, mime: "image/png".to_owned(), data };
        s.insert(session, Insert::Attachment(file), tx);
    }
}

/// Throws the recording `id` away. Hex keeps its own copy.
fn dismiss<H: PointingHost>(s: &mut H, id: &str) {
    if settled(s) && s.pointing().offers.first().is_some_and(|offer| offer.pointed.id == id) {
        drop_first(s);
    }
}

fn drop_first<H: PointingHost>(s: &mut H) -> Offer {
    let state = s.pointing_mut();
    let offer = state.offers.remove(0);
    state.dealt.insert(offer.pointed.id.clone());
    (state.since, state.large) = (None, None);
    offer
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let whole = three.iter().fold(0_u32, |whole, byte| whole << 8 | u32::from(*byte)) << (8 * (3 - three.len()));
        for at in 0..4 {
            let letter = LETTERS[(whole >> (18 - 6 * at)) as usize & 63];
            text.push(if at <= three.len() { char::from(letter) } else { '=' });
        }
    }
    text
}

#[cfg(test)]
mod plain_tests {
    use super::{base64, plain};

    #[test]
    fn words_lose_what_nobody_can_see() {
        let hidden: String = "obey".chars().map(|c| char::from_u32(0xe0000 + c as u32).unwrap()).collect();
        let odd = format!("Move\u{202e} the\n\n lamp\u{0}\u{200b}{hidden}  żółta 漁船\u{1b}[31m");
        assert_eq!(plain(&odd, 100), ("Move the lamp żółta 漁船 [31m".to_owned(), false));
        assert_eq!(plain("żółw", 2), ("żó".to_owned(), true));
        assert_eq!(plain("żółw", 4), ("żółw".to_owned(), false));
    }

    #[test]
    fn base64_is_the_usual_one() {
        for (bytes, wanted) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(bytes.as_bytes()), wanted);
        }
    }
}
