//! The "Display" part: connects the display to this window, and to the display PDFs and the editors (`editors.rs`).

use std::cell::Cell;
use std::collections::HashMap;

use display::{DisplayHost, Drawn, Focus, Id, More, OwnPage, Raw, State, TerminalConfig, TerminalSession};
use host::{Beside, Host};
use pdf::{Pdf, PdfHost, Pdfs};
use rune::{El, KeyEvent, Tx, Waker};
use serde_json::Value;
use types::{Attachment, Item, Update};

use crate::app::{App, Page};
use crate::crash;

mod editors;

pub use display::{follow, forget, hear_tracker, ime, key, layer, read, record, trouble};
pub use editors::{presented, presenting, shows_itself};

#[derive(Default)]
pub struct Part {
    /// Boxed, because it is large and the window's state is moved as one piece.
    pub state: Box<State>,
    pub editors: editors::Part,
    /// The size of the window's content, when the display was in the last frame.
    pub window: Cell<Option<[f32; 2]>>,
    /// How many points of the desktop one of those is.
    pub larger: Cell<f32>,
    /// Whether nobody saw it there: it wasn't drawn, or something of the window lay over it.
    pub hidden: Cell<bool>,
    pdfs: Pdfs,
    /// Whether the display is in the frame that is drawn, or was in the last one, also when something lies over it.
    pub drawn: Cell<bool>,
    /// Whether that frame has the display without the main chat.
    pub alone: Cell<bool>,
    /// How large each chat on screen was drawn last, by its session, and the main one by [`MAIN`].
    pub rooms: HashMap<String, [f32; 2]>,
    /// The session of the chat on the display that has the keyboard.
    pub keyboard: Option<String>,
    /// The chats on the display that were opened, which their sessions stay for as long as they are in front.
    opened: Vec<String>,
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
    fn chat(&self, session: &str) -> El {
        crate::view::chat_beside(self, session)
    }
    fn bring_forward(&mut self) {
        super::projects::brings_display(self);
    }
    fn corner(&self) -> Vec<El> {
        super::projects::corner(self)
    }
    fn window(&self) -> Option<[f32; 2]> {
        self.display.window.get()
    }
    fn larger(&self) -> f32 {
        self.display.larger.get()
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
    fn edits(&self, file: &Id) -> bool {
        editors::edits(self, file)
    }
    fn go_to(&mut self, file: &Id, lines: (u32, u32)) -> bool {
        editors::go_to(self, file, lines)
    }
    fn other(&self, file: &Id) -> Option<El> {
        editors::other(self, file)
    }
    fn edit(&mut self, file: &Id, tx: &mut Tx) {
        editors::needs(self, file, tx);
    }
    fn editor(&self, session: &str, file: &Id, over: bool) -> El {
        editors::view(self, session, file, over)
    }
    fn focus(&mut self, file: &Id, tx: &mut Tx) -> Focus {
        editors::focus(self, file, tx)
    }
    fn pressed(&mut self, file: &Id, key: &KeyEvent, tx: &mut Tx) {
        editors::pressed(self, file, key, tx);
    }
    fn left(&self, directory: &str) -> Vec<String> {
        editors::left(self, directory)
    }
    fn is_unsaved(&self, directory: &str, path: &str) -> bool {
        editors::is_unsaved(self, directory, path)
    }
    fn own_pages(&self) -> Vec<OwnPage> {
        editors::pages(self)
    }
    fn more(&self, session: &str, roomy: bool) -> More {
        let look = Host::look(self);
        let says = "Duel: one task for several models";
        let duel = look::entry(look, "open-duel", says, &look::DUEL, "Duel", roomy);
        let duel = duel.child(look::detail("one task for several models", look.muted));
        let duel = duel.on_press(|s: &mut App, tx: &mut Tx| ::duel::open_start(s, tx));
        More { opens: vec![duel], ..editors::more(self, session, roomy) }
    }
    fn drafted(&self, session: &str) -> Vec<&Attachment> {
        ::text_box::drafted(self, session)
    }
    fn notice(&self, session: &str) -> Option<El> {
        editors::notice(self, session)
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

pub fn view(s: &App) -> El {
    s.display.hidden.set(false);
    display::view(s, App::here(s))
}

/// Shows `item` on the display that is on screen, or in the dialog. It comes from the chat with the keyboard.
pub fn show(s: &mut App, item: Item, how: Beside, tx: &mut Tx) {
    let session = s.talks_in().to_owned();
    display::show_from(s, &session, item, how, tx);
}

/// The sessions whose chat is on the display, on screen. The main chat has its own only once.
pub fn chats(s: &App) -> Vec<String> {
    let all = if s.display.drawn.get() { display::chats(s) } else { Vec::new() };
    all.into_iter().filter(|session| session != App::here(s)).collect()
}

/// The main chat in [`Part::rooms`]. It keeps its size when it shows another session, and then nobody measures it again.
pub const MAIN: &str = "";

/// The least room in which the card of a request can be read and its buttons reached: a card that doesn't fit scrolls.
const LEAST: [f32; 2] = [280.0, 260.0];

/// Whether something that waits in the chat of `session`, which is on screen, can be seen there. The tab can be in front and have
/// next to no room, such as in a low window with the list of what can be opened under it.
pub fn has_room(s: &App, session: &str) -> bool {
    let room = s.display.rooms.get(if session == App::here(s) { MAIN } else { session });
    room.is_some_and(|[width, height]| *width >= LEAST[0] && *height >= LEAST[1])
}

/// Opens what came to the front since the last frame.
fn open_chats(s: &mut App) -> bool {
    let on_screen = s.chats();
    let main = !s.display.alone.get();
    s.display.rooms.retain(|session, _| if session == MAIN { main } else { on_screen.contains(session) });
    let chats = chats(s);
    let keeps = s.display.keyboard.as_ref().is_none_or(|session| chats.contains(session));
    if !keeps {
        s.display.keyboard = None;
    }
    // One that isn't drawn keeps no keyboard. It would take it from another when it comes back. The main chat of a narrow
    // window gets it again, unless the person went on in another.
    let main = s.display.keyboard.is_none().then(|| s.here().to_owned());
    let stays = |session: &String| on_screen.contains(session) || main.as_ref() == Some(session);
    let focused = s.text_box.state.drafts().filter(|draft| draft.edit.focused).map(|draft| draft.session.clone());
    let gone: Vec<String> = focused.filter(|session| !stays(session)).collect();
    for session in gone {
        s.text_box.state.draft_mut(&session).expect("it has a draft").edit.focused = false;
    }
    if s.display.opened == chats {
        return false;
    }
    let before = std::mem::take(&mut s.display.opened);
    for session in chats {
        // One that the harness hasn't described yet is tried again.
        if before.contains(&session) || s.open_beside(&session) {
            s.display.opened.push(session);
        }
    }
    s.display.opened != before
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    if let Update::Connected = update {
        crash::take_over(s);
    }
    display::hear(s, update, tx);
    editors::hear(s, update, tx);
    if let Update::Connected = update {
        crash::took_over(s);
    }
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let waker = App::waker(s);
    let changed = display::poll(s, tx) | s.display.pdfs.poll(&waker, tx);
    editors::poll(s, tx) | changed | open_chats(s)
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

/// Whether [`to_keep`] has all that was typed. Not when what an earlier window left can't be read: that stays in its place.
pub fn keeps_all(s: &App) -> bool {
    display::keeps(s) && ::editors::to_keep(&s.display.editors.state).is_some()
}

/// What to keep for the next window, and under which name.
pub fn to_keep(s: &App) -> Vec<(&'static str, Value)> {
    let edited = ::editors::to_keep(&s.display.editors.state).map(|kept| (::editors::UNSAVED, kept));
    // Written also when it is empty, so that what an earlier window kept goes. Without a connection nothing was taken in.
    let words = edited.is_some().then(|| (::editors::words::OPEN, ::editors::words::to_keep(&s.display.editors.state)));
    display::to_keep(s).into_iter().chain(edited).chain(words).collect()
}

#[cfg(test)]
mod beside;
