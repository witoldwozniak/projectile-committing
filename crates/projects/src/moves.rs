//! A project whose folder is gone goes to another one, with what is kept of it. What its agents may do goes first. A project
//! can have others inside of it, and each of them has things of its own, so a move is made of steps: one for each folder
//! that something is kept for.

use std::collections::BTreeSet;
use std::path::Path;

use host::Place;
use look::{Mark, corner, size, space, text};
use rune::{El, Tx, col, row};
use types::{Command, tracker};

use crate::notes::{self, Note, Undo};
use crate::{OnDisk, ProjectsHost, doing, finder, keep, list, menu};

/// A project on its way to another folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    /// The folder that is gone.
    pub from: String,
    /// It is moved once more, because this folder was a wrong one.
    pub wrong: Option<String>,
    /// The project itself, and behind it those that are inside of it.
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Under this folder stands what is kept of it, such as its name and what its agents may do.
    pub home: String,
    /// Where it is inside of the project. Empty for the project itself.
    pub rest: String,
    /// The conversations that an earlier move took, and in which folder below `home` each works, whether that is there or not.
    /// `None`: all that are there.
    pub took: Option<Vec<(String, String)>>,
    /// They joined another project. What is kept for this one stayed under `home`.
    pub away: bool,
}

/// What a move to the folder `to` does.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub what: Move,
    pub to: String,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub part: Part,
    pub to: String,
    /// Somebody works in the project in `to` already. That one keeps what is its own.
    pub joins: bool,
    pub goes: Vec<Goes>,
}

/// A conversation, the folder that it is in, and the one where it belongs. That one isn't always there.
#[derive(Clone, Debug, PartialEq)]
pub struct Goes {
    pub session: String,
    pub from: String,
    pub to: String,
}

/// The folders that something is kept for.
fn kept_for<H: ProjectsHost>(s: &H) -> BTreeSet<String> {
    let (store, kept) = (s.store(), s.projects().kept());
    let records = store.records.iter().filter_map(|record| match &record.content {
        tracker::Content::Project(project) => Some(project.directory.clone()),
        _ => None,
    });
    let ours = kept.added.keys().chain(kept.names.keys()).chain(kept.pictures.keys());
    let ours = ours.chain(store.projects.order()).chain(s.settings().project_models.keys()).cloned();
    records.chain(ours).chain(s.has_permissions()).collect()
}

/// The nearest folder around `folder`, or itself, that something is kept for.
fn kept_around<H: ProjectsHost>(s: &H, folder: &str) -> Option<String> {
    nearest(&kept_for(s), folder).cloned()
}

fn nearest<'a>(all: &'a BTreeSet<String>, folder: &str) -> Option<&'a String> {
    all.iter().filter(|home| Path::new(folder).starts_with(home)).max_by_key(|home| home.len())
}

/// `folder`, which is in `old`, at the same place in `new`.
fn instead(folder: &str, old: &str, new: &str) -> Option<String> {
    let rest = Path::new(folder).strip_prefix(old).ok()?;
    let folder = if rest.as_os_str().is_empty() { Path::new(new).to_owned() } else { Path::new(new).join(rest) };
    folder.into_os_string().into_string().ok()
}

/// The move of the project in `home`, which hasn't gone anywhere yet.
pub fn of<H: ProjectsHost>(s: &H, home: &str) -> Move {
    let part = |home: &str, rest: &str| Part { home: home.to_owned(), rest: rest.to_owned(), took: None, away: false };
    let inside = kept_for(s);
    let inside = inside.iter().filter_map(|one| {
        let rest = Path::new(one).strip_prefix(home).ok()?.to_str()?;
        (!rest.is_empty()).then(|| part(one, rest))
    });
    Move { from: home.to_owned(), wrong: None, parts: std::iter::once(part(home, "")).chain(inside).collect() }
}

/// What the move to `to` would do. A project inside of it stays where it is when its folder isn't in the new one: then it is
/// gone by itself, and can be shown the way by itself.
pub fn plan<H: ProjectsHost>(s: &H, what: &Move, to: &str) -> Plan {
    let store = s.store();
    let all: BTreeSet<String> = what.parts.iter().map(|part| part.home.clone()).collect();
    let steps = what.parts.iter().filter_map(|part| {
        let folder =
            if part.rest.is_empty() { to.to_owned() } else { format!("{}/{}", to.trim_end_matches('/'), part.rest) };
        let is_there = folder == part.home;
        if is_there && !part.away || !part.rest.is_empty() && !Path::new(&folder).is_dir() {
            return None;
        }
        let took: Vec<(String, String)> = match &part.took {
            Some(took) => took.iter().filter(|(session, _)| store.session(session).is_some()).cloned().collect(),
            None => {
                // The threads of a conversation go along with it.
                let ours = store.sessions().filter(|info| store.root(&info.id) == info.id);
                let ours = ours.filter(|info| nearest(&all, &info.directory) == Some(&part.home));
                ours.map(|info| (info.id.clone(), info.directory.clone())).collect()
            }
        };
        let goes = took.into_iter().filter_map(|(session, from)| {
            let to = instead(&from, &part.home, &folder)?;
            Some(Goes { session, from, to })
        });
        let goes: Vec<Goes> = goes.collect();
        let joins = !is_there && joins(s, &part.home, &folder, &goes);
        Some(Step { part: part.clone(), to: folder, joins, goes })
    });
    let steps = steps.collect();
    Plan { what: what.clone(), to: to.to_owned(), steps }
}

/// Whether the project in `to` has something of its own, which stays with it then: rules for agents, tasks, a name, a picture,
/// or channels that aren't among those that `goes`. Channels alone don't count when both folders are the same project for the
/// harness: whoever renames a folder may begin a channel there before they show where it is.
fn joins<H: ProjectsHost>(s: &H, old: &str, to: &str, goes: &[Goes]) -> bool {
    let (store, records, kept) = (s.store(), &s.store().records, s.projects().kept());
    let has = |project: &tracker::Record| records.of_project(&project.id).next().is_some();
    let other = |session: &str| !goes.iter().any(|one| one.session == session);
    s.has_permissions().iter().any(|home| home == to)
        || records.project_at(to).is_some_and(has)
        || kept.names.contains_key(to)
        || kept.pictures.contains_key(to)
        || store.conversations(to).iter().any(|info| other(&info.id)) && !is_same(s, old, to)
}

/// Whether both folders are one project for the harness, such as a renamed one, or two clones of a repository.
fn is_same<H: ProjectsHost>(s: &H, old: &str, home: &str) -> bool {
    let store = s.store();
    let there = store.projects.at(home).map(|project| &project.id);
    let there = there.or_else(|| store.conversations(home).first().and_then(|info| info.project.as_ref()));
    let old = store.sessions().filter(|info| Path::new(&info.directory).starts_with(old));
    let mut old = old.filter_map(|info| info.project.as_ref());
    there.is_some_and(|there| old.any(|project| project == there))
}

/// What the user is asked before: agents change the files in the new folder.
pub fn question<H: ProjectsHost>(s: &H, plan: &Plan) -> String {
    let projects = &s.store().projects;
    let (from, to) = (&plan.what.from, &plan.to);
    let (name, there) = (projects.short_name(&plan.what.parts[0].home), projects.short_name(to));
    let names = |goes: bool| -> Vec<String> {
        let inside = plan.what.parts.iter().filter(|part| !part.rest.is_empty());
        let inside = inside.filter(|part| plan.steps.iter().any(|step| step.part == **part) == goes);
        inside.map(|part| format!("\u{201c}{}\u{201d}", projects.short_name(&part.home))).collect()
    };
    let (goes, stays) = (names(true).join(", "), names(false).join(", "));
    let mut more = String::new();
    if !goes.is_empty() {
        more += &format!(" With it goes what is inside: {goes}.");
    }
    if !stays.is_empty() {
        more += &format!(" Not there, and so not moved: {stays}.");
    }
    if s.same_folders() && !Path::new(from).is_dir() {
        more += " Nothing can go back to the old folder while it is gone, only on to another one.";
    }
    if plan.steps.first().is_some_and(|step| step.joins) {
        return format!(
            "\u{201c}{there}\u{201d} in {to} is another project already. The channels of \u{201c}{name}\u{201d} from {from} would \
             join it, and their agents would change its files. The tasks and settings of \u{201c}{name}\u{201d} don't come \
             along, and of what agents may do the stricter counts.{more} Is that what you want?"
        );
    }
    format!(
        "The channels of \u{201c}{name}\u{201d} would continue in {to} instead of {from}, and their agents would change the files \
         there.{more} Is that the folder of the project?"
    )
}

/// Moves a project to `to`, once what its agents may do holds there.
pub fn start<H: ProjectsHost>(s: &mut H, what: &Move, to: &str, tx: &mut Tx) {
    if !s.listed() {
        // The older ones come later, and would stay behind.
        return s.say("Nothing was moved. The app is still loading your channels. Try again in a moment.".into());
    }
    let plan = plan(s, what, to);
    if plan.steps.is_empty() {
        return s.say(format!("The project is in {to} already, so nothing has to be moved."));
    }
    match s.permissions_move(&plan) {
        Ok(true) => finish(s, &plan, tx),
        Ok(false) => {}
        Err(why) => s.say(format!("Nothing was moved. {why}")),
    }
}

/// The project is in its new folder from now on, and so are its conversations.
pub fn finish<H: ProjectsHost>(s: &mut H, plan: &Plan, tx: &mut Tx) {
    let Plan { what, to, steps } = plan;
    let name = s.store().projects.short_name(&what.parts[0].home).to_owned();
    // Whoever is in one of the conversations, or in the new folder already, stays there. Until the harness has moved them, the
    // new folder has none.
    let here = match s.place() {
        Place::Session(here) => Some(here).filter(|here| {
            let goes = steps.iter().flat_map(|step| &step.goes).any(|one| one.session == *here);
            goes || doing::home_of(s, here) == Some(&**to)
        }),
        _ => None,
    };
    let ours = steps.iter().filter(|step| step.part.rest.is_empty()).flat_map(|step| &step.goes);
    let latest = ours.max_by_key(|one| s.store().session(&one.session).map(types::Session::active));
    let then = here.or_else(|| latest.map(|one| one.session.clone()));
    let then = then.map_or_else(|| Place::Project(to.clone()), Place::Session);
    let mut known = s.store().projects.order().to_vec();
    let mut parts = what.parts.clone();
    for step in steps {
        let old = &step.part.home;
        bring(s, step, &known);
        known.iter_mut().filter(|home| *home == old).for_each(|home| home.clone_from(&step.to));
        for one in &step.goes {
            // One that worked in a folder of it which is no more goes on in the project's own.
            let directory = if Path::new(&one.to).is_dir() { &one.to } else { &step.to };
            s.send(Command::WorkIn { session: one.session.clone(), directory: directory.clone() });
        }
        let part = parts.iter_mut().find(|part| **part == step.part).expect("the steps are made from the parts");
        let took =
            step.goes.iter().map(|one| (one.session.clone(), if step.joins { &one.from } else { &one.to }.clone()));
        part.took = Some(took.collect());
        part.away = step.joins;
        if !step.joins {
            part.home.clone_from(&step.to);
        }
    }
    let joins = steps.iter().any(|step| step.joins && step.part.rest.is_empty());
    let is_back = *to == what.from;
    let title = match joins {
        _ if is_back => format!("\u{201c}{name}\u{201d} is back"),
        true => format!("\u{201c}{name}\u{201d} joined \u{201c}{}\u{201d}", s.store().projects.name(to)),
        false => format!("\u{201c}{name}\u{201d} was moved"),
    };
    let note = Note {
        key: format!("moved-{to}"),
        title,
        words: if is_back { format!("In {to}.") } else { format!("From {} to {to}.", what.from) },
        mark: Mark::Done,
        opens: Place::Project(to.clone()),
        choices: Vec::new(),
    };
    notes::forget_moves(s);
    if is_back {
        notes::show(s, note);
        return s.go(then, tx);
    }
    notes::show_with_undo(s, note, Undo::Moved(Move { from: what.from.clone(), wrong: Some(to.clone()), parts }));
    s.go(then, tx);
}

/// Has what is kept for a project hold in its new folder. When it joins another one there, it stays under the old folder.
fn bring<H: ProjectsHost>(s: &mut H, step: &Step, known: &[String]) {
    let (now, old, new) = (s.now(), &*step.part.home, &*step.to);
    s.folder_moved(old, new, step.joins);
    if step.joins {
        return keep(s, |kept| _ = kept.added.remove(old));
    }
    keep(s, |kept| kept.relocate(known, old, new, now));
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
}

/// Takes a move back. When the first folder is still gone nothing can go there, so the user is asked where the project is.
pub fn undo<H: ProjectsHost>(s: &mut H, what: &Move, tx: &mut Tx) {
    if Path::new(&what.from).is_dir() {
        return start(s, what, &what.from, tx);
    }
    finder::find_again(s, what.clone(), tx);
}

/// The folders whose state counts for the notes above the text box, besides those of the projects.
pub fn looks_at<H: ProjectsHost>(s: &H, open: Option<&str>) -> Vec<String> {
    s.has_permissions().into_iter().chain(open.and_then(|folder| kept_around(s, folder))).collect()
}

/// A folder that is gone and has rules for its agents, while the project in `home` is the same one for the harness. That
/// happens when somebody opens the renamed folder instead of showing where it is. One that was taken off the list is left
/// alone.
fn left_behind<H: ProjectsHost>(s: &H, home: &str) -> Option<String> {
    let removed = &s.projects().kept().removed;
    let is_left = |old: &String| {
        old != home && !removed.contains_key(old) && s.folder_is(old) == OnDisk::Gone && is_same(s, old, home)
    };
    s.has_permissions().into_iter().find(is_left)
}

/// What stands above the text box while the folder that the conversation `session` works in is gone, so that every tool of its
/// agent would fail, or while something of its project is still kept for a folder that is gone.
pub fn folder_note<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    let store = s.store();
    // A thread's worktree goes with its task.
    if store.root(session) != session {
        return None;
    }
    let folder = store.session(session).map(|info| &*info.directory).or_else(|| s.folder(session))?;
    let home = doing::home_of(s, session).unwrap_or_else(|| store.projects.around(folder)).to_owned();
    let name = store.projects.name(&home).to_owned();
    let gone = s.folder_is(folder) == OnDisk::Gone;
    let old = if gone { kept_around(s, folder).unwrap_or_else(|| home.clone()) } else { left_behind(s, &home)? };
    let says = if gone {
        format!("The folder {folder} can't be found, so agents can't work here. It may have been moved or renamed.")
    } else {
        let old_name = store.projects.short_name(&old);
        format!(
            "\u{201c}{old_name}\u{201d} in {old} is gone, and this is the same project in another folder. What its agents \
             may do doesn't count here yet."
        )
    };
    let is_there = matches!(s.folder_is(&home), OnDisk::There { .. });
    let look = s.look();
    let off = (!gone).then(|| {
        let (old, words) = (old.clone(), "It was deleted: take it off the list");
        look::button(look, "old-is-deleted", words)
            .fill(look.selected)
            .on_press(move |s: &mut H, tx: &mut Tx| list::remove(s, &old, tx))
    });
    let button = if is_there && old != home {
        let words = if gone {
            format!("Continue in \u{201c}{name}\u{201d}\u{2026}")
        } else {
            "Bring it all here\u{2026}".into()
        };
        look::button(look, "bring-here", &words)
            .on_press(move |s: &mut H, tx: &mut Tx| finder::ask(s, &of(s, &old), home.clone(), tx))
    } else if is_there && home != folder && store.session(session).is_some() {
        // Only a folder of the project is gone, such as a worktree.
        let session = session.to_owned();
        look::button(look, "work-in-project", &format!("Continue in \u{201c}{name}\u{201d}")).on_press(
            move |s: &mut H, _: &mut Tx| {
                s.send(Command::WorkIn { session: session.clone(), directory: home.clone() });
            },
        )
    } else {
        look::button(look, "find-again", "Show where it is now\u{2026}")
            .on_press(move |s: &mut H, tx: &mut Tx| finder::find_again(s, of(s, &old), tx))
    };
    let words = rune::text(says).font(text::BODY).color(look.text).w_full().wrap_anywhere();
    let panel = col().key("folder-gone").role("status").w_full().padding(space::M).gap(space::S).items_start();
    let panel = panel.radius(corner::ROW).border(size::LINE, look.line).fill(look.raised);
    let buttons = row().gap(space::S).flex_wrap().child(button.fill(look.selected).shrink_by(0.0)).children(off);
    Some(panel.child(words).child(buttons))
}
