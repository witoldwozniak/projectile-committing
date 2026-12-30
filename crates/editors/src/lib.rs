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
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use host::Host;
use rune::{El, KeyEvent, Tx};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use types::agents::Waker;
use types::{Ticket, Update, tracker};

#[cfg(not(target_arch = "wasm32"))]
pub mod builds;
#[cfg(not(target_arch = "wasm32"))]
pub mod data;
pub mod design;
pub mod docs;
mod frame;
pub mod merge;
mod new;
#[cfg(not(target_arch = "wasm32"))]
mod parts;
#[cfg(not(target_arch = "wasm32"))]
mod replace;
mod scenes;
pub mod sheets;
pub mod slides;
mod temporary;
pub mod whiteboard;
pub mod words;
// Editors stay on the computer: the phone's browser has nothing that could serve a page.
#[cfg(not(target_arch = "wasm32"))]
mod server;

pub use frame::{File, Keep, Stands};
pub use new::{FOLDER, make, tiles};
pub use scenes::scenes;
#[cfg(not(target_arch = "wasm32"))]
pub use server::Clip;
pub use temporary::{is_new, is_unsaved, look_again, notice, trash};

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

    /// Its icon and its color.
    fn kind(&self) -> look::Kind;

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

    /// Whether a new file isn't text, so that [`Answers::create`] makes it and not [`Self::blank`].
    fn is_made_by_a_program(&self) -> bool {
        false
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
    /// The page wants the whole screen for itself, or no more.
    Present(bool),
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
    servers: server::Servers,
    #[cfg(not(target_arch = "wasm32"))]
    pages: BTreeMap<(String, String), server::Page>,
    /// The files that aren't read whole.
    #[cfg(not(target_arch = "wasm32"))]
    parts: BTreeMap<(String, String), parts::Part>,
    /// The new files that are being made.
    new: Vec<new::New>,
    temporary: temporary::Temporary,
    /// The window is about to close, so the pages were asked to finish.
    quits: bool,
    /// Whether what an earlier window left was taken in. `None`: nobody tried yet.
    restored: Option<bool>,
    /// The same, of files that no editor here opens. The next window gets it again.
    strange: Vec<Unsaved>,
    copies: copies::Copies,
    /// What was open in pages that are gone, until the user lets go of it.
    found: Vec<words::Found>,
    /// Where new files are that were kept, until another one is opened under the old name.
    moved: BTreeMap<(String, String), String>,
    /// What files were still asked for when they were closed. Nobody needs to hear that it failed: when a new file is kept, the
    /// old one is often still being read again after the last save.
    let_go: BTreeSet<Ticket>,
    /// Some of it wasn't compared with the files yet.
    unsettled: bool,
    /// Some of it may still stand in what the window keeps, though it is saved.
    left: bool,
    /// Something changed that wasn't drawn yet.
    drawn_late: bool,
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
            self.page(&place).map(|page| &*page.address)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (directory, path);
            None
        }
    }

    /// The page of the file at `place`.
    #[cfg(not(target_arch = "wasm32"))]
    fn page(&self, place: &(String, String)) -> Option<&server::Page> {
        self.pages.get(place).or(self.parts.get(place).and_then(|part| part.page.as_ref()))
    }

    /// Whether [`view`] can draw the file.
    pub fn is_open(&self, directory: &str, path: &str) -> bool {
        let place = (directory.to_owned(), path.to_owned());
        #[cfg(not(target_arch = "wasm32"))]
        if self.parts.contains_key(&place) {
            return true;
        }
        self.files.contains_key(&place)
    }

    /// Every file that is open in an editor.
    pub fn open(&self) -> Vec<(String, String)> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.files.keys().chain(self.parts.keys()).cloned().collect();
        #[cfg(target_arch = "wasm32")]
        self.files.keys().cloned().collect()
    }

    pub fn file_mut(&mut self, directory: &str, path: &str) -> Option<&mut File> {
        self.files.get_mut(&(directory.to_owned(), path.to_owned()))
    }
}

/// How the kind of clipboard content begins that names a copy of ours ([`Clip::mark`]).
#[cfg(not(target_arch = "wasm32"))]
const MARK: &str = "application/x-projectile-committing-";

/// The window, as this part sees it.
pub trait EditorsHost: Host {
    fn editors(&self) -> &State;
    fn editors_mut(&mut self) -> &mut State;

    /// Wakes the window from another thread, when a page has sent something.
    fn waker(&self) -> Waker;

    /// Whether the window has the clipboard for pages, with [`Self::copy`] and [`Self::paste`]. A browser of the user's own
    /// needs nobody for that.
    fn has_clipboard(&self) -> bool {
        false
    }

    /// Gives the page of the file at `place` the whole screen, or takes it back. Returns whether it can. A browser of the
    /// user's own does this without anybody.
    fn present(&mut self, place: &(String, String), on: bool, tx: &mut Tx) -> bool {
        let _ = (place, on, tx);
        false
    }

    /// Puts what a page copied on the clipboard.
    #[cfg(not(target_arch = "wasm32"))]
    fn copy(&mut self, clip: Clip, tx: &mut Tx) {
        use base64::Engine;
        let png = clip.image.and_then(|png| base64::engine::general_purpose::STANDARD.decode(png).ok());
        let mut content = rune::ClipboardContent::new(clip.text);
        if let Some(html) = clip.html {
            content = content.with_html(html);
        }
        if let Some(image) = png.and_then(rune::ClipboardImage::from_png) {
            content = content.with_image(image);
        }
        tx.copy_rich(content.with_type(format!("{MARK}{}", clip.mark), b"copied".as_slice()));
    }

    /// Reads the clipboard for the page of the file at `place`, and hands it to [`pasted`].
    #[cfg(not(target_arch = "wasm32"))]
    fn paste(&mut self, place: (String, String), tx: &mut Tx) {
        tx.read_clipboard(move |s: &mut Self, content, _| {
            use base64::Engine;
            let image = content.image().map(|image| base64::engine::general_purpose::STANDARD.encode(image.png()));
            let mark = content.offered_types().iter().find_map(|kind| kind.strip_prefix(MARK)).unwrap_or_default();
            let (text, html) = (content.text().to_owned(), content.html().map(str::to_owned));
            let clip = Clip { text, html, mark: mark.to_owned(), image };
            pasted(s.editors(), &place, clip);
        });
    }

    /// The user makes a new file on the display of `session`, and what they type meanwhile is for it. Returns the number by which
    /// the window knows it until [`Self::made`] or [`Self::not_made`].
    fn makes(&mut self, _session: &str) -> u64 {
        0
    }

    /// The new file number `made` is at `path`. [`Self::show_file`] comes next.
    fn made(&mut self, _made: u64, _path: &str) {}

    /// It couldn't be made.
    fn not_made(&mut self, _made: u64) {}

    /// Shows the file on the display: of `session` if there is one, otherwise wherever the user sees it best. Its folder is
    /// `directory`, which needn't be that of the open session.
    fn show_file(&mut self, session: Option<&str>, directory: &str, path: &str, tx: &mut Tx) {
        let _ = (session, directory);
        self.show(types::Item::File { path: path.to_owned(), lines: None }, host::Beside::Tab, tx);
    }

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

/// What is on the clipboard goes to the page that asked for it with [`EditorsHost::paste`].
#[cfg(not(target_arch = "wasm32"))]
pub fn pasted(state: &State, place: &(String, String), clip: Clip) {
    state.page(place).into_iter().for_each(|page| page.pasted(clip.clone()));
}

/// Carries out what pages want of the clipboard.
#[cfg(not(target_arch = "wasm32"))]
fn clipboard<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    let state = s.editors();
    let parts = state.parts.iter().filter_map(|(place, part)| Some((place, part.page.as_ref()?)));
    let (mut copied, mut pastes) = (Vec::new(), Vec::new());
    for (place, page) in state.pages.iter().chain(parts) {
        copied.extend(page.copied());
        pastes.extend(page.pastes().then(|| place.clone()));
    }
    copied.into_iter().for_each(|clip| s.copy(clip, tx));
    pastes.into_iter().for_each(|place| s.paste(place, tx));
}

/// Opens a file for [`view`]. Does nothing when it is open.
pub fn open<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) {
    let Some(editor) = editor(path).or(also(path)) else { panic!("no editor for {path}: ask editor() first") };
    let place = (directory.to_owned(), path.to_owned());
    // Another file has the name of one that was moved.
    s.editors_mut().moved.remove(&place);
    if s.editors().files.get(&place).is_some_and(|file| !file.is_closing()) {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if leads_out(directory, path) {
        s.editors_mut().files.insert(place, File::outside(editor, directory, path));
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if parts::open(s, editor, &place, false) {
        go(s, tx);
        return;
    }
    s.editors_mut().files.entry(place).or_insert_with(|| File::open(editor, directory, path)).keep_open();
    stay(s, directory, path);
    go(s, tx);
}

/// Goes to the lines that somebody named, counted from 1. Only a document has lines that mean something to the user.
pub fn go_to(state: &mut State, directory: &str, path: &str, lines: (u32, u32)) -> bool {
    let place = (directory.to_owned(), path.to_owned());
    // Its text isn't there before the file was read.
    let is_open = state.files.get(&place).is_some_and(|file| file.is_open());
    if editor(path).is_none_or(|editor| editor.name() != docs::Docs.name()) {
        return true;
    }
    state.docs.get_mut(&place).filter(|_| is_open).map(|doc| doc.go_to(lines)).is_some()
}

/// Whether an editor has the keyboard for its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// Not yet. Ask again before the next frame.
    Later,
    Has,
    /// There is nothing to write in.
    None,
}

/// Gives the editor of a file that the user opened the keyboard, where they would write first: a new document has its title
/// selected. Call it before each frame until it isn't [`Focus::Later`] any more, and never for what an agent opens. The page
/// of an editor in a browser is ready for the keyboard then, and whoever shows it gives it that.
pub fn focus<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) -> Focus {
    let place = (directory.to_owned(), path.to_owned());
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(part) = s.editors().parts.get(&place) {
        return part.focus();
    }
    let State { files, docs, .. } = s.editors_mut();
    let Some(file) = files.get(&place) else { return Focus::Later };
    match file.stands() {
        Stands::Reads => return Focus::Later,
        Stands::Shut(_) => return Focus::None,
        Stands::Open | Stands::Unsaved(_) | Stands::Torn { .. } => {}
    }
    let fresh = file.text() == file.editor().blank();
    if let Some(doc) = docs.get_mut(&place) {
        return doc.focus(fresh, &place, tx);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let ready = s.editors().pages.get(&place).is_some_and(|page| page.begin(fresh));
        if ready { Focus::Has } else { Focus::Later }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = fresh;
        Focus::None
    }
}

/// A key that the user pressed before the editor of the file had the keyboard. Those for a page go there by themselves
/// ([`State::address`]). Returns whether it was for a file that is drawn here.
pub fn pressed<H: EditorsHost>(s: &mut H, directory: &str, path: &str, key: &KeyEvent, tx: &mut Tx) -> bool {
    docs::pressed(s, &(directory.to_owned(), path.to_owned()), key, tx)
}

/// Whether the file is a link to one outside of its folder, or is behind such a link. An agent can make one, and what the
/// user types would end up there. `false` when it isn't on this computer: then the server has to look.
#[cfg(not(target_arch = "wasm32"))]
fn leads_out(directory: &str, path: &str) -> bool {
    let Ok(folder) = Path::new(directory).canonicalize() else { return false };
    folder.join(path).canonicalize().is_ok_and(|file| !file.starts_with(&folder))
}

/// Makes a new file at `path` and opens it. If there is one already, that one is opened and stays as it is.
pub fn create<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) {
    let Some(editor) = editor(path).or(also(path)) else { panic!("no editor for {path}: ask editor() first") };
    let place = (directory.to_owned(), path.to_owned());
    #[cfg(not(target_arch = "wasm32"))]
    if parts::open(s, editor, &place, true) {
        go(s, tx);
        return;
    }
    s.editors_mut().files.entry(place).or_insert_with(|| File::create(editor, directory, path)).keep_open();
    stay(s, directory, path);
    go(s, tx);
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
/// something would be lost. Does nothing when it is closing already.
pub fn close<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    parts::close(s, &(directory.to_owned(), path.to_owned()));
    let now = s.clock();
    let state = s.editors_mut();
    let place = (directory.to_owned(), path.to_owned());
    let Some(file) = state.files.get_mut(&place).filter(|file| !file.is_closing()) else { return Ok(()) };
    #[cfg(not(target_arch = "wasm32"))]
    let page = state.pages.get(&place).filter(|page| page.is_seen());
    #[cfg(target_arch = "wasm32")]
    let page = None::<()>;
    file.close(page.is_some(), now)?;
    #[cfg(not(target_arch = "wasm32"))]
    page.into_iter().for_each(|page| page.ask_to_finish(true));
    go(s, tx);
    Ok(())
}

/// The editor with the file, which [`open`] was called for. `session` is whose display it is on.
pub fn view<H: EditorsHost>(s: &H, session: &str, directory: &str, path: &str) -> El {
    s.editors().shown.borrow_mut().insert((directory.to_owned(), path.to_owned()), session.to_owned());
    let editor = if temporary::is_moving(s.editors(), &(directory.to_owned(), path.to_owned())) {
        let words = rune::text("Moving the file into the project…").font(look::text::BODY).color(s.look().muted);
        rune::col().w_full().h_full().center().child(words)
    } else {
        editor_of(s, session, directory, path)
    };
    // One that was deleted has nothing to keep, and says so itself.
    let is_kept = !temporary::is_new(path) || s.editors().file(directory, path).is_some_and(|file| file.is_gone());
    let keeps = (!is_kept).then(|| temporary::bar(s, session, directory, path));
    let above: Vec<El> = keeps.into_iter().chain(words::bar(s, directory, path)).collect();
    if above.is_empty() {
        return editor;
    }
    let editor = rune::col().w_full().h(0.0).grow(1.0).min_h(0.0).child(editor);
    rune::col().w_full().h_full().children(above).child(editor)
}

fn editor_of<H: EditorsHost>(s: &H, session: &str, directory: &str, path: &str) -> El {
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

/// Whether `update` says that something didn't work which is said here, so that the window needn't.
pub fn shows_itself(state: &State, update: &Update) -> bool {
    let Update::Refused { ticket, .. } = update else { return false };
    #[cfg(not(target_arch = "wasm32"))]
    if state.parts.values().any(|part| part.asked_for(*ticket)) {
        return true;
    }
    state.let_go.contains(ticket)
        || state.files.values().any(|file| file.asked_for(*ticket))
        || state.new.iter().any(|new| new.asked_for(*ticket))
}

/// The files that the user changed since this was last asked. Agents leave them alone for a while.
pub fn typed(state: &mut State) -> Vec<(String, String)> {
    let files = state.files.iter_mut().filter_map(|(place, file)| file.typed().then(|| place.clone()));
    #[cfg(not(target_arch = "wasm32"))]
    let files = files.chain(state.parts.iter_mut().filter_map(|(place, part)| part.typed().then(|| place.clone())));
    files.collect()
}

/// The window closes: saves at once what rests, and has the pages finish what the user is in the middle of. Go on calling
/// [`hear`] and this while [`saving`], but not for long. [`go_on`] takes it back.
pub fn quit<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    if !std::mem::replace(&mut s.editors_mut().quits, true) {
        finish(s.editors(), true);
    }
    s.editors_mut().files.values_mut().for_each(File::hurry);
    go(s, tx);
    // Pages may have sent something just now.
    s.editors_mut().files.values_mut().for_each(File::hurry);
    go(s, tx);
}

/// The window stays open after all.
pub fn go_on(state: &mut State) {
    if std::mem::take(&mut state.quits) {
        finish(state, false);
    }
}

#[cfg_attr(target_arch = "wasm32", expect(unused_variables))]
fn finish(state: &State, finish: bool) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let parts = state.parts.values().filter_map(|part| part.page.as_ref());
        // One that nobody opened has nothing, and would only finish once it is.
        let pages = state.pages.values().chain(parts).filter(|page| page.is_seen());
        pages.for_each(|page| page.ask_to_finish(finish));
    }
}

/// The files that something of the user's is on its way to.
pub fn saving(state: &State) -> Vec<String> {
    let files = state.files.values().filter(|file| file.is_saving()).map(|file| file.path.clone());
    #[cfg(not(target_arch = "wasm32"))]
    let files = files.chain(state.parts.iter().filter(|(_, part)| part.is_saving()).map(|((_, path), _)| path.clone()));
    files.collect()
}

/// The name under which the window keeps what [`to_keep`] gives.
pub const UNSAVED: &str = "editors-unsaved";

/// What the user did and no file has.
#[derive(Clone, Serialize, Deserialize)]
struct Unsaved {
    directory: String,
    path: String,
    /// A text of its own, so that two windows never mix two of them (`Host::keep`).
    left: String,
}

/// What the user did and no file has, for the next window. `None` before what an earlier one left was taken in: that has to
/// stay as it is.
pub fn to_keep(state: &State) -> Option<Value> {
    let left = state.files.iter().filter_map(|((directory, path), file)| {
        let left = serde_json::to_string(&file.to_keep()?).expect("it has only text in it");
        Some(Unsaved { directory: directory.clone(), path: path.clone(), left })
    });
    (state.restored == Some(true)).then(|| json!(left.chain(state.strange.iter().cloned()).collect::<Vec<_>>()))
}

/// Takes in what an earlier window left, and saves it. Does that once, so call it as soon as there is a connection.
pub fn restore<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    restore_kept(s, tx);
    words::settle(s);
}

fn restore_kept<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    if s.editors().restored.is_some() {
        return;
    }
    s.editors_mut().restored = Some(false);
    let open = s.kept(words::OPEN).filter(|kept| !kept.is_null()).cloned();
    match open.map_or(Ok(Vec::new()), serde_json::from_value) {
        Ok(all) => words::take_in(s.editors_mut(), all),
        Err(odd) => {
            return s.say(format!(
                "What you were in the middle of writing can't be read, so it stays in window.json under \"{}\", and this \
                 window keeps nothing: {odd}",
                words::OPEN
            ));
        }
    }
    let kept = s.kept(UNSAVED).filter(|kept| !kept.is_null()).cloned();
    let read = |kept| -> Result<Vec<_>, serde_json::Error> {
        let kept: Vec<Unsaved> = serde_json::from_value(kept)?;
        kept.into_iter().map(|one| Ok((serde_json::from_str::<frame::Left>(&one.left)?, one))).collect()
    };
    let left = match kept.map_or(Ok(Vec::new()), read) {
        Ok(left) => left,
        Err(odd) => {
            return s.say(format!(
                "What an earlier window kept of your files can't be read, so it stays in window.json under \"{UNSAVED}\", and \
                 this window keeps nothing: {odd}"
            ));
        }
    };
    s.editors_mut().restored = Some(true);
    for (left, one) in left {
        take_in(s, left, one);
    }
    go(s, tx);
}

fn take_in<H: EditorsHost>(s: &mut H, left: frame::Left, one: Unsaved) {
    let place = (one.directory.clone(), one.path.clone());
    let Some(editor) = editor(&one.path).or(also(&one.path)) else {
        s.say(format!("What you did in {} last time isn't saved, and no editor here opens it any more.", one.path));
        s.editors_mut().strange.push(one);
        return;
    };
    // One that is open already without anything in it wasn't read yet: this is the first connection.
    let known = s.editors().files.get(&place).filter(|file| file.unsaved().is_some());
    match known.map(|file| file.is_kept(&left)) {
        None => {
            let file = File::left(editor, &one.directory, &one.path, left);
            let state = s.editors_mut();
            state.files.insert(place, file);
            state.left = true;
        }
        // A crash can leave the same twice: before the window lets go of what it took over.
        Some(true) => {}
        Some(false) => {
            s.say(format!(
                "Two windows left something in {} that isn't saved. This is one of them, and the other one comes when you \
                 open the app the next time.",
                one.path
            ));
            s.editors_mut().strange.push(one);
        }
    }
}

/// Copies of what [`to_keep`] gives, for the next window when this one crashes. The window writes them
/// (`crates/app/src/crash.rs`), and this says what changed.
pub mod copies {
    use std::sync::Arc;

    use super::*;

    /// Makes the copy. It can be large, so whoever writes it calls this away from drawing.
    pub type Make = Box<dyn FnOnce() -> Value + Send>;

    /// Under which name a copy has words that were open in a page.
    const WORDS: &str = "words";

    /// What the window has a copy of.
    #[derive(Default)]
    pub struct Copies {
        files: BTreeMap<(String, String), Arc<frame::Left>>,
        strange: usize,
        words: BTreeMap<(String, String), Vec<words::Words>>,
        found: Vec<words::Found>,
    }

    /// How it stands in the copy. [`Unsaved`] has the text in a text, where the window can't put a long one aside.
    #[derive(Serialize, Deserialize)]
    struct Copy {
        directory: String,
        path: String,
        left: frame::Left,
    }

    /// Whether [`changed`] may have something: something isn't saved, or a copy is there.
    pub fn waits(state: &State) -> bool {
        !state.copies.files.is_empty()
            || state.strange.len() != state.copies.strange
            || state.files.values().any(|file| file.unsaved().is_some())
            || state.found != state.copies.found
            || words::typed(state) != state.copies.words
    }

    /// What changed since this was last asked, by names that stay the same. `None`: it is saved, so the copy can go.
    pub fn changed(state: &mut State) -> Vec<(String, Option<Make>)> {
        let typed = words::typed(state);
        let State { files, strange, copies, found, .. } = state;
        let mut changed: Vec<(String, Option<Make>)> = Vec::new();
        for place in copies.words.keys().filter(|place| !typed.contains_key(*place)) {
            changed.push((format!("words {}\0{}", place.0, place.1), None));
        }
        for (place, all) in typed.iter().filter(|(place, all)| copies.words.get(*place) != Some(all)) {
            let text = files.get(place).map(|file| file.text());
            let all: Vec<_> = all.iter().map(|words| words::Found::new(place, words.clone(), text)).collect();
            let (directory, path) = place;
            // Whoever writes the copy reads the file for it, too.
            let make = move || json!({ WORDS: all.into_iter().map(words::Found::with_disk).collect::<Vec<_>>() });
            changed.push((format!("words {directory}\0{path}"), Some(Box::new(make))));
        }
        copies.words = typed;
        if *found != copies.found {
            copies.found.clone_from(found);
            let found = found.clone();
            let make = (!found.is_empty()).then(|| Box::new(move || json!({ WORDS: found })) as Make);
            changed.push(("found".to_owned(), make));
        }
        let name = |(directory, path): &(String, String)| format!("file {directory}\0{path}");
        copies.files.retain(|place, _| {
            let stays = files.get(place).is_some_and(|file| file.unsaved().is_some());
            changed.extend((!stays).then(|| (name(place), None)));
            stays
        });
        for (place, file) in files {
            // Only looks, so that a large text is copied only when it changed.
            if copies.files.get(place).is_some_and(|known| file.is_kept(known)) {
                continue;
            }
            let Some(left) = file.to_keep().map(Arc::new) else { continue };
            copies.files.insert(place.clone(), left.clone());
            let (directory, path) = place.clone();
            let make = move || json!(Copy { directory, path, left: (*left).clone() });
            changed.push((name(place), Some(Box::new(make))));
        }
        // It only ever grows.
        for (at, one) in strange.iter().enumerate().skip(copies.strange) {
            let one = one.clone();
            changed.push((format!("strange {at}"), Some(Box::new(move || json!(one)))));
        }
        copies.strange = strange.len();
        changed
    }

    /// Takes in the copy of a window that crashed. `Err`: it can't be read.
    pub fn take_over<H: EditorsHost>(s: &mut H, mut copy: Value) -> Result<(), String> {
        if copy.get(WORDS).is_some() {
            let all = serde_json::from_value(copy[WORDS].take()).map_err(|why| why.to_string())?;
            words::take_in(s.editors_mut(), all);
            return Ok(());
        }
        let read = if copy["left"].is_string() {
            serde_json::from_value::<Unsaved>(copy).and_then(|one| Ok((serde_json::from_str(&one.left)?, one)))
        } else {
            serde_json::from_value::<Copy>(copy).and_then(|Copy { directory, path, left }| {
                let one = Unsaved { directory, path, left: serde_json::to_string(&left)? };
                Ok((left, one))
            })
        };
        let (left, one) = read.map_err(|why| why.to_string())?;
        take_in(s, left, one);
        Ok(())
    }

    /// The window has copies of all that isn't saved, so what an earlier one kept of it goes. Otherwise it would come back
    /// beside a later copy.
    pub fn written<H: EditorsHost>(s: &mut H) {
        if s.kept(words::OPEN).and_then(Value::as_array).is_some_and(|kept| !kept.is_empty()) {
            s.keep(words::OPEN, json!([]));
        }
        let kept = s.kept(UNSAVED).and_then(Value::as_array).is_some_and(|kept| !kept.is_empty());
        if kept && s.editors().restored == Some(true) {
            s.keep(UNSAVED, json!([]));
        }
    }
}

/// Takes in answers about files, and that one changed.
pub fn hear<H: EditorsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    new::hear(s, update, tx);
    temporary::hear(s, update, tx);
    match update {
        // Then no answer comes any more.
        Update::Connected => s.editors_mut().let_go.clear(),
        Update::File { ticket, .. } | Update::Done(ticket) | Update::Refused { ticket, .. } => {
            s.editors_mut().let_go.remove(ticket);
        }
        _ => {}
    }
    s.editors_mut().files.values_mut().for_each(|file| file.hear(update));
    #[cfg(not(target_arch = "wasm32"))]
    s.editors_mut().parts.iter_mut().for_each(|(place, part)| part.hear(place, update));
    go(s, tx);
}

pub fn hear_tracker<H: EditorsHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame: takes in what pages sent, and reads and saves what is due. Returns whether something changed
/// that is drawn.
pub fn poll<H: EditorsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.clock();
    let mut changed = follow(s) | new::poll(s, tx);
    #[cfg(not(target_arch = "wasm32"))]
    {
        changed |= parts::poll(s, tx);
        clipboard(s, tx);
    }
    changed |= temporary::poll(s, tx);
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
        back.extend(file.comes_back().map(|why| (place.clone(), why)));
    }
    changed |= !commands.is_empty();
    for ((directory, path), command) in commands {
        let ticket = s.send(command.clone());
        s.editors_mut().file_mut(&directory, &path).expect("it was there a moment ago").sent(&command, ticket);
    }
    for ((directory, path), why) in back {
        s.say(format!("{path} was closed and couldn't be saved: {why}"));
        s.show_file(None, &directory, &path, tx);
    }
    let State { files, let_go, .. } = s.editors_mut();
    files.extract_if(.., |_, file| file.is_closed()).for_each(|(_, file)| let_go.extend(file.waits()));
    if s.editors().left && !s.editors().files.values().any(File::is_saving) {
        s.editors_mut().left = false;
        to_keep(s.editors()).into_iter().for_each(|kept| s.keep(UNSAVED, kept));
    }
    changed |= follow(s);
    std::mem::take(&mut s.editors_mut().drawn_late) || changed
}

/// Polls between two frames. Whoever calls this can't draw, so the next [`poll`] says that something changed.
fn go<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    let changed = poll(s, tx);
    s.editors_mut().drawn_late |= changed;
}

/// Brings the files and what shows them together. Returns whether a page changed something.
fn follow<H: EditorsHost>(s: &mut H) -> bool {
    let State { files, docs, .. } = s.editors_mut();
    docs.retain(|place, _| files.contains_key(place));
    for (place, file) in files.iter_mut().filter(|(_, file)| file.editor().name() == docs::Docs.name()) {
        docs.entry(place.clone()).or_default().follow(file);
        // It shows this turn now.
        file.seen(file.turn());
    }
    #[cfg(not(target_arch = "wasm32"))]
    return follow_pages(s);
    #[cfg(target_arch = "wasm32")]
    false
}

#[cfg(not(target_arch = "wasm32"))]
fn follow_pages<H: EditorsHost>(s: &mut H) -> bool {
    let (now, waker, clipboard) = (s.clock(), s.waker(), s.has_clipboard());
    let fresh = |place: &&(String, String)| !s.editors().pages.contains_key(*place);
    let kept: BTreeMap<_, _> =
        s.editors().files.keys().filter(fresh).map(|place| (place.clone(), parts::kept(s, place))).collect();
    let State { files, servers, pages, .. } = s.editors_mut();
    pages.retain(|place, _| files.contains_key(place));
    let (mut changed, mut problems) = (false, Vec::new());
    // What was open in a page that was lost, and is in its place again.
    let mut left: Vec<_> = pages.iter().map(|(place, page)| (place.clone(), page.left(false))).collect();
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
        problems.extend(file.grows());
        pages.get(place).into_iter().for_each(|page| file.seen(page.oldest()));
        if finished && file.last_words().is_some()
            || file.last_words().is_some_and(|until| now >= until && !file.is_busy())
        {
            file.heard_out();
        } else if file.last_words().is_some_and(|until| now >= until) {
            let page = pages.get(place).expect("only a page is busy");
            page.ask_to_finish(false);
            if page.is_gone() {
                let words = page.left(true);
                problems.push(gone(&file.path, !words.is_empty()));
                left.push((place.clone(), words));
                file.heard_out();
            } else {
                file.unheard();
            }
        }
        if !file.is_open() {
            continue;
        }
        if !pages.contains_key(place) {
            match servers.page(assets, file.turn(), file.text(), waker.clone(), clipboard) {
                Ok(page) => {
                    kept.get(place).cloned().into_iter().for_each(|kept| page.keep(kept));
                    pages.insert(place.clone(), page);
                }
                Err(why) => {
                    file.shut(format!("its editor couldn't start: {why}"));
                    continue;
                }
            }
        }
        pages[place].show(file.turn(), file.text(), !file.is_on_disk());
    }
    problems.into_iter().for_each(|problem| s.say(problem));
    for (place, words) in left {
        changed |= !words.is_empty();
        words::found(s.editors_mut(), &place, words);
    }
    changed
}

/// The page of the file at `path` is gone, with something open in it. `known`: the window has the words.
#[cfg(not(target_arch = "wasm32"))]
fn gone(path: &str, known: bool) -> String {
    if known {
        return format!(
            "What you were writing in {path} isn't in the file. It stands above it when you open it again."
        );
    }
    format!("What was still open in {path} is lost: its page is gone.")
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: EditorsHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
