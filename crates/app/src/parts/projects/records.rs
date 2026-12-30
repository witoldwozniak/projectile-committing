//! The project records of the work tracker. Tasks, reports and rules belong to one, so the window makes it for every project
//! that it shows. How its id is made is in `format/README.md`.

use std::collections::HashMap;

use host::Host as _;
use types::tracker::{Change, Content, Project, ProjectState, Update};
use types::{Refusal, Ticket};

use crate::app::App;

#[derive(Default)]
pub struct Records {
    /// All records were heard. Before that a missing one says nothing.
    known: bool,
    /// What was saved already: the last name of each folder, and for a record that was removed the number of that. What was
    /// refused isn't tried again.
    saved: HashMap<String, (String, u64)>,
    /// The folders of the records that are being made.
    made: HashMap<Ticket, String>,
    /// Projects whose record goes from one folder to the other, with the question to the tracker while it wasn't answered.
    /// Until the record and the list say the new folder, neither of the two gets another record.
    moving: Vec<Moving>,
}

struct Moving {
    old: String,
    new: String,
    asked: Option<Ticket>,
    /// When, on the window's clock.
    at: f64,
}

/// So long the old folder can still be on the list, in seconds. A conversation that couldn't be moved stays in it, and then
/// it needs a record again.
const LEAVES: f64 = 30.0;

/// The same for the same folder, so that two windows make the same record.
pub(super) fn id_of(directory: &str) -> String {
    let hash = ring::digest::digest(&ring::digest::SHA256, directory.as_bytes());
    let digits: String = hash.as_ref()[..8].iter().map(|byte| format!("{byte:02x}")).collect();
    format!("project_{digits}")
}

pub fn hear_tracker(s: &mut App, update: &Update) {
    if let Update::Refused { ticket, .. } = update {
        s.projects.records.moving.retain(|one| one.asked != Some(*ticket));
    }
    match update {
        Update::All(_) => s.projects.records.known = true,
        Update::Offline(_) => s.projects.records.known = false,
        Update::Done(ticket) => _ = s.projects.records.made.remove(ticket),
        Update::Refused { ticket, .. } => {
            let removed = says_itself(s, update);
            let Some(home) = s.projects.records.made.remove(ticket).filter(|_| removed) else { return };
            // The first try may not have known that it was removed. With the number of that it can be made again.
            let known = s.store.records.removed(&id_of(&home)).unwrap_or(0);
            if s.projects.records.saved.get(&home).is_none_or(|(_, tried)| *tried == known) {
                projects::record_removed(s, home);
            }
        }
        _ => {}
    }
}

/// Whether `update` refuses to make a record that was there before. Home says that, and every window would.
pub fn says_itself(s: &App, update: &Update) -> bool {
    matches!(update, Update::Refused { ticket, why: Refusal::Changed(_) } if s.projects.records.made.contains_key(ticket))
}

/// The project in `old` is in `new` now. Its tasks, reports and rules belong to its record, so that goes along.
pub fn moved(s: &mut App, old: &str, new: &str) {
    assert_ne!(old, new, "it is there already");
    let records = &s.store.records;
    let Some(record) = records.project_at(old) else { return };
    // Both have tasks, and those of one project can't be given to another record at once.
    if records.project_at(new).is_some_and(|there| records.of_project(&there.id).next().is_some()) {
        return;
    }
    // The one that was made when the user only opened the new folder. Nothing belongs to it.
    let empty = records.project_at(new).map(|empty| Change::Remove { id: empty.id.clone(), revision: empty.revision });
    let Content::Project(project) = &record.content else { unreachable!("it was found as one") };
    let content = Content::Project(Project { directory: new.to_owned(), ..project.clone() });
    let change = Change::Save { id: record.id.clone(), content, revision: record.revision };
    if let Some(empty) = empty {
        s.save(empty);
    }
    let asked = Some(s.save(change));
    let at = s.clock();
    s.projects.records.moving.push(Moving { old: old.to_owned(), new: new.to_owned(), asked, at });
}

/// Makes the records that are missing, and gives a project the name that it has in the harness now.
pub fn poll(s: &mut App) {
    if !s.projects.records.known {
        return;
    }
    let clock = s.clock();
    let (projects, records) = (&s.store.projects, &s.store.records);
    let listed = |home: &String| projects.order().contains(home);
    s.projects
        .records
        .moving
        .retain(|one| listed(&one.old) && clock - one.at < LEAVES || records.project_at(&one.new).is_none());
    let moving = &s.projects.records.moving;
    let rests = |home: &&String| !moving.iter().any(|one| one.old == **home || one.new == **home);
    let change = |home: &String| {
        // Not the one that the user gave it in the app: agents wouldn't know who is meant.
        let name = projects.own_name(home).to_owned();
        // The server names a folder without a slash at the end, and somebody who types it may not.
        let directory = match home.trim_end_matches('/') {
            "" => home,
            directory => directory,
        };
        let Some(record) = records.project_at(directory) else {
            let project = Project { name, directory: directory.to_owned(), state: ProjectState::Active };
            let id = id_of(directory);
            let removed = records.removed(&id).unwrap_or(0);
            return Some((directory.to_owned(), project, id, removed, true));
        };
        let Content::Project(project) = &record.content else { unreachable!("it was found as one") };
        // A folder that the harness has no project for is called by its last part, which is no reason to change a name.
        let differs = projects.at(home).is_some() && project.name != name;
        differs.then(|| {
            (directory.to_owned(), Project { name, ..project.clone() }, record.id.clone(), record.revision, false)
        })
    };
    let changes: Vec<_> = projects.order().iter().filter(rests).filter_map(change).collect();
    for (home, project, id, revision, new) in changes {
        let now = (project.name.clone(), if new { revision } else { 0 });
        let last = s.projects.records.saved.insert(home.clone(), now.clone());
        if last != Some(now) {
            let ticket = s.save(Change::Save { id, content: Content::Project(project), revision });
            if new {
                s.projects.records.made.insert(ticket, home);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_always_has_the_same_id() {
        // As `printf %s /work/lighthouse | sha256sum` says it.
        assert_eq!(id_of("/work/lighthouse"), "project_5d11f19154f2d207");
        assert_ne!(id_of("/work/lighthouse"), id_of("/work/Lighthouse"));
    }
}
