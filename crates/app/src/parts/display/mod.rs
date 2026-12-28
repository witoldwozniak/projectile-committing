//! The "Display" part: files side by side in OpenCode's viewer, until ours replaces it.

mod files;
mod panes;

use std::time::{Duration, Instant};

use display::{Ask, DisplayHost, Missing, Question, State};
use opencode_feature_files::watch as follow_files;
use rune::{KeyEvent, Tx, Waker};
use types::{Item, Update, tracker};

use crate::app::{App, Page};
use files::Files;

pub use panes::view;

/// How long to wait before asking again for a canvas that didn't load.
const ASK_AGAIN: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Part {
    pub state: State,
    files: Files,
    /// When to ask again for the open canvas, which didn't load.
    again: Option<Instant>,
}

impl Part {
    pub fn attach(&mut self, waker: &Waker) {
        self.files.attach(waker);
    }

    /// `session` was deleted.
    pub fn forget(&mut self, session: &str) {
        self.state.canvases.forget(session);
    }
}

impl DisplayHost for App {
    fn display(&self) -> &State {
        &self.display.state
    }
    fn display_mut(&mut self) -> &mut State {
        &mut self.display.state
    }
}

pub fn forget_files(s: &mut App, session: &str) {
    s.forget_files(session);
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    display::hear(s, update, tx);
    match update {
        Update::Connected => {
            s.display.state.canvases.gap();
            if s.page == Page::Talk {
                read_canvas(s);
            }
            s.follow_files_again();
        }
        Update::PluginsChanged if s.display.state.canvases.plugins_changed() && s.page == Page::Talk => read_canvas(s),
        _ => {}
    }
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::display::hear_tracker(s, update, tx);
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ::display::key(s, ev, tx)
}

/// Passes the server's events on to OpenCode's file viewer. Returns whether there were any.
pub fn watch(s: &mut App) -> bool {
    let events = s.agents.raw_events();
    for (ty, data) in &events {
        follow_files::on_event(s, ty, data, data["sessionID"].as_str().unwrap_or_default());
    }
    !events.is_empty()
}

/// Tells the plugin about a divider that came to rest, and keeps the viewer at what the agent shows.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    match s.display.state.canvases.rested(Instant::now()) {
        Ok(question) => question.into_iter().for_each(|question| put(s, question)),
        Err(left) => tx.wake_after(left),
    }
    ask_again(s, tx);
    let changed = ::display::poll(s, tx) | s.place_files(tx) | opencode_feature_files::poll_files(s, tx);
    s.aim_files(tx);
    changed
}

/// Asks again for the open canvas when it didn't load. A lost connection asks for everything when it's back, and without
/// the plugin there is nothing to read.
fn ask_again(s: &mut App, tx: &mut Tx) {
    let missing = s.display.state.canvases.missing(s.here());
    let failed = s.page == Page::Talk && s.store.offline.is_none() && matches!(missing, Some(Missing::Failed(_)));
    if !failed {
        s.display.again = None;
        return;
    }
    let due = *s.display.again.get_or_insert_with(|| Instant::now() + ASK_AGAIN);
    let left = due.saturating_duration_since(Instant::now());
    if left.is_zero() {
        s.display.again = None;
        read_canvas(s);
    } else {
        tx.wake_after(left);
    }
}

fn put(s: &mut App, question: Question) {
    let ticket = s.ask(question.command());
    s.display.state.canvases.asked(ticket, question);
}

/// Asks for the open canvas, unless it's here or on its way.
pub fn read_canvas(s: &mut App) {
    let (session, directory) = (s.here().to_owned(), s.writing().directory.clone());
    let question = s.display.state.canvases.read(&session, &directory);
    question.into_iter().for_each(|question| put(s, question));
}

fn ask(s: &mut App, session: &str, ask: Ask) {
    let directory = s.directory_of(session).expect("a session with a canvas was opened").to_owned();
    let question = s.display.state.canvases.ask(session, &directory, ask);
    put(s, question);
}

fn move_divider(s: &mut App, split: &str, ratio: f32, tx: &mut Tx) {
    let (session, directory) = (s.here().to_owned(), s.writing().directory.clone());
    let before = s.display.state.canvases.move_divider(&session, &directory, split, ratio, Instant::now());
    before.into_iter().for_each(|question| put(s, question));
    tx.instant();
}

/// Shows `item` on the display of the open session.
pub fn show(s: &mut App, item: Item) {
    match item {
        Item::File { path, .. } => {
            let session = s.here().to_owned();
            ask(s, &session, Ask::Show { file: path });
        }
        _ => s.problem = Some("The display shows only files so far.".into()),
    }
}

pub fn follow(s: &mut App, session: &str, link: &str, tx: &mut Tx) {
    // OpenCode's viewer takes every link for one in the open session.
    assert_eq!(session, s.here(), "a link in a session that isn't open");
    opencode_feature_files::open_reply_link(s, link, tx);
}

/// What to say above the text box. Without a canvas to show, the reason stands in its place.
pub fn trouble(s: &App) -> Option<String> {
    let canvases = &s.display.state.canvases;
    match canvases.missing(s.here()) {
        Some(Missing::Failed(why)) if canvases.get(s.here()).is_some() => {
            Some(format!("The canvas may have changed since: {why}"))
        }
        _ => None,
    }
}
