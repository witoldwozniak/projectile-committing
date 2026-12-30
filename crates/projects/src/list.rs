//! Which projects there are: adding one, taking one off the list, and what the user calls it. Nothing here changes a file
//! or a conversation.

use std::path::Path;

use host::Place;
use look::{Mark, corner, size, space, text};
use rune::{El, FileDialogOptions, Tx, col};
use types::{Command, Update};

use crate::bits::count;
use crate::notes::Undo;
use crate::{Note, OnDisk, ProjectsHost, doing, finder, home_open, keep, menu, notes};

/// The project in `folder` is on the list from now on, with all that it had when it was there before. A clone and a worktree
/// are projects of their own. A folder in the middle of one stands for all of it.
pub fn add<H: ProjectsHost>(s: &mut H, folder: &str) {
    let (now, home) = (s.now(), home_of(s, folder));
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

/// Says that the folder of a project that was just added has no Git. The project is taken as it is.
pub fn say_without_git<H: ProjectsHost>(s: &mut H, folder: &str) {
    let name = s.store().projects.name(folder).to_owned();
    let note = Note {
        key: format!("no-git-{folder}"),
        title: format!("\u{201c}{name}\u{201d} has no Git"),
        words: "Agents can work there, but the app can't show you what they change.".to_owned(),
        mark: Mark::Quiet,
        opens: Place::Project(folder.to_owned()),
        choices: Vec::new(),
    };
    notes::show_with_undo(s, note, Undo::StartGit(folder.to_owned()));
}

/// Starts Git in `folder`, and commits nothing. Only a click of the user does.
pub fn start_git<H: ProjectsHost>(s: &mut H, folder: &str) {
    let ticket = s.send(Command::StartGit { directory: folder.to_owned() });
    s.projects_mut().gits.insert(ticket, folder.to_owned());
}

pub fn hear<H: ProjectsHost>(s: &mut H, update: &Update) {
    match update {
        // An answer that was on its way may never come.
        Update::Connected => s.projects_mut().gits.clear(),
        Update::Done(ticket) => {
            if let Some(folder) = s.projects_mut().gits.remove(ticket) {
                git_started(s, &folder);
            }
        }
        Update::Refused { ticket, why } => {
            if let Some(folder) = s.projects_mut().gits.remove(ticket) {
                let name = s.store().projects.name(&folder).to_owned();
                s.say(format!("Git didn't start in \u{201c}{name}\u{201d}: {}", why.words()));
            }
        }
        _ => {}
    }
}

fn git_started<H: ProjectsHost>(s: &mut H, folder: &str) {
    let name = s.store().projects.name(folder).to_owned();
    // A note goes where it leads to, and the user wants to read this one wherever they are.
    let opens = if s.place() == Place::Home { Place::Project(folder.to_owned()) } else { Place::Home };
    let note = Note {
        key: format!("no-git-{folder}"),
        title: format!("Git was started in \u{201c}{name}\u{201d}"),
        words: "All files that are there count as new until the first commit.".to_owned(),
        mark: Mark::Done,
        opens,
        choices: Vec::new(),
    };
    notes::show(s, note);
}

/// The folder of the project that `folder` is in: its checkout, or the project around it.
pub fn home_of<H: ProjectsHost>(s: &H, folder: &str) -> String {
    let checkout = checkout_of(Path::new(folder)).filter(|_| s.same_folders()).and_then(Path::to_str);
    checkout.unwrap_or_else(|| s.store().projects.around(folder)).to_owned()
}

/// Whether the project in `old` would come to one that is there already.
pub fn joins<H: ProjectsHost>(s: &H, new: &str) -> bool {
    let store = s.store();
    let projects = &store.projects;
    projects.order().iter().any(|home| home == new)
        || projects.at(new).is_some()
        || store.records.project_at(new).is_some()
}

/// What the user is asked before the project in `old` goes to `new`: its agents change the files there, and there is no way
/// back in one step.
pub fn moving<H: ProjectsHost>(s: &H, old: &str, new: &str) -> String {
    let projects = &s.store().projects;
    let (name, there) = (projects.name(old), projects.name(new));
    if joins(s, new) {
        return format!(
            "\u{201c}{there}\u{201d} in {new} is another project already. The channels of \u{201c}{name}\u{201d} would join it for \
             good, and their agents would change its files. Is that what you want?"
        );
    }
    format!(
        "The channels of \u{201c}{name}\u{201d} continue in {new}, and their agents change the files there. Is that its folder?"
    )
}

/// Moves the project in `old`, whose folder is gone, to `new`, once what its agents may do holds there.
pub fn show_where<H: ProjectsHost>(s: &mut H, old: &str, new: &str, tx: &mut Tx) {
    let joins = joins(s, new);
    match s.permissions_move(old, new, joins) {
        Ok(true) => relocate(s, old, new, tx),
        Ok(false) => {}
        Err(why) => s.say(format!("Nothing was moved. {why}")),
    }
}

/// The project in `old`, whose folder is gone, is in `new` from now on, and so are its conversations.
pub fn relocate<H: ProjectsHost>(s: &mut H, old: &str, new: &str, tx: &mut Tx) {
    let (now, known) = (s.now(), s.store().projects.order().to_vec());
    let below = |folder: &str| Path::new(folder).strip_prefix(old).ok().map(|rest| Path::new(new).join(rest));
    let store = s.store();
    // The threads of a conversation go along with it.
    let conversations = store.sessions().filter(|info| store.root(&info.id) == info.id);
    let moves = conversations.filter_map(|info| {
        let to = below(&info.directory)?;
        // One that worked in a folder of it which is no more goes on in the project's own.
        let to = if to.is_dir() { to.to_str()?.trim_end_matches('/').to_owned() } else { new.to_owned() };
        Some((info.id.clone(), to))
    });
    let moves: Vec<(String, String)> = moves.collect();
    // Whoever is in a conversation stays there. Until the harness has moved them, the new folder has none.
    let here = match s.place() {
        Place::Session(here) => Some(here).filter(|here| moves.iter().any(|(session, _)| session == here)),
        _ => None,
    };
    let latest = || s.store().conversations(old).first().map(|info| info.id.clone());
    let then = here.or_else(latest).map_or_else(|| Place::Project(new.to_owned()), Place::Session);
    s.folder_moved(old, new);
    keep(s, |kept| kept.relocate(&known, old, new, now));
    if let Some(model) = s.settings().project_models.get(old).cloned() {
        let mut settings = s.settings().clone();
        settings.project_models.remove(old);
        settings.project_models.entry(new.to_owned()).or_insert(model);
        s.change_settings(settings);
    }
    if s.settings().muted.contains(old) {
        menu::mute(s, old, false);
        menu::mute(s, new, true);
    }
    for (session, directory) in moves {
        s.send(Command::WorkIn { session, directory });
    }
    s.go(then, tx);
}

/// What stands above the text box while the folder that the conversation `session` works in is gone. Every tool of its agent
/// would fail there.
pub fn folder_note<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    let store = s.store();
    // A thread's worktree goes with its task.
    if store.root(session) != session {
        return None;
    }
    let folder = store.session(session).map(|info| &*info.directory).or_else(|| s.folder(session))?;
    if s.folder_is(folder) != OnDisk::Gone {
        return None;
    }
    let look = s.look();
    let home = doing::home_of(s, session).unwrap_or(folder).to_owned();
    let is_there = matches!(s.folder_is(&home), OnDisk::There { .. });
    let says =
        format!("The folder {folder} can't be found, so agents can't work here. It may have been moved or renamed.");
    let button = if is_there && home != folder && store.session(session).is_some() {
        let (session, name) = (session.to_owned(), store.projects.name(&home).to_owned());
        look::button(look, "work-in-project", &format!("Continue in \u{201c}{name}\u{201d}")).on_press(
            move |s: &mut H, _: &mut Tx| {
                s.send(Command::WorkIn { session: session.clone(), directory: home.clone() });
            },
        )
    } else {
        look::button(look, "find-again", "Show where it is now\u{2026}")
            .on_press(move |s: &mut H, tx: &mut Tx| finder::find_again(s, home.clone(), tx))
    };
    let words = rune::text(says).font(text::BODY).color(look.text).w_full().wrap_anywhere();
    let panel = col().key("folder-gone").role("status").w_full().padding(space::M).gap(space::S).items_start();
    let panel = panel.radius(corner::ROW).border(size::LINE, look.line).fill(look.raised);
    Some(panel.child(words).child(button.fill(look.selected).shrink_by(0.0)))
}
