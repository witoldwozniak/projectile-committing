//! The "Text box" part in the window. The requests that wait in its place are still drawn by OpenCode's code, which knows
//! only OpenCode's text box: [`ComposerHost`] is here for that, and goes with it.

use opencode_ui::palette::Pal;
use opencode_ui::style::DOCK_SIDE;
use rune::{El, KeyEvent, TextEdit, Transition, Tx, Waker, col};
use serde_json::{Map, Value};
use session_view::composer::{self, ComposerHost};
use session_view::dock;
use text_box::{State, TextBoxHost};
use types::agents::When;
use types::{Command, Update, tracker};

use crate::app::App;

#[derive(Default)]
pub struct Part {
    pub state: State,
    /// Why the agents and models on offer may be out of date.
    pub problem: Option<String>,
}

impl TextBoxHost for App {
    fn text_box(&self) -> &State {
        &self.text_box.state
    }
    fn text_box_mut(&mut self) -> &mut State {
        &mut self.text_box.state
    }
    fn waker(&self) -> Waker {
        App::waker(self)
    }
    fn take<T>(&mut self, part: &str, change: impl FnOnce(&mut Map<String, Value>) -> T) -> Result<T, String> {
        self.kept.take(part, change)
    }
    fn sent(&mut self, session: &str, message: &str, _: &mut Tx) {
        self.problem = None;
        self.arrange();
        // The message flies to its place, and the messages scroll to their end.
        super::conversation::sent(self, session, message, &format!("text-box-{session}/prompt"));
    }
}

/// The text box of the open conversation, or the request that waits in its place.
pub fn view(s: &App, p: &Pal) -> El {
    match composer::request_dock(s, p) {
        Some(request) => col().key("dock").w_full().center().px(DOCK_SIDE).pb(DOCK_SIDE).child(request),
        None => ::text_box::view(s, s.here()),
    }
}

/// A key that nothing with the focus took. While a request waits there is no text box to use.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    s.writes() && dock::shown(s).is_none() && ::text_box::key(s, ev, tx)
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

impl ComposerHost for App {
    fn composer_edit(&self) -> &TextEdit {
        &self.writing().edit
    }
    fn composer_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.writing_mut().edit
    }
    fn composer_busy(&self) -> bool {
        self.store.works(self.here())
    }
    fn composer_send(&mut self, tx: &mut Tx) {
        let session = self.here().to_owned();
        text_box::send(self, &session, When::Now, tx);
    }
    fn composer_stop(&mut self, tx: &mut Tx) {
        self.stop(tx);
    }
    fn composer_face(&self, p: &Pal) -> Option<Vec<El>> {
        dock::face(self, p)
    }
    fn composer_face_transition(&self) -> Transition {
        dock::face_transition(&self.conversation.knobs)
    }
    fn composer_face_bare(&self) -> bool {
        dock::bare(self)
    }
}
