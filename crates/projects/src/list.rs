//! Which projects there are: adding one, taking one off the list, and what the user calls it. Nothing here changes a file
//! or a conversation.

use std::path::Path;

use host::Place;
use look::Mark;
use rune::{FileDialogOptions, Tx};

use crate::bits::count;
use crate::notes::Undo;
use crate::{Note, ProjectsHost, doing, home_open, keep, notes};

/// The project in `folder` is on the list from now on, with all that it had when it was there before. A clone and a worktree
/// are projects of their own. A folder in the middle of one stands for all of it.
pub fn add<H: ProjectsHost>(s: &mut H, folder: &str) {
    let checkout = checkout_of(Path::new(folder)).filter(|_| s.same_folders()).and_then(Path::to_str);
    let (now, home) = (s.now(), checkout.unwrap_or_else(|| s.store().projects.around(folder)).to_owned());
    keep(s, |kept| {
        kept.removed.remove(&home);
        kept.added.entry(home).or_insert(now);
    });
}

/// The checkout that `folder` is in. A repository of the home folder, such as one for settings, isn't what is meant.
fn checkout_of(folder: &Path) -> Option<&Path> {
    let checkout = folder.ancestors().find(|folder| folder.join(".git").exists())?;
    (checkout == folder || !host::holds_home(checkout)).then_some(checkout)
}

/// Takes the project off the list. Its agents continue, and what needs the user there still comes to Home.
pub fn remove<H: ProjectsHost>(s: &mut H, home: &str, tx: &mut Tx) {
    let (now, known) = (s.now(), s.store().projects.order().to_vec());
    let (name, works) = (s.store().projects.name(home).to_owned(), doing::working(s, home));
    let is_open = home_open(s).as_deref() == Some(home);
    keep(s, |kept| kept.remove(&known, home, now));
    let agents = match works {
        0 => String::new(),
        1 => " One agent is still working there. It continues, and what needs you comes to Home.".to_owned(),
        n => format!(
            " {} are still working there. They continue, and what needs you comes to Home.",
            count(n, "", "agents")
        ),
    };
    let note = Note {
        key: format!("removed-{home}"),
        title: format!("\u{201c}{name}\u{201d} is off the list"),
        words: format!("Nothing was deleted. Add its folder again, and everything is back.{agents}"),
        mark: Mark::Quiet,
        opens: Place::Home,
        choices: Vec::new(),
    };
    notes::show_with_undo(s, note, Undo::Removed(home.to_owned()));
    if is_open {
        s.go(Place::Home, tx);
    }
}

/// Puts a project back that was just taken off the list, at its old place.
pub fn undo<H: ProjectsHost>(s: &mut H, home: &str) {
    keep(s, |kept| _ = kept.removed.remove(home));
}

pub fn rename<H: ProjectsHost>(s: &mut H, home: &str, name: &str) {
    let own = s.store().projects.own_name(home).to_owned();
    keep(s, |kept| kept.rename(home, &own, name));
}

/// Shows its folder in the system's program for files.
pub fn open_folder<H: ProjectsHost>(s: &mut H, home: &str, tx: &mut Tx) {
    // A program could answer to the name of a file that stands there now.
    if !Path::new(home).is_dir() {
        return s.say(format!("There is no folder {home} any more."));
    }
    if let Err(why) = tx.open_path(home) {
        s.say(format!("{home} can't be opened: {why}."));
    }
}

/// Has the user pick a picture for the project.
pub fn pick_picture<H: ProjectsHost>(s: &mut H, home: String, tx: &mut Tx) {
    if std::mem::replace(&mut s.projects_mut().picks, true) {
        return;
    }
    let options = FileDialogOptions { title: "Choose a picture".into(), ..Default::default() };
    let options = options.filter("Pictures", &["png", "jpg", "jpeg", "webp", "svg", "gif"]);
    tx.open_file(options, move |s: &mut H, picked, _| {
        s.projects_mut().picks = false;
        match picked {
            Ok(None) => {}
            Ok(Some(file)) => s.take_picture(&home, Some(&file)),
            Err(why) => s.say(format!("No picture can be chosen here: {why}.")),
        }
    });
}
