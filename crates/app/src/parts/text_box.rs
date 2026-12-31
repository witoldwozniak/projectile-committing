//! The "Text box" part in the window.

use rune::{El, KeyEvent, Tx, Waker};
use serde_json::{Map, Value};
use text_box::{State, TextBoxHost};
use types::{Command, Ticket, Update, tracker};

use crate::app::{App, Page};

#[derive(Default)]
pub struct Part {
    pub state: State,
    /// Why the agents and models on offer may be out of date.
    pub problem: Option<String>,
}

impl TextBoxHost for App {
    fn knows_all(&self) -> bool {
        self.lists == (true, true)
    }
    fn text_box(&self) -> &State {
        &self.text_box.state
    }
    fn text_box_mut(&mut self) -> &mut State {
        &mut self.text_box.state
    }
    fn waker(&self) -> Waker {
        App::waker(self)
    }
    fn duels(&self, model: &types::ModelChoice) -> Option<String> {
        ::duel::won(self, model)
    }
    fn take<T>(&mut self, part: &str, change: impl FnOnce(&mut Map<String, Value>) -> T) -> Result<T, String> {
        self.kept.take(part, change)
    }
    fn keep_file(&mut self, known: Option<&str>, content: &str) -> Option<Result<String, String>> {
        Some(self.kept.keep_file(known, content))
    }
    fn kept_file(&self, name: &str) -> Result<Option<String>, String> {
        self.kept.kept_file(name)
    }
    fn chat_with_keyboard(&self) -> Option<String> {
        // An Escape that was for a program in a terminal would stop the agent.
        (self.page == Page::Talk && !crate::keyboard::types_for_nobody(self)).then(|| self.talks_in().to_owned())
    }
    fn goes_back(&mut self, session: &str, to: &str, files: bool, ticket: Ticket) {
        ::conversation::went_back(self, session, to, files, ticket);
    }
    fn answers_to(&self, session: &str) -> Option<El> {
        ::projects::folder_note(self, session).or_else(|| ::projects::asked_here(self, session))
    }
    fn only_answers(&self, session: &str) -> bool {
        self.store.family.parent(session).is_some()
    }
    fn beside_microphone(&self, session: &str) -> Option<El> {
        // The answer to a Worker is written.
        (!self.only_answers(session)).then(|| voice_view::button(self, session))
    }
    fn show_large(&mut self, session: &str, at: usize, tx: &mut Tx) {
        ::display::show_drafted(self, session, at, tx);
    }
    fn no_dictation(&self) -> Option<String> {
        super::voice::no_dictation(self)
    }
    fn before_dictation(&self) -> Option<text_box::dictation::First> {
        Some(super::voice::before_dictation(self))
    }
    fn sent(&mut self, session: &str, message: &str, from_field: bool, _: &mut Tx) {
        self.arrange();
        // Nobody did anything just now when one goes out that waited: what they look at stays, and so does an error.
        if from_field {
            ::display::sent(self, session);
            self.problem = None;
            self.earlier.clear();
            // The message flies to its place, and the messages scroll to their end.
            super::conversation::sent(self, session, message, &format!("text-box-{session}/prompt"));
        }
    }
}

pub use ::text_box::view;

/// A key that nothing with the focus took. While something waits in its place there is no text box to use.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // Escape stops the agent also while voice is on. The other keys open what belongs to the text box.
    let session = s.talks_in().to_owned();
    let voice = super::voice::is_on(s, &session) && ev.key != rune::Key::Escape;
    let covered = super::approvals::waits(s, &session) || voice;
    s.writes_in(&session) && !covered && ::text_box::key(s, ev, tx)
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::text_box::hear_tracker(s, update, tx);
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    ::text_box::poll(s, tx)
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    text_box::hear(s, update, tx);
    match update {
        Update::Connected => load_catalog(s),
        // One for a folder that was open before is asked for again when that opens.
        Update::Catalog { directory, catalog } if *directory == s.writing().directory => {
            s.text_box.problem = catalog.as_ref().err().cloned();
        }
        _ => {}
    }
}

fn load_catalog(s: &mut App) {
    let directory = s.writing().directory.clone();
    s.ask(Command::Catalog { directory });
}

/// The window shows a session in another folder now.
pub fn moved(s: &mut App) {
    s.text_box.problem = None;
    load_catalog(s);
}
