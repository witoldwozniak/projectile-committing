//! Writes down what is on screen, where and when, for marks that somebody makes on a picture of the window
//! (`crates/pointing`). It stays in memory.
//!
//! Before a frame, the state says what will be drawn next, and the rectangles are those of what was drawn last. So this
//! keeps what the last frame showed, and writes it down with its rectangles before the next one, with the time of the
//! last. Nothing is drawn in between, so that is right also after minutes without a frame. Rune tells where things are one
//! frame later, so a rectangle can be late by one frame. Whoever looks for a mark leaves more room than that.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use pointing::{Record, Row, Shown, View, What};
use rune::El;
use types::{Item, Profile, Time};

use crate::kind::Kind;
use crate::{DisplayHost, State, files, seen};

/// What was on screen in the last ten minutes, for the part "Pointing at the display".
pub fn record(state: &State) -> &Record {
    &state.kept.record
}

/// Signs of a line that are kept. A message quotes no more.
const MOST: usize = 200;

/// What this file keeps.
#[derive(Default)]
pub struct Kept {
    record: Record,
    /// Where things stand in the window: the display, and what is in a tab or in the dialog.
    rects: HashMap<String, [f32; 4]>,
    last: Option<Last>,
}

/// What the last frame showed.
struct Last {
    /// By the clock of the window. The state is looked at several times for one frame, and the last time counts.
    clock: f64,
    at: Time,
    directory: String,
    things: Vec<Thing>,
}

struct Thing {
    /// Its rectangle in [`Kept::rects`].
    key: String,
    what: What,
    /// A file whose text or picture has a rectangle of its own, and the key of its view.
    file: Option<(files::Id, String)>,
}

/// The key of the element whose place is kept under `key`.
pub fn place_key(key: &str) -> String {
    format!("place-{key}")
}

/// Has the place of `el` in the window kept under `key`.
pub fn placed<H: DisplayHost>(el: El, key: String) -> El {
    // Without a key of its own it would take over from another tab, and then nobody says where it is.
    watched::<H>(rune::col().key(place_key(&key)).w_full().h_full().child(el), key)
}

/// The same for an element that nobody else measures.
pub fn watched<H: DisplayHost>(el: El, key: String) -> El {
    el.on_layout_tx(move |s: &mut H, rect, tx| {
        s.display_mut().kept.rects.insert(key.clone(), rect);
        // Nothing is drawn with it.
        tx.live_only();
    })
}

/// The key for [`placed`] of what is in `tab`, or in the dialog, and of the text in it.
pub fn key(session: &str, tab: Option<&str>) -> String {
    format!("{session}/{}", tab.unwrap_or("over"))
}

/// The key for the text or the picture of a file, without the lines of buttons above it.
pub fn inner_key(view: &str) -> String {
    format!("inner/{view}")
}

/// Runs before each frame, before anything changes what is on screen.
pub fn note<H: DisplayHost>(s: &mut H) {
    let clock = s.clock();
    if s.display().kept.last.as_ref().is_some_and(|last| last.clock != clock) {
        let last = s.display_mut().kept.last.take().expect("there is one");
        let shown = shown(s, last);
        s.display_mut().kept.record.note(shown);
    }
}

/// Runs before each frame, after everything that changes what is on screen.
pub fn keep<H: DisplayHost>(s: &mut H) {
    let seen = seen(s);
    // The dialog lies over all of the display.
    let over = seen.iter().any(|seen| seen.tab.is_none());
    let things = seen.iter().filter(|seen| seen.tab.is_none() == over);
    let directory = seen.last().map(|seen| seen.directory.clone()).unwrap_or_default();
    let things: Vec<Thing> = things.filter_map(|seen| thing(s, seen)).collect();
    let (clock, at) = (s.clock(), s.now());
    // What was closed can come back in another place.
    let keys: Vec<String> = seen.iter().flat_map(keys).collect();
    s.display_mut().kept.rects.retain(|key, _| keys.contains(key));
    let views: Vec<String> = seen.iter().filter_map(view_of).collect();
    s.display_mut().files.only_on(&views);
    s.display_mut().kept.last = Some(Last { clock, at, directory, things });
}

/// The key of the view of a file.
fn view_of(seen: &crate::Seen) -> Option<String> {
    match &seen.item {
        Item::File { path, .. } => Some(files::key(seen.tab.as_deref(), path)),
        _ => None,
    }
}

/// Everything that is measured of it.
fn keys(seen: &crate::Seen) -> Vec<String> {
    let inner = view_of(seen).map(|view| inner_key(&view));
    inner.into_iter().chain([key(&seen.session, seen.tab.as_deref())]).collect()
}

fn thing<H: DisplayHost>(s: &H, seen: &crate::Seen) -> Option<Thing> {
    let mut file = None;
    let mut key = key(&seen.session, seen.tab.as_deref());
    let what = match &seen.item {
        // Its text isn't known here, and it can look like anything.
        Item::File { path, .. } if s.edits(&(seen.directory.clone(), path.clone())) => {
            What::File { path: path.clone() }
        }
        Item::File { path, .. } => {
            let id = (seen.directory.clone(), path.clone());
            let path = path.clone();
            let view = files::key(seen.tab.as_deref(), &path);
            let inner = inner_key(&view);
            match s.display().files.on_screen(&id)? {
                files::OnScreen::Text(version) => {
                    (key, file) = (inner, Some((id, view)));
                    What::Lines { path, version, rows: Vec::new(), words: "".into() }
                }
                files::OnScreen::View(Kind::Page) => What::OwnPage { path },
                files::OnScreen::View(Kind::Picture) => {
                    (key, file) = (inner, Some((id, view)));
                    What::Picture { path }
                }
                files::OnScreen::View(_) => What::File { path },
            }
        }
        Item::Folder { .. } => What::Folder,
        Item::Changes { .. } => What::Changes,
        // The address of the user's own page is known here, and goes no further.
        Item::Web { profile: Profile::User, .. } => What::Page { address: None },
        Item::Web { address, profile: Profile::Agents } => What::Page { address: Some(address.clone()) },
        Item::Terminal { name, .. } => What::Terminal { name: name.clone() },
        Item::Chat { .. } => What::Chat,
        // It is neither the file as it is nor what changed already, and `What` has no name for it.
        Item::Asked { .. } => return None,
        // It is no file of the project, and `What` has no name for it.
        Item::Attached { .. } => return None,
        // No agent hears of a duel that the user judges.
        Item::Duel { .. } => return None,
    };
    Some(Thing { key, what, file })
}

/// The last frame, with where everything stood in it.
fn shown<H: DisplayHost>(s: &H, last: Last) -> Shown {
    let state = s.display();
    let view = |thing: Thing| {
        let Thing { key, mut what, file } = thing;
        let mut rect = *state.kept.rects.get(&key)?;
        match (&mut what, file) {
            (What::Lines { rows, words, version, .. }, Some((id, view))) => {
                (*rows, *words) = state.files.rows(&id, &view, rect, *version)?
            }
            (What::Picture { .. }, Some((id, _))) => rect = state.files.picture_in(&id, rect)?,
            _ => {}
        }
        Some(View { rect, what })
    };
    // Something without a rectangle wasn't drawn yet, so nothing is known of what is beside it either.
    let views: Option<Vec<View>> = last.things.into_iter().map(view).collect();
    let views = if s.covered() { Vec::new() } else { views.unwrap_or_default() };
    let window = s.window().unwrap_or_default();
    Shown { at: last.at, window, larger: s.larger(), directory: last.directory, views }
}

/// The rows of a text that are to be seen in `rect`, each with where it begins in the text.
pub fn rows(layout: &rune_kit::CodeLayoutHandle, rect: [f32; 4]) -> Option<Vec<(Row, usize)>> {
    let ([_, top, _, _], text) = (layout.text_rect()?, layout.snapshot()?);
    let [_, from, _, height] = rect;
    let until = from + height;
    let mut rows = Vec::new();
    let mut y = (from - top).max(0.0);
    while let Some(row) = text.visual_row_at_y(y) {
        let (first, last) = (top + row.y, top + row.y + row.height);
        // The last one is also given for whatever is below it.
        if first >= until || last <= from || row.height <= 0.0 {
            break;
        }
        let line = u32::try_from(row.source_line).ok()? + 1;
        rows.push((Row { top: first.max(from), bottom: last.min(until), line }, row.byte_start));
        y = row.y + row.height + 0.1;
        if text.visual_row_at_y(y).is_none_or(|next| next.visual_row <= row.visual_row) {
            break;
        }
    }
    Some(rows)
}

/// What the lines of some rows begin with.
#[derive(Default)]
pub struct Words(RefCell<(u64, Vec<u32>, Arc<str>)>);

impl Words {
    /// `text` is `None` when the file has another one since the rows were drawn. Then the words are those that were read
    /// before for the same rows, or none.
    pub fn of(&self, version: u64, rows: &[(Row, usize)], text: Option<&str>) -> Arc<str> {
        let last = &mut *self.0.borrow_mut();
        let lines: Vec<u32> = rows.iter().map(|(row, _)| row.line).collect();
        if last.0 == version && last.1 == lines {
            return last.2.clone();
        }
        let Some(text) = text else { return "".into() };
        let mut words = String::new();
        let mut before = None;
        for (row, at) in rows.iter().filter(|(row, _)| before.replace(row.line) != Some(row.line)) {
            debug_assert!(row.line > 0, "lines are counted from 1");
            // The first row can be in the middle of a long line.
            let start = text.get(..*at).and_then(|before| before.rfind('\n')).map_or(0, |end| end + 1);
            words.extend(text.get(start..).unwrap_or_default().chars().take_while(|c| *c != '\n').take(MOST));
            words.push('\n');
        }
        *last = (version, lines, words.into());
        last.2.clone()
    }
}

/// Gives each text of a file a number.
#[derive(Default)]
pub struct Versions(RefCell<(u64, String)>);

impl Versions {
    pub fn of(&self, text: &str) -> u64 {
        let (number, last) = &mut *self.0.borrow_mut();
        if last != text {
            *number += 1;
            text.clone_into(last);
        }
        *number
    }
}

/// Where a text stands in each view of its file: the same one can be in a tab and in the dialog at once, and Rune tells
/// of a view only when it moves.
#[derive(Default)]
pub struct Layouts(RefCell<HashMap<String, rune_kit::CodeLayoutHandle>>);

impl Layouts {
    pub fn of(&self, view: &str) -> rune_kit::CodeLayoutHandle {
        self.0.borrow_mut().entry(view.to_owned()).or_default().clone()
    }

    pub fn only(&self, on: &[String]) {
        self.0.borrow_mut().retain(|view, _| on.contains(view));
    }
}
