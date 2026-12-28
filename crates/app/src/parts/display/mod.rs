//! The "Display" part: connects the display to this window.

use display::{DisplayHost, State, TerminalConfig, TerminalSession};
use host::Beside;
use rune::{El, Tx, Waker};
use types::Item;

use crate::app::{App, Page};

pub use display::{follow, forget, hear, hear_tracker, ime, key, layer, poll, read, trouble};

#[derive(Default)]
pub struct Part {
    pub state: State,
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
    fn terminal(&self, id: &str, config: TerminalConfig) -> Result<TerminalSession, String> {
        self.agents.terminal(id, config, App::waker(self))
    }
}

pub fn view(s: &App) -> El {
    display::view(s, App::here(s))
}

/// Shows `item` on the display of the open session, or in the dialog.
pub fn show(s: &mut App, item: Item, how: Beside, tx: &mut Tx) {
    let session = App::here(s).to_owned();
    if how != Beside::Over {
        // Otherwise it would open unseen in a window with room for the chat only.
        s.projects.canvas_first = true;
    }
    display::show(s, &session, item, how, tx);
}
