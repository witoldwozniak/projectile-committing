//! The editors on the display: documents, whiteboards, sheets and the like, which the user and the agents change together.
//! This crate belongs to the "Editors" part of docs/plan.md.
//!
//! An editor is an [`Editor`]: what its files are called, what a new one holds, whether it can change a file without
//! losing something, and how two changes at once are brought together. All of that works on the text of the file.
//! [`File`] does the rest for every editor: it reads, saves, notices what others change, and asks when both changed the
//! same. To add one, write its module, and name it in [`EDITORS`] and in [`view`].

use std::collections::BTreeMap;

use host::Host;
use rune::{El, KeyEvent, Tx};
use types::{Update, tracker};

#[cfg(not(target_arch = "wasm32"))]
pub mod builds;
#[cfg(not(target_arch = "wasm32"))]
pub mod data;
pub mod design;
pub mod docs;
mod frame;
pub mod merge;
mod scenes;
pub mod slides;

pub use frame::{File, Keep, Stands};
pub use scenes::scenes;

/// Every editor there is.
pub const EDITORS: &[&dyn Editor] = &[&docs::Docs];

/// One kind of file that can be changed on the display.
pub trait Editor: Sync {
    /// What one of its files is called, such as "document".
    fn name(&self) -> &'static str;

    /// How the names of its files end, such as ".md". A new one gets the first.
    fn endings(&self) -> &'static [&'static str];

    /// What is in a new file. An agent can start from the same.
    fn blank(&self) -> String;

    /// Whether `text` can be changed here without losing anything of it. `Err` says why not, to the user. Then the file
    /// isn't opened, and nothing is ever written to it.
    fn check(&self, text: &str) -> Result<(), String>;

    /// `mine` and `theirs` were both made from `base`. `Ok` has both changes. `Err` says what both changed, to the user,
    /// who then picks one.
    fn merge(&self, base: &str, mine: &str, theirs: &str) -> Result<String, String>;
}

/// The editor for the file at `path`, by its name.
pub fn editor(path: &str) -> Option<&'static dyn Editor> {
    let path = path.to_lowercase();
    let ends = |editor: &&&dyn Editor| editor.endings().iter().any(|ending| path.ends_with(ending));
    EDITORS.iter().find(ends).copied()
}

/// What the editors keep: every file that is open in one, by its folder and its path there.
#[derive(Default)]
pub struct State {
    files: BTreeMap<(String, String), File>,
    docs: BTreeMap<(String, String), docs::Doc>,
}

impl State {
    pub fn file(&self, directory: &str, path: &str) -> Option<&File> {
        self.files.get(&(directory.to_owned(), path.to_owned()))
    }

    pub fn file_mut(&mut self, directory: &str, path: &str) -> Option<&mut File> {
        self.files.get_mut(&(directory.to_owned(), path.to_owned()))
    }
}

/// The window, as this part sees it.
pub trait EditorsHost: Host {
    fn editors(&self) -> &State;
    fn editors_mut(&mut self) -> &mut State;
}

/// Opens a file for [`view`]. Does nothing when it is open.
pub fn open<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) {
    let Some(editor) = editor(path) else { panic!("no editor for {path}: ask editor() first") };
    let place = (directory.to_owned(), path.to_owned());
    s.editors_mut().files.entry(place).or_insert_with(|| File::open(editor, directory, path)).keep_open();
    poll(s, tx);
}

/// Makes a new file at `path` and opens it. If there is one already, that one is opened and stays as it is.
pub fn create<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) {
    let Some(editor) = editor(path) else { panic!("no editor for {path}: ask editor() first") };
    let place = (directory.to_owned(), path.to_owned());
    s.editors_mut().files.entry(place).or_insert_with(|| File::create(editor, directory, path)).keep_open();
    poll(s, tx);
}

/// The file isn't on the display any more. What wasn't saved is saved, and then it is forgotten. `Err` says why it has
/// to stay: something would be lost.
pub fn close<H: EditorsHost>(s: &mut H, directory: &str, path: &str, tx: &mut Tx) -> Result<(), String> {
    let Some(file) = s.editors_mut().file_mut(directory, path) else { return Ok(()) };
    file.close()?;
    poll(s, tx);
    Ok(())
}

/// The editor with the file, which [`open`] was called for. `session` is whose display it is on.
pub fn view<H: EditorsHost>(s: &H, session: &str, directory: &str, path: &str) -> El {
    let Some(file) = s.editors().file(directory, path) else { panic!("{path} isn't open") };
    frame::view(s, file, |_| match file.editor().name() {
        "document" => docs::view(s, session, file),
        other => unreachable!("no view for a {other}"),
    })
}

/// Takes in answers about files, and that one changed.
pub fn hear<H: EditorsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    s.editors_mut().files.values_mut().for_each(|file| file.hear(update));
    poll(s, tx);
}

pub fn hear_tracker<H: EditorsHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame: reads and saves what is due. Returns whether something changed that is drawn.
pub fn poll<H: EditorsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.clock();
    let (mut due, mut back) = (Vec::new(), Vec::new());
    for (place, file) in &mut s.editors_mut().files {
        while let Some(command) = file.next(now) {
            due.push((place.clone(), command));
        }
        if let Some(at) = file.due() {
            tx.wake_after(std::time::Duration::from_secs_f64((at - now).max(0.0)));
        }
        back.extend(file.comes_back().map(|why| (place.1.clone(), why)));
    }
    let changed = !due.is_empty();
    for ((directory, path), command) in due {
        let ticket = s.send(command.clone());
        s.editors_mut().file_mut(&directory, &path).expect("it was there a moment ago").sent(&command, ticket);
    }
    for (path, why) in back {
        s.say(format!("{path} was closed and couldn't be saved: {why}"));
        s.show(types::Item::File { path, lines: None }, host::Beside::Tab, tx);
    }
    let State { files, docs } = s.editors_mut();
    files.retain(|_, file| !file.is_closed());
    docs.retain(|place, _| files.contains_key(place));
    for (place, file) in files.iter().filter(|(_, file)| file.editor().name() == docs::Docs.name()) {
        docs.entry(place.clone()).or_default().follow(file);
    }
    changed
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: EditorsHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
