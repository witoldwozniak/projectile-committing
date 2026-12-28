//! The "Display" part: connects the display to this window.

use std::cell::Cell;

use display::{DisplayHost, Drawn, Raw, State, TerminalConfig, TerminalSession};
use host::{Beside, Host};
use pdf::{Pdf, PdfHost, Pdfs};
use rune::{El, Tx, Waker};
use types::Item;

use crate::app::{App, Page};

pub use display::{follow, forget, hear, hear_tracker, ime, key, layer, quit, read, record, saving, to_keep, trouble};

#[derive(Default)]
pub struct Part {
    pub state: State,
    /// The size of the window's content, when the display was in the last frame.
    pub window: Cell<Option<[f32; 2]>>,
    /// Whether nobody saw it there: it wasn't drawn, or something of the window lay over it.
    pub hidden: Cell<bool>,
    pdfs: Pdfs,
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
    fn duel(&self, duel: &str) -> El {
        ::duel::view(self, duel)
    }
    fn more(&self, _: &str) -> Vec<El> {
        let button = look::button(Host::look(self), "open-duel", "Duel: one task for several models");
        vec![button.on_press(|s: &mut App, tx: &mut Tx| ::duel::open_start(s, tx))]
    }
    fn draws(&self, path: &str) -> bool {
        pdf::is(path)
    }
    fn draw(&self, file: Drawn) -> El {
        let bytes = match file.content {
            // One without pictures can be all letters.
            Raw::Text(text) => text.as_bytes(),
            Raw::Bytes(bytes) => bytes,
        };
        let (key, (folder, path)) = (file.key.as_str(), file.file);
        let file =
            pdf::File { key, session: file.session, folder, path, bytes, version: file.version, from: file.from };
        pdf::draw(self, &self.display.pdfs, file, &App::waker(self))
    }
}

impl PdfHost for App {
    fn pdf(&self, key: &str) -> Option<&Pdf> {
        self.display.pdfs.get(key)
    }
    fn pdf_mut(&mut self, key: &str) -> Option<&mut Pdf> {
        self.display.pdfs.get_mut(key)
    }
}

/// The window is gone, and nobody can keep it open any more.
pub fn end(s: &mut App) {
    s.display.pdfs.quit();
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let waker = App::waker(s);
    display::poll(s, tx) | s.display.pdfs.poll(&waker, tx)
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
