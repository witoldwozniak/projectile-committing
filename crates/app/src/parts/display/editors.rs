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
    /// The file whose page has the whole screen, and whether it was asked to end that.
    presents: Option<(Id, bool)>,
    /// Files that the display shows by itself, and that the user has opened in an editor all the same.
    asked_for: BTreeSet<Id>,
    /// The new file on each tab, by the session and the tab. `None`: what an earlier window kept of it wasn't read yet.
    new: Option<New>,
    /// The session whose list of what can be opened is on screen.
    offers: Option<String>,
}

type New = BTreeMap<String, BTreeMap<String, Id>>;

/// The name under which the window keeps the new files on tabs. A file can be kept while no window is open, and what is left of
/// it finds it by its tab then.
const NEW: &str = "editors-new";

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
    fn present(&mut self, place: &Id, on: bool, tx: &mut Tx) -> bool {
        let presents = &mut self.display.editors.presents;
        if on {
            *presents = Some((place.clone(), false));
        } else if presents.as_ref().is_some_and(|(file, _)| file == place) {
            *presents = None;
        }
        tx.set_full_screen(on);
        true
    }
    fn makes(&mut self, session: &str) -> u64 {
        display::makes(self, session)
    }
    fn made(&mut self, made: u64, path: &str) {
        display::made(self, made, path);
    }
    fn not_made(&mut self, made: u64) {
        display::not_made(self, made);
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

/// The page that has the whole screen, in place of the rest of the window.
pub fn presented(s: &App) -> Option<El> {
    let (file, _) = s.display.editors.presents.as_ref()?;
    let address = s.display.editors.state.address(&file.0, &file.1)?;
    Some(col().key("presents").w_full().h_full().child(s.page("", address)))
}

/// While a page has the whole screen, every key is for it, also when nobody clicked it yet. Only what the window asks
/// before it closes stands over the page.
pub fn presenting(s: &mut App, pressed: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if s.closing.is_some() {
        return false;
    }
    let editors = &mut s.display.editors;
    let Some((file, asked)) = &mut editors.presents else { return false };
    let ends = pressed.key == rune::Key::Escape;
    let address = editors.state.address(&file.0, &file.1).map(str::to_owned);
    // The page ends it itself, and says so. One that doesn't answer is asked only once.
    if !(ends && std::mem::replace(asked, ends))
        && address.is_some_and(|address| display::own_key(s, &address, pressed, tx))
    {
        return true;
    }
    if ends {
        s.display.editors.presents = None;
        tx.set_full_screen(false);
    }
    true
}

pub fn shows_itself(s: &App, update: &Update) -> bool {
    editors::shows_itself(&s.display.editors.state, update) || display::shows_itself(&s.display.state, update)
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

/// Gives the editor of a file that the user opened the keyboard.
pub fn focus(s: &mut App, file: &Id, tx: &mut Tx) -> display::Focus {
    match editors::focus(s, &file.0, &file.1, tx) {
        editors::Focus::Later => display::Focus::Later,
        editors::Focus::Has => display::Focus::Has,
        editors::Focus::None => display::Focus::None,
    }
}

/// A key that they pressed before that.
pub fn pressed(s: &mut App, file: &Id, key: &rune::KeyEvent, tx: &mut Tx) {
    if editors::pressed(s, &file.0, &file.1, key, tx) {
        return;
    }
    if let Some(address) = s.display.editors.state.address(&file.0, &file.1).map(str::to_owned) {
        display::own_key(s, &address, key, tx);
    }
}

/// Whether something of the user's in the file `path`, or in one below it, isn't saved.
pub fn is_unsaved(s: &App, directory: &str, path: &str) -> bool {
    ::editors::is_unsaved(&s.display.editors.state, directory, path)
}

/// The files in `directory` that couldn't be closed and that nobody sees now.
pub fn left(s: &App, directory: &str) -> Vec<String> {
    let Part { state, kept_open, .. } = &s.display.editors;
    let waits = kept_open.iter().filter(|(one, path)| one == directory && state.is_open(one, path));
    let waits = waits.map(|(_, path)| path.clone());
    waits.chain(editors::words::left(state, directory)).collect()
}

pub fn pages(s: &App) -> Vec<OwnPage> {
    let state = &s.display.editors.state;
    let page = |file: Id| Some(OwnPage { address: state.address(&file.0, &file.1)?.to_owned(), file });
    state.open().into_iter().filter_map(page).collect()
}

pub fn more(s: &App, session: &str, roomy: bool) -> display::More {
    let Some(directory) = display::DisplayHost::directory(s, session) else { return display::More::default() };
    let (makes, ends) = (editors::tiles(s, session, &directory, roomy), editors::trash(s, session, &directory));
    display::More { makes, ends, ..Default::default() }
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
    follow(s);
    close(s, tx);
    let offers = display::offers(s);
    if offers != s.display.editors.offers {
        if offers.is_some() {
            editors::look_again(&mut s.display.editors.state);
        }
        s.display.editors.offers = offers;
    }
    let changed = editors::poll(s, tx);
    for file in editors::typed(&mut s.display.editors.state) {
        display::typing(s, &file);
    }
    changed
}

/// A new file was kept, by the user or by an agent: its tab has it under another name. What was left of it goes along, also
/// when no window saw it move.
fn follow(s: &mut App) {
    let before = s.display.editors.new.take().unwrap_or_else(|| {
        let kept = s.kept(NEW).cloned().map(serde_json::from_value::<New>);
        kept.transpose()
            .unwrap_or_else(|problem| {
                s.say(format!(
                    "What an earlier window kept of the new files under \"{NEW}\" can't be read: {problem}."
                ));
                None
            })
            .unwrap_or_default()
    });
    let mut moved = Vec::new();
    // A display that isn't here yet may still have them on it.
    let waits = |session: &String| {
        let ended = s.store.is_gone(session) || s.store.session(session).is_some_and(|one| one.archived.is_some());
        !ended && s.display.state.canvases.get(session).is_none()
    };
    let mut new: New =
        before.iter().filter(|(session, _)| waits(session)).map(|(a, b)| (a.clone(), b.clone())).collect();
    for ((session, tab), file) in display::tabs(s) {
        if editors::is_new(&file.1) {
            new.entry(session.clone()).or_default().insert(tab.clone(), file);
        } else if let Some(old) = before.get(session).and_then(|tabs| tabs.get(tab)).filter(|old| old.0 == file.0) {
            moved.push((old.clone(), file.1));
        }
    }
    if new != before {
        s.keep(NEW, serde_json::to_value(&new).expect("all keys are text"));
    }
    s.display.editors.new = Some(new);
    moved.iter().for_each(|(from, to)| editors::words::moved(&mut s.display.editors.state, from, to));
}

/// Closes the files that are on no display any more. A display that isn't loaded now may still have one, so nothing of its
/// folder is closed.
fn close(s: &mut App, tx: &mut Tx) {
    let open = s.display.editors.state.open();
    // Its file was closed, such as by an agent.
    if s.display.editors.presents.take_if(|(file, _)| !open.contains(file)).is_some() {
        tx.set_full_screen(false);
    }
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
    let Part { state, on, presents, .. } = &mut s.display.editors;
    on.retain(|file, _| state.is_open(&file.0, &file.1));
    // Its tab was closed, and the page may still be finishing.
    if presents.take_if(|(file, _)| !seen.contains(file)).is_some() {
        tx.set_full_screen(false);
    }
}
