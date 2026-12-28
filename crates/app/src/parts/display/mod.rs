//! The "Display" part: connects the display to this window, and the editors to the display (`editors.rs`).

use display::{DisplayHost, Drawn, Id, OwnPage, State, TerminalConfig, TerminalSession};
use host::Beside;
use rune::{El, Tx, Waker};
use serde_json::Value;
use types::{Item, Update};

use crate::app::{App, Page};

mod editors;

pub use display::{follow, forget, hear_tracker, ime, key, layer, read, trouble};
pub use editors::shows_itself;

#[derive(Default)]
pub struct Part {
    pub state: State,
    pub editors: editors::Part,
}

impl DisplayHost for App {
    fn display(&self) -> &State {
        &self.display.state
    }
    fn display_mut(&mut self) -> &mut State {
        &mut self.display.state
    }
    fn waker(&self) -> Waker {
        App::waker(self)
    }
    fn here(&self) -> Option<String> {
        // Also a new conversation, which the harness doesn't have yet.
        (self.page == Page::Talk).then(|| App::here(self).to_owned())
    }
    fn bring_forward(&mut self) {
        self.projects.canvas_first = true;
    }
    fn terminal(&self, id: &str, config: TerminalConfig) -> Result<TerminalSession, String> {
        self.agents.terminal(id, config, App::waker(self))
    }
    fn edits(&self, path: &str) -> bool {
        ::editors::editor(path).is_some()
    }
    fn edit(&mut self, file: &Id, tx: &mut Tx) {
        editors::needs(self, file, tx);
    }
    fn editor(&self, session: &str, file: &Id, over: bool) -> El {
        editors::view(self, session, file, over)
    }
    fn draw(&self, file: Drawn) -> El {
        unreachable!("no part draws {}", file.file.1)
    }
    fn own_pages(&self) -> Vec<OwnPage> {
        editors::pages(self)
    }
    fn more(&self, session: &str) -> Vec<El> {
        editors::buttons(self, session)
    }
}

pub fn view(s: &App) -> El {
    display::view(s, App::here(s))
}

/// Shows `item` on the display of the open session, or in the dialog.
pub fn show(s: &mut App, item: Item, how: Beside, tx: &mut Tx) {
    let session = App::here(s).to_owned();
    display::show(s, &session, item, how, tx);
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    display::hear(s, update, tx);
    editors::hear(s, update, tx);
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let changed = display::poll(s, tx);
    editors::poll(s, tx) | changed
}

/// The window closes: see `closing.rs`.
pub fn quit(s: &mut App, tx: &mut Tx) {
    display::quit(s, tx);
    ::editors::quit(s, tx);
}

/// The files that something the person did is on its way to.
pub fn saving(s: &App) -> Vec<String> {
    display::saving(s).into_iter().chain(::editors::saving(&s.display.editors.state)).collect()
}

/// What to keep for the next window, and under which name.
pub fn to_keep(s: &App) -> Vec<(&'static str, Value)> {
    let edited = ::editors::to_keep(&s.display.editors.state).map(|kept| (::editors::UNSAVED, kept));
    display::to_keep(s).into_iter().chain(edited).collect()
}
