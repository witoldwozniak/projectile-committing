//! Small notes inside the window. They stand in for the system's notifications while the window has the focus. The program
//! "Delivery to agents" decides which ones come, by the settings: the window only shows them, and takes back what was dealt
//! with elsewhere.

use host::Place;
use look::{Mark, corner, motion, size, space, text};
use rune::{El, Tx, col, el, row};

use crate::kept::Settled;
use crate::{ProjectsHost, bits, channels, list, moves, settled};

/// How long a note stays that asks nothing, in seconds.
const STAYS: f64 = 8.0;
/// The same for one with "Undo": it has to be read, and then decided.
const UNDOES: f64 = 20.0;
/// The most of these that are on screen. The newest count.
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
    /// The answers that it offers. One that has any stays until it is answered or taken back, and stands on Home too.
    pub choices: Vec<Choice>,
}

/// An answer that a note offers as a button.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

/// What the user chose, to be passed on to whoever sent the note.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    pub key: String,
    pub choice: String,
}

impl Note {
    fn asks(&self) -> bool {
        !self.choices.is_empty()
    }
}

/// The notes of the window.
#[derive(Default)]
pub struct Notes {
    pub all: Vec<Shown>,
    chosen: Vec<Chosen>,
}

/// Something that the user did and can take back for a moment.
#[derive(Clone, Debug, PartialEq)]
pub enum Undo {
    /// The project in this folder was taken off the list.
    Removed(String),
    /// Not something to take back, but to do: this folder has no Git.
    StartGit(String),
    /// The project was moved to another folder.
    Moved(moves::Move),
    /// These sessions were archived, each with what the user had done with it before.
    Archived(Vec<(String, Option<Settled>)>),
}

/// A note, and when it goes, on the window's clock.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub note: Note,
    until: f64,
    /// The user closed it. A question is still on Home then.
    closed: bool,
    /// The answer that was given and isn't confirmed yet.
    answer: Option<String>,
    /// What its button "Undo" takes back.
    undo: Option<Undo>,
    /// Its buttons that lead somewhere, each with its words. The note goes with the click.
    ways: Vec<(String, Place)>,
}

pub fn show<H: ProjectsHost>(s: &mut H, note: Note) {
    let until = s.clock() + STAYS;
    let notes = &mut s.projects_mut().notes.all;
    // A question that is told again stays as the user left it.
    let known = notes.iter().position(|shown| shown.note.key == note.key).map(|at| notes.remove(at));
    let closed = known.is_some_and(|known| known.closed && known.note == note);
    notes.push(Shown { note, until, closed, answer: None, undo: None, ways: Vec::new() });
    let mut brief = notes.iter().filter(|shown| !shown.note.asks()).count();
    notes.retain(|shown| {
        let goes = !shown.note.asks() && brief > MOST;
        brief -= usize::from(goes);
        !goes
    });
}

/// Says what the user did, with a button that takes it back. It stays longer than others, also at the place that it opens.
pub fn show_with_undo<H: ProjectsHost>(s: &mut H, note: Note, undo: Undo) {
    show(s, note);
    let until = s.clock() + UNDOES;
    let shown = s.projects_mut().notes.all.last_mut().expect("it was just shown");
    (shown.until, shown.undo) = (until, Some(undo));
}

/// Takes away the notes about projects that were moved before. What they would undo isn't where they left it any more.
pub fn forget_moves<H: ProjectsHost>(s: &mut H) {
    s.projects_mut().notes.all.retain(|shown| !matches!(shown.undo, Some(Undo::Moved(_))));
}

#[cfg(test)]
impl Notes {
    pub fn last_move(&self) -> Option<moves::Move> {
        self.all.iter().find_map(|shown| match &shown.undo {
            Some(Undo::Moved(back)) => Some(back.clone()),
            _ => None,
        })
    }
}

/// Shows a note with a button for each of `ways`: its words, and where it leads. It stays as long.
pub fn show_with_ways<H: ProjectsHost>(s: &mut H, note: Note, ways: Vec<(String, Place)>) {
    show(s, note);
    let until = s.clock() + UNDOES;
    let shown = s.projects_mut().notes.all.last_mut().expect("it was just shown");
    (shown.until, shown.ways) = (until, ways);
}

/// Asks a question on Home only. On a phone the note would lie over the same question in that list.
pub fn ask_on_home<H: ProjectsHost>(s: &mut H, note: Note) {
    assert!(note.asks(), "one without answers would be gone at once");
    let key = note.key.clone();
    show(s, note);
    close(s, &key);
}

/// The notes that are drawn over the window. A question that was closed is on Home only, and on Home it stands in the list
/// already: a note would cover what else is there.
pub fn on_screen<H: ProjectsHost>(s: &H) -> impl Iterator<Item = &Shown> {
    let home = s.place() == Place::Home;
    s.projects().notes.all.iter().filter(move |shown| !shown.closed && !(home && shown.note.asks()))
}

/// How many questions wait for an answer.
pub fn questions<H: ProjectsHost>(s: &H) -> usize {
    asked(s).count()
}

/// Whether a question with these words waits for an answer, in a note or on Home.
pub fn asks<H: ProjectsHost>(s: &H, words: &str) -> bool {
    asked(s).any(|shown| shown.note.words == words)
}

/// The questions that wait for an answer, in the order they came.
pub fn asked<H: ProjectsHost>(s: &H) -> impl Iterator<Item = &Shown> {
    s.projects().notes.all.iter().filter(|shown| shown.note.asks())
}

/// What the user chose since the last time. Each has to be passed on, or given back with [`not_passed_on`].
pub fn chosen<H: ProjectsHost>(s: &mut H) -> Vec<Chosen> {
    std::mem::take(&mut s.projects_mut().notes.chosen)
}

/// The answer to this note didn't arrive, so it can be given again.
pub fn not_passed_on<H: ProjectsHost>(s: &mut H, key: &str) {
    let mut notes = s.projects_mut().notes.all.iter_mut();
    if let Some(shown) = notes.find(|shown| shown.note.key == key) {
        shown.answer = None;
    }
}

/// Whoever asked them is gone. They come again when it is back.
pub fn questions_gone<H: ProjectsHost>(s: &mut H) {
    s.projects_mut().notes.all.retain(|shown| !shown.note.asks());
}

/// The user picks this answer. The first one counts.
pub fn choose<H: ProjectsHost>(s: &mut H, key: &str, choice: &str) {
    let notes = &mut s.projects_mut().notes;
    let shown = notes.all.iter_mut().find(|shown| shown.note.key == key);
    let Some(shown) = shown.filter(|shown| shown.answer.is_none()) else { return };
    shown.answer = Some(choice.to_owned());
    notes.chosen.push(Chosen { key: key.to_owned(), choice: choice.to_owned() });
}

fn close<H: ProjectsHost>(s: &mut H, key: &str) {
    let notes = &mut s.projects_mut().notes.all;
    notes.iter_mut().filter(|shown| shown.note.key == key).for_each(|shown| shown.closed = true);
    notes.retain(|shown| !shown.closed || shown.note.asks());
}

/// Takes back the note with this key: it was dealt with elsewhere.
pub fn take_back<H: ProjectsHost>(s: &mut H, key: &str) {
    s.projects_mut().notes.all.retain(|shown| shown.note.key != key);
}

/// Takes away what was there long enough. Returns whether something changed.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let (clock, place) = (s.clock(), s.place());
    let notes = &mut s.projects_mut().notes.all;
    let before = notes.len();
    // Whoever is there already needs no note.
    notes.retain(|shown| {
        shown.note.asks()
            || shown.until > clock && (shown.undo.is_some() || !shown.ways.is_empty() || shown.note.opens != place)
    });
    let brief = notes.iter().filter(|shown| !shown.note.asks());
    if let Some(next) = brief.map(|shown| shown.until).reduce(f64::min) {
        tx.wake_after(std::time::Duration::from_secs_f64((next - clock).max(0.01)));
    }
    notes.len() != before
}

/// The buttons of a note, or nothing when it has none. `place` tells the ones in the corner from those on Home.
fn choices<H: ProjectsHost>(s: &H, shown: &Shown, place: &str) -> Option<El> {
    let look = s.look();
    let note = &shown.note;
    let buttons =
        note.choices.iter().map(|choice| {
            let picked = shown.answer.as_ref() == Some(&choice.id);
            let button_key = format!("{place}-{}-{}", choice.id, note.key);
            let button = look::button(look, &button_key, &choice.label)
                .min_h(bits::low(look, size::LOW))
                .fill(if picked { look.accent } else { look.selected });
            if shown.answer.is_some() {
                // It keeps the click: a disabled one would let it through to the note, which opens something.
                return button.opacity(if picked { 1.0 } else { 0.5 }).on_press(|_: &mut H, _: &mut Tx| {});
            }
            let (key, id) = (note.key.clone(), choice.id.clone());
            let pressed = button_key.clone();
            let button = button.on_press(move |s: &mut H, _: &mut Tx| {
                // The click may have been meant for what stood there before.
                if settled::settled(s, &pressed) { choose(s, &key, &id) } else { settled::miss(s, &key, &pressed) }
            });
            settled::follow::<H>(button, button_key)
        });
    let missed = settled::missed(s, &note.key).map(|words| bits::note(look, words).color(look.waits));
    note.asks().then(|| row().flex_wrap().items_center().gap(space::S).pt(space::XS).children(buttons).children(missed))
}

/// What a screen reader says of a note. It reads no words inside of one.
fn label<H: ProjectsHost>(s: &H, note: &Note) -> String {
    let missed = settled::missed(s, &note.key).map(|words| format!(", {words}")).unwrap_or_default();
    format!("{}: {}{missed}", note.title, note.words)
}

/// A question as a row of Home, among what waits.
pub fn home_row<H: ProjectsHost>(s: &H, shown: &Shown) -> El {
    let look = s.look();
    let note = &shown.note;
    let opens = note.opens.clone();
    bits::pressable(look, format!("waits-{}", note.key), label(s, note))
        .w_full()
        .padding(space::M)
        .fill(look.raised)
        .hover(look.selected)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(rune::text(note.title.clone()).font(text::NAME).color(look.text).wrap())
                .child(bits::note(look, note.words.clone()).wrap())
                .children(choices(s, shown, "home")),
        )
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(opens.clone(), tx))
}

fn undo<H: ProjectsHost>(look: &look::Look, what: &Undo, key: &str) -> El {
    let (what, note) = (what.clone(), key.to_owned());
    let words = if matches!(what, Undo::StartGit(_)) { "Start Git" } else { "Undo" };
    let button = look::button(look, &format!("undo-{key}"), words).fill(look.selected);
    let button = button.on_press(move |s: &mut H, tx: &mut Tx| {
        take_back(s, &note);
        match &what {
            Undo::Removed(home) => list::undo(s, home),
            Undo::StartGit(home) => list::start_git(s, home),
            Undo::Moved(back) => moves::undo(s, back, tx),
            Undo::Archived(before) => channels::unarchive(s, before),
        }
    });
    row().pt(space::XS).child(button)
}

/// The buttons that lead somewhere, below one another.
fn ways<H: ProjectsHost>(look: &look::Look, shown: &Shown) -> Option<El> {
    let buttons = shown.ways.iter().enumerate().map(|(at, (words, place))| {
        let (note, place) = (shown.note.key.clone(), place.clone());
        let button = look::button(look, &format!("way-{at}-{}", shown.note.key), words);
        let button = button.min_h(bits::low(look, size::LOW)).fill(look.selected);
        button.on_press(move |s: &mut H, tx: &mut Tx| {
            close(s, &note);
            s.go(place.clone(), tx);
        })
    });
    (!shown.ways.is_empty()).then(|| col().items_start().gap(space::XS).pt(space::XS).children(buttons))
}

pub fn view<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let notes: Vec<&Shown> = on_screen(s).collect();
    if notes.is_empty() {
        return None;
    }
    let rows = notes.into_iter().map(|shown| {
        let note = &shown.note;
        let color = match note.mark {
            Mark::Waits => look.waits,
            Mark::Done => look.done,
            Mark::Failed => look.failed,
            Mark::Works | Mark::Quiet => look.link,
        };
        let key = note.key.clone();
        let shut = look::icon_button(look, &format!("close-note-{key}"), "Close", &bits::CLOSE)
            .on_press(move |s: &mut H, _: &mut Tx| close(s, &key));
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .child(rune::text(note.title.clone()).font(text::NAME).color(look.text).truncate())
            .child(
                rune::text(note.words.clone())
                    .font(text::BODY)
                    .color(look.muted)
                    .max_lines(if note.asks() || shown.undo.is_some() { 6 } else { 2 })
                    .wrap_anywhere(),
            )
            .children(choices(s, shown, "note"))
            .children(shown.undo.as_ref().map(|what| undo::<H>(look, what, &note.key)))
            .children(ways::<H>(look, shown));
        let (key, opens) = (note.key.clone(), note.opens.clone());
        bits::pressable(look, format!("note-{key}"), label(s, note))
            .w_full()
            .items_start()
            .gap(space::S)
            .padding(space::M)
            .radius(corner::MENU)
            .fill(look.raised)
            .hover(look.selected)
            .border(size::LINE, look.line)
            .transition(motion::arrive())
            .child(el().w(3.0).h(40.0).shrink_by(0.0).radius(1.5).fill(color))
            .child(words)
            .child(shut)
            .on_press(move |s: &mut H, tx: &mut Tx| {
                close(s, &key);
                s.go(opens.clone(), tx);
            })
    });
    let stack = col()
        .key("notes")
        .role("status")
        .label("News")
        .pin(None, Some(size::HEADING + space::M), Some(space::L), None)
        .w(360.0)
        .gap(space::S)
        .motion(motion::ASIDE)
        .children(rows);
    Some(row().key("notes-layer").pin(Some(0.0), Some(0.0), Some(0.0), None).h(0.0).child(stack))
}
