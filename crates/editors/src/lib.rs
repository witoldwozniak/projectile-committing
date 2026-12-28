//! The editors on the display: documents, whiteboards, sheets and the like, which the user and the agents change together.
//! This crate belongs to the "Editors" part of docs/plan.md.
//!
//! An editor is an [`Editor`]: what its files are called, what a new one holds, whether it can change a file without
//! losing something, and how two changes at once are brought together. All of that works on the text of the file.
//! [`File`] does the rest for every editor: it reads, saves, notices what others change, and asks when both changed the
//! same. To add one, write its module and name it in [`EDITORS`]. One that is drawn here gets a line in [`view`] too, and
//! one that runs in a browser has [`Editor::page`]: `server.rs` and `web/README.md` say how the two talk.
//!
//! A file that isn't read whole, because it is large or isn't text, has no [`File`]. Its page asks the [`Answers`] of its
//! editor instead. README.md says why.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use host::Host;
use rune::{El, KeyEvent, Tx};
use serde::Deserialize;
use serde_json::Value;
use types::agents::Waker;
use types::{Update, tracker};

#[cfg(not(target_arch = "wasm32"))]
pub mod builds;
#[cfg(not(target_arch = "wasm32"))]
pub mod data;
pub mod design;
pub mod docs;
mod frame;
pub mod merge;
#[cfg(not(target_arch = "wasm32"))]
mod parts;
#[cfg(not(target_arch = "wasm32"))]
mod replace;
mod scenes;
pub mod sheets;
pub mod slides;
pub mod whiteboard;
// Editors stay on the computer: the phone's browser has nothing that could serve a page.
#[cfg(not(target_arch = "wasm32"))]
mod server;

pub use frame::{File, Keep, Stands};
pub use scenes::scenes;

/// Every editor there is.
pub const EDITORS: &[&dyn Editor] = &[
    &docs::Docs,
    &whiteboard::Whiteboard,
    &sheets::Sheets,
    &slides::Slides,
    &design::Design,
    #[cfg(not(target_arch = "wasm32"))]
    &builds::Builds,
    #[cfg(not(target_arch = "wasm32"))]
    &data::Data,
];

/// One kind of file that can be changed on the display.
pub trait Editor: Sync {
    /// What one of its files is called, such as "document".
    fn name(&self) -> &'static str;

    /// How the names of its files end, such as ".md". A new one gets the first.
    fn endings(&self) -> &'static [&'static str];

    /// How the names of files end that it can open too, but doesn't by itself: something else suits most of them better.
    fn also(&self) -> &'static [&'static str] {
        &[]
    }

    /// What is in a new file. An agent can start from the same.
    fn blank(&self) -> String;

    /// How to write one, for an agent that has only its tools for files. It goes into what agents are told about the
    /// display.
    fn about(&self) -> &'static str;

    /// Whether `text` can be changed here without losing anything of it. `Err` says why not, to the user. Then the file
    /// isn't opened, and nothing is ever written to it.
    fn check(&self, text: &str) -> Result<(), String>;

    /// `mine` and `theirs` were both made from `base`. `Ok` has both changes. `Err` says what both changed, to the user,
    /// who then picks one.
    fn merge(&self, base: &str, mine: &str, theirs: &str) -> Result<String, String>;

    /// The page of an editor that runs in a browser. `None` for one that is drawn here.
    fn page(&self) -> Option<&'static [Asset]> {
        None
    }

    /// The file `text` with what the user did on the page: that made `before` out of `text` when it opened it, and has
    /// `after` now. An editor that writes its files in its own way says here what of `text` it doesn't know, and that
    /// stays.
    fn write(&self, text: &str, before: &str, after: &str) -> Result<String, String> {
        let _ = (text, before);
        Ok(after.to_owned())
    }

    /// Who answers the page about the file at `path`, for an editor whose files aren't read whole. Nothing is read yet.
    fn answers(&self, path: &Path) -> Option<Box<dyn Answers>> {
        let _ = path;
        None
    }
}

/// Has a file that isn't read whole, on this computer. It works on a thread of its own, so it may take a while.
pub trait Answers: Send {
    /// Makes the file when there is none. One that is there stays as it is.
    fn create(&mut self) -> Result<(), String>;

    /// Answers the page. What is asked is between the two.
    fn answer(&mut self, ask: Value) -> Result<Value, String>;
}

/// What a page has the window do.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Told {
    /// Goes into the text box. `about` is what it is on, in words, and `lines` are those of the file.
    Comment {
        lines: Option<(u32, u32)>,
        about: String,
        text: String,
    },
    /// Somebody wants to follow a link in the file.
    Link(String),
    Say(String),
    /// Something small that the page gets back the next time that this file is opened.
    Keep(Value),
}

/// A file of a page, compressed with gzip.
pub struct Asset {
    pub path: &'static str,
    pub mime: &'static str,
    pub gzip: &'static [u8],
}

/// The editor for the file at `path`, by its name.
pub fn editor(path: &str) -> Option<&'static dyn Editor> {
    let path = path.to_lowercase();
    let ends = |editor: &&&dyn Editor| editor.endings().iter().any(|ending| path.ends_with(ending));
    EDITORS.iter().find(ends).copied()
}

/// The editor that can be offered for the file at `path`, besides what opens it by itself. [`open`] takes it too.
pub fn also(path: &str) -> Option<&'static dyn Editor> {
    let small = path.to_lowercase();
    let ends = |editor: &&&dyn Editor| editor.also().iter().any(|ending| small.ends_with(ending));
    EDITORS.iter().find(ends).copied().filter(|_| editor(path).is_none())
}

/// What the editors keep: every file that is open in one, by its folder and its path there.
#[derive(Default)]
pub struct State {
    files: BTreeMap<(String, String), File>,
    docs: BTreeMap<(String, String), docs::Doc>,
    #[cfg(not(target_arch = "wasm32"))]
    server: Option<server::Server>,
    #[cfg(not(target_arch = "wasm32"))]
    pages: BTreeMap<(String, String), server::Page>,
    /// The files that aren't read whole.
    #[cfg(not(target_arch = "wasm32"))]
    parts: BTreeMap<(String, String), parts::Part>,
    /// On whose display each file was last drawn. A comment on it goes there, wherever the user is when it comes.
    shown: RefCell<BTreeMap<(String, String), String>>,
}

impl State {
    pub fn file(&self, directory: &str, path: &str) -> Option<&File> {
        self.files.get(&(directory.to_owned(), path.to_owned()))
    }

    /// Where the page of an editor that runs in a browser is, once the file is open.
    pub fn address(&self, directory: &str, path: &str) -> Option<&str> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let place = (directory.to_owned(), path.to_owned());
            let page = self.pages.get(&place).or(self.parts.get(&place).and_then(|part| part.page.as_ref()));
            page.map(|page| &*page.address)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (directory, path);
            None
        }
    }

    pub fn file_mut(&mut self, directory: &str, path: &str) -> Option<&mut File> {
        self.files.get_mut(&(directory.to_owned(), path.to_owned()))
    }
}

/// The window, as this part sees it.
pub trait EditorsHost: Host {
    fn editors(&self) -> &State;
    fn editors_mut(&mut self) -> &mut State;

    /// Wakes the window from another thread, when a page has sent something.
    fn waker(&self) -> Waker;

    /// The page at `address`, which fills its place. It is ours and on this computer, and needs none of the user's
    /// sign-ins. Until the display draws pages, a button opens it in the user's own browser.
    fn page(&self, session: &str, address: &str) -> El {
        let look = self.look();
        let words = "The display can't show this editor yet.";
        let words = rune::text(words).font(look::text::BODY).color(look.muted);
        let (session, link) = (session.to_owned(), address.to_owned());
        let opens = move |s: &mut Self, tx: &mut Tx| s.follow(&session, &link, None, true, tx);
        let button = look::button(look, &format!("open-{address}"), "Open it in the browser").on_press(opens);
        rune::col().w_full().h_full().center().gap(look::space::M).child(words).child(button)
    }
}

/// Opens a file for [`view`]. Does nothing when it is open.
pub fn open<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) {
    let Some(editor) = editor(path).or(also(path)) else { panic!("no editor for {path}: ask editor() first") };
    let place = (directory.to_owned(), path.to_owned());
    #[cfg(not(target_arch = "wasm32"))]
    if parts::open(s, editor, &place, false) {
        poll(s, tx);
        return;
    }
    s.editors_mut().files.entry(place).or_insert_with(|| File::open(editor, directory, path)).keep_open();
    stay(s, directory, path);
    poll(s, tx);
}

/// Makes a new file at `path` and opens it. If there is one already, that one is opened and stays as it is.
pub fn create<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) {
    let Some(editor) = editor(path).or(also(path)) else { panic!("no editor for {path}: ask editor() first") };
    let place = (directory.to_owned(), path.to_owned());
    #[cfg(not(target_arch = "wasm32"))]
    if parts::open(s, editor, &place, true) {
        poll(s, tx);
        return;
    }
    s.editors_mut().files.entry(place).or_insert_with(|| File::create(editor, directory, path)).keep_open();
    stay(s, directory, path);
    poll(s, tx);
}

/// A page that was asked to finish may go on.
fn stay<H: EditorsHost>(s: &mut H, directory: &str, path: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(page) = s.editors_mut().pages.get(&(directory.to_owned(), path.to_owned())) {
        page.ask_to_finish(false);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (s, directory, path);
}

/// The file isn't on the display any more. What wasn't saved is saved, and then it is forgotten. A page is first asked
/// to finish and send what the user is in the middle of, such as an open cell. So the page has to live on, out of sight,
/// until [`State::address`] is `None`: that takes seconds at most. `Err` says why the file has to stay on the display:
/// something would be lost.
pub fn close<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    parts::close(s, &(directory.to_owned(), path.to_owned()));
    let now = s.clock();
    let state = s.editors_mut();
    let place = (directory.to_owned(), path.to_owned());
    let Some(file) = state.files.get_mut(&place) else { return Ok(()) };
    #[cfg(not(target_arch = "wasm32"))]
    let page = state.pages.get(&place).filter(|page| page.is_seen());
    #[cfg(target_arch = "wasm32")]
    let page = None::<()>;
    file.close(page.is_some(), now)?;
    #[cfg(not(target_arch = "wasm32"))]
    page.into_iter().for_each(|page| page.ask_to_finish(true));
    poll(s, tx);
    Ok(())
}

/// The editor with the file, which [`open`] was called for. `session` is whose display it is on.
pub fn view<H: EditorsHost>(s: &H, session: &str, directory: &str, path: &str) -> El {
    s.editors().shown.borrow_mut().insert((directory.to_owned(), path.to_owned()), session.to_owned());
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(part) = s.editors().parts.get(&(directory.to_owned(), path.to_owned())) {
        return parts::view(s, session, part);
    }
    let Some(file) = s.editors().file(directory, path) else { panic!("{path} isn't open") };
    frame::view(s, file, |_| match (file.editor().name(), s.editors().address(directory, path)) {
        ("document", _) => docs::view(s, session, file),
        (_, Some(address)) => s.page(session, address),
        // Only in a browser, which has no server for it.
        (other, None) => {
            let words = format!("A {other} can only be opened in the window on the computer.");
            let words = rune::text(words).font(look::text::BODY).color(s.look().muted);
            rune::col().w_full().h_full().center().child(words)
        }
    })
}

/// Takes in answers about files, and that one changed.
pub fn hear<H: EditorsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    s.editors_mut().files.values_mut().for_each(|file| file.hear(update));
    #[cfg(not(target_arch = "wasm32"))]
    s.editors_mut().parts.iter_mut().for_each(|(place, part)| part.hear(place, update));
    poll(s, tx);
}

pub fn hear_tracker<H: EditorsHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame: takes in what pages sent, and reads and saves what is due. Returns whether something changed
/// that is drawn.
pub fn poll<H: EditorsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.clock();
    let mut changed = follow(s);
    #[cfg(not(target_arch = "wasm32"))]
    {
        changed |= parts::poll(s, tx);
    }
    let (mut commands, mut back) = (Vec::new(), Vec::new());
    for (place, file) in &mut s.editors_mut().files {
        while let Some(command) = file.next(now) {
            commands.push((place.clone(), command));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let due = file.last_words().or(file.due());
        #[cfg(target_arch = "wasm32")]
        let due = file.due();
        if let Some(at) = due {
            tx.wake_after(std::time::Duration::from_secs_f64((at - now).max(0.0)));
        }
        back.extend(file.comes_back().map(|why| (place.1.clone(), why)));
    }
    changed |= !commands.is_empty();
    for ((directory, path), command) in commands {
        let ticket = s.send(command.clone());
        s.editors_mut().file_mut(&directory, &path).expect("it was there a moment ago").sent(&command, ticket);
    }
    for (path, why) in back {
        s.say(format!("{path} was closed and couldn't be saved: {why}"));
        s.show(types::Item::File { path, lines: None }, host::Beside::Tab, tx);
    }
    s.editors_mut().files.retain(|_, file| !file.is_closed());
    follow(s) || changed
}

/// Brings the files and what shows them together. Returns whether a page changed something.
fn follow<H: EditorsHost>(s: &mut H) -> bool {
    let State { files, docs, .. } = s.editors_mut();
    docs.retain(|place, _| files.contains_key(place));
    for (place, file) in files.iter().filter(|(_, file)| file.editor().name() == docs::Docs.name()) {
        docs.entry(place.clone()).or_default().follow(file);
    }
    #[cfg(not(target_arch = "wasm32"))]
    return follow_pages(s);
    #[cfg(target_arch = "wasm32")]
    false
}

#[cfg(not(target_arch = "wasm32"))]
fn follow_pages<H: EditorsHost>(s: &mut H) -> bool {
    let (now, waker) = (s.clock(), s.waker());
    let fresh = |place: &&(String, String)| !s.editors().pages.contains_key(*place);
    let kept: BTreeMap<_, _> =
        s.editors().files.keys().filter(fresh).map(|place| (place.clone(), parts::kept(s, place))).collect();
    let State { files, server, pages, .. } = s.editors_mut();
    pages.retain(|place, _| files.contains_key(place));
    let (mut changed, mut problems) = (false, Vec::new());
    for (place, file) in files {
        let Some(assets) = file.editor().page() else { continue };
        // Asked first: what a page sends comes before its word that this was all.
        let (busy, finished) = pages.get(place).map(server::Page::is_busy).unwrap_or_default();
        file.set_busy(busy);
        for (sent, text) in pages.get(place).map(server::Page::sent).unwrap_or_default() {
            match file.editor().write(&text, &sent.before, &sent.after) {
                Ok(text) => file.change(text, sent.turn, now),
                Err(why) => problems.push(format!("{} didn't take a change in: {why}", file.path)),
            }
            changed = true;
        }
        if finished && file.last_words().is_some()
            || file.last_words().is_some_and(|until| now >= until && !file.is_busy())
        {
            file.heard_out();
        } else if file.last_words().is_some_and(|until| now >= until) {
            let page = pages.get(place).expect("only a page is busy");
            page.ask_to_finish(false);
            if page.is_gone() {
                problems.push(format!("What was still open in {} is lost: its page is gone.", file.path));
                file.heard_out();
            } else {
                file.unheard();
            }
        }
        if !file.is_open() {
            continue;
        }
        if server.is_none() {
            match server::Server::start() {
                Ok(started) => *server = Some(started),
                Err(why) => {
                    file.shut(format!("its editor couldn't start: {why}"));
                    continue;
                }
            }
        }
        let server = server.as_ref().expect("started above");
        let page = pages.entry(place.clone());
        page.or_insert_with(|| {
            let page = server.page(assets, file.turn(), file.text(), waker.clone());
            kept.get(place).cloned().into_iter().for_each(|kept| page.keep(kept));
            page
        })
        .show(file.turn(), file.text(), !file.is_on_disk());
    }
    problems.into_iter().for_each(|problem| s.say(problem));
    changed
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: EditorsHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
