//! The editors on the display: which files are open in one, and since when nobody sees them any more.

use std::collections::{BTreeMap, BTreeSet};

use display::{Id, OwnPage};
use editors::{EditorsHost, State};
use host::{Beside, Host as _};
use rune::{El, Tx, Waker, col, text};
use types::{Item, Update};

use crate::app::App;

#[derive(Default)]
pub struct Part {
    pub state: State,
    /// Where each open file was last seen, by its session.
    on: BTreeMap<Id, String>,
    /// Files that couldn't be closed, because something in them isn't saved. They stay open until they are seen again and
    /// closed once more.
    kept_open: BTreeSet<Id>,
    /// Files that the display shows by itself, and that the user has opened in an editor all the same.
    asked_for: BTreeSet<Id>,
}

impl EditorsHost for App {
    fn editors(&self) -> &State {
        &self.display.editors.state
    }
    fn editors_mut(&mut self) -> &mut State {
        &mut self.display.editors.state
    }
    fn waker(&self) -> Waker {
        App::waker(self)
    }
    fn has_clipboard(&self) -> bool {
        true
    }
    fn show_file(&mut self, session: Option<&str>, directory: &str, path: &str, tx: &mut Tx) {
        let id = (directory.to_owned(), path.to_owned());
        let gone = self.display.editors.state.file(directory, path).is_some_and(editors::File::is_gone);
        if session.is_none() && gone {
            // A tab can only have a file that is there.
            self.display.editors.kept_open.insert(id);
            let words = "It waits under \"+\" on the display.";
            let said = self.problem.take().map_or(words.to_owned(), |problem| format!("{problem}. {words}"));
            return self.say(said.replace("..", "."));
        }
        let on = |session: &&str| display::DisplayHost::directory(self, session).as_deref() == Some(directory);
        let last = self.display.editors.on.get(&id).map(|session| &**session);
        // The open session first: a tab that comes back is no use where the person isn't.
        let found = session.into_iter().chain([App::here(self)]).chain(last).find(on).map(str::to_owned);
        if session.is_none() {
            self.display.editors.kept_open.insert(id);
        }
        match found {
            Some(session) => {
                let item = Item::File { path: path.to_owned(), lines: None };
                display::show(self, &session, item, Beside::Tab, tx);
            }
            // Whoever made it is told where it is, and one that isn't saved has been spoken of.
            None if session.is_some() => self.say(format!("The new file is {path}, in {directory}.")),
            None => {}
        }
    }
    fn page(&self, _: &str, address: &str) -> El {
        let pages = pages(self);
        let file = pages.iter().find(|page| page.address == address).map(|page| &*page.file.1);
        display::own_page(self, address, file.unwrap_or_default())
    }
}

pub fn shows_itself(s: &App, update: &Update) -> bool {
    editors::shows_itself(&s.display.editors.state, update)
}

pub fn edits(s: &App, file: &Id) -> bool {
    editors::editor(&file.1).is_some() || s.display.editors.asked_for.contains(file)
}

pub fn go_to(s: &mut App, file: &Id, lines: (u32, u32)) -> bool {
    editors::go_to(&mut s.display.editors.state, &file.0, &file.1, lines)
}

/// Between the text of a file and the editor that can open it too, such as a table for a list in JSON.
pub fn other(s: &App, file: &Id) -> Option<El> {
    let editor = editors::also(&file.1)?;
    let words = if edits(s, file) { "Source".to_owned() } else { format!("Open as a {}", editor.name()) };
    let file = file.clone();
    let button = look::button(&s.look, &format!("other-{}/{}", file.0, file.1), &words).h(s.look.icon);
    Some(button.on_press(move |s: &mut App, _: &mut Tx| {
        let asked_for = &mut s.display.editors.asked_for;
        if !asked_for.remove(&file) {
            asked_for.insert(file.clone());
        }
    }))
}

/// `file` is on screen.
pub fn needs(s: &mut App, file: &Id, tx: &mut Tx) {
    let here = App::here(s).to_owned();
    s.display.editors.on.insert(file.clone(), here);
    // Also one that is about to be closed: it stays open then.
    editors::open(s, &file.0, &file.1, tx);
}

pub fn view(s: &App, session: &str, file: &Id, over: bool) -> El {
    let note = |words: &str| {
        let words = text(words.to_owned()).font(look::text::BODY).color(s.look.muted);
        col().w_full().h_full().center().child(words)
    };
    // The same editor can't be drawn twice.
    let front = |canvas: &display::Canvas| {
        let is = |side: &display::Side| matches!(&side.front().item, Item::File { path, .. } if *path == file.1);
        canvas.sides.iter().any(is)
    };
    if over && s.display.state.canvases.get(session).is_some_and(front) {
        return note("This file is open on the display.");
    }
    if !s.display.editors.state.is_open(&file.0, &file.1) {
        return note("Opening the file…");
    }
    editors::view(s, session, &file.0, &file.1)
}

/// The files in `directory` that couldn't be closed and that nobody sees now.
pub fn left(s: &App, directory: &str) -> Vec<String> {
    let Part { state, kept_open, .. } = &s.display.editors;
    let waits = kept_open.iter().filter(|(one, path)| one == directory && state.is_open(one, path));
    waits.map(|(_, path)| path.clone()).collect()
}

pub fn pages(s: &App) -> Vec<OwnPage> {
    let state = &s.display.editors.state;
    let page = |file: Id| Some(OwnPage { address: state.address(&file.0, &file.1)?.to_owned(), file });
    state.open().into_iter().filter_map(page).collect()
}

pub fn buttons(s: &App, session: &str) -> Vec<El> {
    let directory = display::DisplayHost::directory(s, session);
    directory.map_or_else(Vec::new, |directory| editors::buttons(s, session, &directory))
}

pub fn notice(s: &App, session: &str) -> Option<El> {
    editors::notice(s, session, &display::DisplayHost::directory(s, session)?)
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    editors::hear(s, update, tx);
    if let Update::Connected = update {
        editors::restore(s, tx);
    }
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    if s.closing.is_none() {
        editors::go_on(&mut s.display.editors.state);
    }
    close(s, tx);
    let changed = editors::poll(s, tx);
    for file in editors::typed(&mut s.display.editors.state) {
        display::typing(s, &file);
    }
    changed
}

/// Closes the files that are on no display any more. A display that isn't loaded now may still have one, so nothing of its
/// folder is closed.
fn close(s: &mut App, tx: &mut Tx) {
    let open = s.display.editors.state.open();
    if open.is_empty() {
        return;
    }
    let (mut seen, mut unclear) = (BTreeSet::new(), BTreeSet::new());
    for (session, files) in display::shown(s) {
        match files {
            // One that shows as text again isn't in its editor any more.
            Some(files) => seen.extend(files.into_iter().filter(|file| edits(s, file))),
            None => unclear.extend(display::DisplayHost::directory(s, &session)),
        }
    }
    s.display.editors.kept_open.retain(|file| !seen.contains(file));
    for file in open {
        if seen.contains(&file) || unclear.contains(&file.0) || s.display.editors.kept_open.contains(&file) {
            continue;
        }
        if let Err(why) = editors::close(s, &file.0, &file.1, tx) {
            s.say(format!("{} was closed and isn't saved: {why}", file.1));
            s.show_file(None, &file.0, &file.1, tx);
        }
    }
    let Part { state, on, .. } = &mut s.display.editors;
    on.retain(|file, _| state.is_open(&file.0, &file.1));
}
