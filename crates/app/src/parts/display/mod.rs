//! The "Display" part: connects the display to this window.

use std::cell::Cell;

use display::{DisplayHost, State, TerminalConfig, TerminalSession};
use host::Beside;
use rune::{El, Tx, Waker};
use types::Item;

use crate::app::{App, Page};

pub use display::{
    follow, forget, hear, hear_tracker, ime, key, layer, poll, quit, read, record, saving, to_keep, trouble,
};

#[derive(Default)]
pub struct Part {
    pub state: State,
    /// The size of the window's content, when the display was in the last frame.
    pub window: Cell<Option<[f32; 2]>>,
    /// Whether nobody saw it there: it wasn't drawn, or something of the window lay over it.
    pub hidden: Cell<bool>,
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
    fn window(&self) -> Option<[f32; 2]> {
        self.display.window.get()
    }
    fn covered(&self) -> bool {
        self.display.hidden.get()
    }
    fn terminal(&self, id: &str, config: TerminalConfig) -> Result<TerminalSession, String> {
        self.agents.terminal(id, config, App::waker(self))
    }
}

pub fn view(s: &App) -> El {
    s.display.hidden.set(false);
    display::view(s, App::here(s))
}

/// Shows `item` on the display of the open session, or in the dialog.
pub fn show(s: &mut App, item: Item, how: Beside, tx: &mut Tx) {
    let session = App::here(s).to_owned();
    display::show(s, &session, item, how, tx);
}
