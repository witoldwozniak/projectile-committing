//! New files. Each starts in [`FOLDER`], which Git doesn't see, until somebody moves it to where it belongs.

#[cfg(not(target_arch = "wasm32"))]
use std::{
    io::{ErrorKind, Write},
    path::Path,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

use rune::{El, Tx};
use types::{Command, Refusal, Ticket, Update};

#[cfg(not(target_arch = "wasm32"))]
use crate::Answers;
use crate::{EDITORS, Editor, EditorsHost};

/// Where new files go, in the folder of their session: the display and the server hand out nothing from outside of it.
pub const FOLDER: &str = ".projectile/new";
/// Keeps Git from seeing what is in the folder, and itself.
const IGNORE: &str = "*\n";

/// A new file that is being made.
pub struct New {
    session: String,
    directory: String,
    editor: &'static dyn Editor,
    /// Which one of its name it is.
    number: usize,
    step: Step,
    /// How the window knows it: [`EditorsHost::makes`].
    made: u64,
}

enum Step {
    /// The folder is being hidden from Git.
    Folder(Ticket),
    File(Ticket),
    /// A program makes it, on a thread of its own.
    #[cfg(not(target_arch = "wasm32"))]
    Program(Receiver<Result<(), String>>),
}

impl New {
    pub fn asked_for(&self, answered: Ticket) -> bool {
        match self.step {
            Step::Folder(ticket) | Step::File(ticket) => ticket == answered,
            #[cfg(not(target_arch = "wasm32"))]
            Step::Program(_) => false,
        }
    }

    fn path(&self) -> String {
        let (name, ending) = (self.editor.name(), self.editor.endings()[0]);
        let name = name[..1].to_uppercase() + &name[1..];
        let number = if self.number > 1 { format!(" {}", self.number) } else { String::new() };
        format!("{FOLDER}/{name}{number}{ending}")
    }
}

/// A tile for each kind of file. It makes a new one on the display of `session`.
pub fn tiles<H: EditorsHost>(s: &H, session: &str, directory: &str, roomy: bool) -> Vec<El> {
    let mut editors = EDITORS.to_vec();
    editors.sort_by_key(|editor| editor.kind());
    let tile = |editor: &'static dyn Editor| {
        let (session, directory, name) = (session.to_owned(), directory.to_owned(), editor.name());
        let key = format!("new-{}", name.replace(' ', "-"));
        look::tile(s.look(), &key, &format!("New {name}"), editor.kind(), roomy)
            .on_press(move |s: &mut H, _: &mut Tx| make(s, &session, &directory, editor))
    };
    editors.into_iter().map(tile).collect()
}

/// Makes a new file for `editor` in `directory`, and shows it on the display of `session` once it is there.
pub fn make<H: EditorsHost>(s: &mut H, session: &str, directory: &str, editor: &'static dyn Editor) {
    let path = format!("{FOLDER}/.gitignore");
    let ticket = s.send(write(directory, path, IGNORE.to_owned()));
    let (session, directory, step) = (session.to_owned(), directory.to_owned(), Step::Folder(ticket));
    let made = s.makes(&session);
    s.editors_mut().new.push(New { session, directory, editor, number: 1, step, made });
}

/// It couldn't be made, and why.
fn failed<H: EditorsHost>(s: &mut H, new: &New, why: &str) {
    s.not_made(new.made);
    s.say(format!("No new {} was made: {why}", new.editor.name()));
}

/// It is there.
fn shows<H: EditorsHost>(s: &mut H, new: &New, tx: &mut Tx) {
    s.made(new.made, &new.path());
    s.show_file(Some(&new.session), &new.directory, &new.path(), tx);
}

/// Only when there is none yet.
fn write(directory: &str, path: String, text: String) -> Command {
    Command::Write { directory: directory.to_owned(), path, text, from: None }
}

/// Takes in how far the new files are.
pub fn hear<H: EditorsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    if let Update::Connected = update {
        // No answer comes any more to what was asked before.
        for new in std::mem::take(&mut s.editors_mut().new) {
            match new.step {
                Step::Folder(_) | Step::File(_) => {
                    s.not_made(new.made);
                    s.say(format!(
                        "The connection broke while a new {} was made. It may be in {FOLDER}.",
                        new.editor.name()
                    ));
                }
                #[cfg(not(target_arch = "wasm32"))]
                Step::Program(_) => s.editors_mut().new.push(new),
            }
        }
        return;
    }
    let (ticket, answer) = match update {
        Update::Written { ticket, .. } => (*ticket, Ok(())),
        Update::Refused { ticket, why } => (*ticket, Err(why)),
        _ => return,
    };
    let Some(at) = s.editors().new.iter().position(|new| new.asked_for(ticket)) else { return };
    let mut new = s.editors_mut().new.remove(at);
    match (&new.step, answer) {
        (Step::Folder(_), Ok(()) | Err(Refusal::Changed(_))) => next(s, new, tx),
        (_, Ok(())) => shows(s, &new, tx),
        // There is one of that name.
        (_, Err(Refusal::Changed(_))) => {
            new.number += 1;
            next(s, new, tx);
        }
        (_, Err(why)) => failed(s, &new, why.words()),
    }
}

/// Makes the file itself.
#[cfg_attr(target_arch = "wasm32", expect(unused_variables))]
fn next<H: EditorsHost>(s: &mut H, mut new: New, tx: &mut Tx) {
    // One that is on its way isn't there yet: two clicks right after each other make two files.
    let is_taken = |s: &H, new: &New| {
        let named = |other: &New| !matches!(other.step, Step::Folder(_));
        let waits = |other: &New| named(other) && other.directory == new.directory && other.path() == new.path();
        s.editors().new.iter().any(waits)
    };
    while is_taken(s, &new) {
        new.number += 1;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if !new.editor.is_made_by_a_program()
        && let Some(made) = make_here(&mut new)
    {
        return match made {
            Ok(()) => shows(s, &new, tx),
            Err(why) => failed(s, &new, &why),
        };
    }
    #[cfg(not(target_arch = "wasm32"))]
    if new.editor.is_made_by_a_program() {
        let place = |new: &New| Path::new(&new.directory).join(new.path());
        while place(&new).exists() || is_taken(s, &new) {
            new.number += 1;
        }
        let mut answers = new.editor.answers(&place(&new)).expect("a program that makes a file answers for it");
        let ((done, result), wake) = (channel(), s.waker());
        let make = move || {
            // Nobody waits for it any more when the window has closed.
            done.send(Answers::create(&mut *answers)).ok();
            wake();
        };
        if let Err(why) = std::thread::Builder::new().name("new file".into()).spawn(make) {
            return failed(s, &new, &why.to_string());
        }
        new.step = Step::Program(result);
        s.editors_mut().new.push(new);
        return;
    }
    new.step = Step::File(s.send(write(&new.directory, new.path(), new.editor.blank())));
    s.editors_mut().new.push(new);
}

/// Makes the file on this computer, when its folder is here. Only the system can promise that no other window or agent gets
/// the same name at the same moment: the server looks whether there is one, and then writes. `None`: the folder is
/// elsewhere, so the server has to do it.
#[cfg(not(target_arch = "wasm32"))]
fn make_here(new: &mut New) -> Option<Result<(), String>> {
    let project = Path::new(&new.directory).canonicalize().ok()?;
    let folder = project.join(FOLDER).canonicalize().ok()?;
    if !folder.starts_with(&project) {
        return Some(Err(format!("{FOLDER} is a link that leads out of the project.")));
    }
    loop {
        let name = new.path();
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(project.join(&name));
        match file {
            Ok(mut file) => {
                let written = file.write_all(new.editor.blank().as_bytes());
                return Some(written.map_err(|why| format!("{name} couldn't be written: {why}")));
            }
            Err(why) if why.kind() == ErrorKind::AlreadyExists => new.number += 1,
            Err(why) => return Some(Err(format!("{name} couldn't be written: {why}"))),
        }
    }
}

/// Shows the files that a program has made. Returns whether there were any.
#[cfg(not(target_arch = "wasm32"))]
pub fn poll<H: EditorsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let (mut made, mut waits) = (Vec::new(), Vec::new());
    for new in std::mem::take(&mut s.editors_mut().new) {
        let result = match &new.step {
            Step::Program(result) => result.try_recv(),
            _ => Err(TryRecvError::Empty),
        };
        match result {
            Ok(result) => made.push((new, result)),
            Err(TryRecvError::Empty) => waits.push(new),
            Err(TryRecvError::Disconnected) => made.push((new, Err("its program ended early.".to_owned()))),
        }
    }
    s.editors_mut().new = waits;
    let changed = !made.is_empty();
    for (new, result) in made {
        match result {
            Ok(()) => shows(s, &new, tx),
            Err(why) => failed(s, &new, &why),
        }
    }
    changed
}

#[cfg(target_arch = "wasm32")]
pub fn poll<H: EditorsHost>(_: &mut H, _: &mut Tx) -> bool {
    false
}
