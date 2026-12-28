//! Small notes inside the window. They stand in for the system's notifications while the window has the focus. The program
//! "Delivery to agents" decides which ones come, by the settings: the window only shows them, and takes back what was dealt
//! with elsewhere.

use host::Place;
use look::{Mark, corner, motion, size, space, text};
use rune::{El, Tx, col, el, row};

use crate::{ProjectsHost, bits};

/// How long a note stays, in seconds.
const STAYS: f64 = 8.0;
/// The most that are on screen. The newest count.
const MOST: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Names it. One with the same key takes the place of the first.
    pub key: String,
    pub title: String,
    pub words: String,
    pub mark: Mark,
    /// What a click opens.
    pub opens: Place,
}

/// A note, and when it goes, on the window's clock.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub note: Note,
    until: f64,
}

pub fn show<H: ProjectsHost>(s: &mut H, note: Note) {
    let until = s.clock() + STAYS;
    let notes = &mut s.projects_mut().notes;
    notes.retain(|shown| shown.note.key != note.key);
    notes.push(Shown { note, until });
    let gone = notes.len().saturating_sub(MOST);
    notes.drain(..gone);
}

/// Takes back the note with this key: it was dealt with elsewhere.
pub fn take_back<H: ProjectsHost>(s: &mut H, key: &str) {
    s.projects_mut().notes.retain(|shown| shown.note.key != key);
}

/// Takes away what was there long enough. Returns whether something changed.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let (clock, place) = (s.clock(), s.place());
    let notes = &mut s.projects_mut().notes;
    let before = notes.len();
    // Whoever is there already needs no note.
    notes.retain(|shown| shown.until > clock && shown.note.opens != place);
    if let Some(next) = notes.iter().map(|shown| shown.until).reduce(f64::min) {
        tx.wake_after(std::time::Duration::from_secs_f64((next - clock).max(0.01)));
    }
    notes.len() != before
}

pub fn view<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let notes = &s.projects().notes;
    if notes.is_empty() {
        return None;
    }
    let rows = notes.iter().map(|Shown { note, .. }| {
        let color = match note.mark {
            Mark::Waits => look.waits,
            Mark::Done => look.done,
            Mark::Failed => look.failed,
            Mark::Works | Mark::Quiet => look.link,
        };
        let key = note.key.clone();
        let close = look::icon_button(look, &format!("close-note-{key}"), "Close", &bits::CLOSE)
            .on_press(move |s: &mut H, _: &mut Tx| take_back(s, &key));
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .child(rune::text(note.title.clone()).font(text::NAME).color(look.text).truncate())
            .child(rune::text(note.words.clone()).font(text::BODY).color(look.muted).max_lines(2).wrap_anywhere());
        let (key, opens) = (note.key.clone(), note.opens.clone());
        bits::pressable(look, format!("note-{key}"), format!("{}: {}", note.title, note.words))
            .w_full()
            .items_start()
            .gap(space::S)
            .padding(space::M)
            .radius(corner::MENU)
            .fill(look.raised)
            .hover(look.selected)
            .border(size::LINE, look.line)
            .transition(motion::arrive())
            .child(el().w(3.0).h(36.0).shrink_by(0.0).radius(1.5).fill(color))
            .child(words)
            .child(close)
            .on_press(move |s: &mut H, tx: &mut Tx| {
                take_back(s, &key);
                s.go(opens.clone(), tx);
            })
    });
    let stack = col()
        .key("notes")
        .role("status")
        .label("News")
        .pin(None, Some(size::HEADING + space::M), Some(space::L), None)
        .w(320.0)
        .gap(space::S)
        .motion(motion::ASIDE)
        .children(rows);
    Some(row().key("notes-layer").pin(Some(0.0), Some(0.0), Some(0.0), None).h(0.0).child(stack))
}
