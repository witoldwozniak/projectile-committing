//! What this part keeps for the next window ([`host::Host::keep`]): how the strip is grouped, what was put away, what was
//! read, and how the window is laid out.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};
use types::Time;

/// The name that it is kept under.
pub const PART: &str = "projects";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The strip, from top to bottom. A project that isn't in it comes after the others.
    pub strip: Vec<Spot>,
    /// What the user did with a finished thread, by its session.
    pub settled: BTreeMap<String, Settled>,
    /// Up to when the user has read a thread. The harness keeps it for conversations only.
    pub read: BTreeMap<String, Time>,
    /// When this was first kept. What ended before that isn't news.
    pub since: Time,
    /// When the user last looked at the timeline.
    pub looked: Time,
    /// The display is in the center, and the chat on the right.
    pub swapped: bool,
    /// How much of the room the column in the center gets. `None`: as designed.
    pub share: Option<f32>,
    /// Sections of the channels that are folded or unfolded, against how they start.
    pub turned: BTreeSet<String>,
    /// Reminders and banked resets that the user was told of.
    pub told: BTreeSet<String>,
}

/// One place of the strip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    /// By the project's folder on the computer.
    Project(String),
    Folder(Folder),
}

/// Projects that the user put together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: u64,
    pub name: String,
    pub open: bool,
    pub projects: Vec<String>,
}

/// It counts until something happens in the thread after `at`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settled {
    pub away: bool,
    pub at: Time,
}

/// What is dragged on the strip.
#[derive(Clone, Debug, PartialEq)]
pub enum Dragged {
    Project(String),
    Folder(u64),
}

/// Where it goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Between the spots of the strip: before the one at this place.
    Between(usize),
    /// Into the folder, before the project at this place.
    Within(u64, usize),
    /// Together with the project, in a new folder.
    With(String),
}

impl Kept {
    /// The strip with every project in `known`, each once. It also has those that aren't known right now, so that they
    /// come back to where they were.
    pub fn spots(&self, known: &[String]) -> Vec<Spot> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut spots = Vec::new();
        for spot in &self.strip {
            match spot {
                Spot::Project(home) if seen.insert(home.clone()) => spots.push(spot.clone()),
                Spot::Project(_) => {}
                Spot::Folder(folder) => {
                    let mut folder = folder.clone();
                    folder.projects.retain(|home| seen.insert(home.clone()));
                    if !folder.projects.is_empty() {
                        spots.push(Spot::Folder(folder));
                    }
                }
            }
        }
        spots.extend(known.iter().filter(|home| !seen.contains(*home)).cloned().map(Spot::Project));
        spots
    }

    /// Only what is in `known`, for the eye.
    pub fn shown(&self, known: &[String]) -> Vec<Spot> {
        let mut spots = self.spots(known);
        for spot in &mut spots {
            if let Spot::Folder(folder) = spot {
                folder.projects.retain(|home| known.contains(home));
            }
        }
        spots.retain(|spot| match spot {
            Spot::Project(home) => known.contains(home),
            Spot::Folder(folder) => !folder.projects.is_empty(),
        });
        spots
    }

    /// Puts `dragged` at `target`, which counts the places of [`Self::shown`]. `id` names a folder that is made.
    pub fn put(&mut self, known: &[String], dragged: &Dragged, target: &Target, id: u64) {
        let shown = self.shown(known);
        let mut spots = self.spots(known);
        // What to stand before, because the places change once it is taken out.
        let before = match target {
            Target::Between(at) => shown[*at..].iter().find(|spot| !is(spot, dragged)).cloned(),
            _ => None,
        };
        let beside = match target {
            Target::Within(folder, at) => {
                let projects = shown.iter().find_map(|spot| match spot {
                    Spot::Folder(found) if found.id == *folder => Some(&found.projects),
                    _ => None,
                });
                projects
                    .and_then(|all| all.get(*at..))
                    .and_then(|rest| rest.iter().find(|home| Dragged::Project((*home).clone()) != *dragged).cloned())
            }
            _ => None,
        };
        let taken = match dragged {
            Dragged::Folder(id) => {
                let Some(at) = spots.iter().position(|spot| matches!(spot, Spot::Folder(f) if f.id == *id)) else {
                    return;
                };
                // A folder never goes into another one.
                if !matches!(target, Target::Between(_)) {
                    return;
                }
                spots.remove(at)
            }
            Dragged::Project(home) => {
                if *target == Target::With(home.clone()) {
                    return;
                }
                spots.retain(|spot| *spot != Spot::Project(home.clone()));
                for spot in &mut spots {
                    if let Spot::Folder(folder) = spot {
                        folder.projects.retain(|project| project != home);
                    }
                }
                Spot::Project(home.clone())
            }
        };
        match (target, dragged) {
            (Target::Between(_), _) => {
                let same = |spot: &Spot| match (&before, spot) {
                    (Some(Spot::Folder(a)), Spot::Folder(b)) => a.id == b.id,
                    (Some(before), spot) => before == spot,
                    (None, _) => false,
                };
                let at = spots.iter().position(same).unwrap_or(spots.len());
                spots.insert(at, taken);
            }
            (Target::Within(id, _), Dragged::Project(home)) => {
                for spot in &mut spots {
                    if let Spot::Folder(folder) = spot
                        && folder.id == *id
                    {
                        let place = beside.as_ref().and_then(|next| folder.projects.iter().position(|p| p == next));
                        folder.projects.insert(place.unwrap_or(folder.projects.len()), home.clone());
                    }
                }
            }
            (Target::With(other), Dragged::Project(home)) => {
                for spot in &mut spots {
                    if *spot == Spot::Project(other.clone()) {
                        let projects = vec![other.clone(), home.clone()];
                        *spot = Spot::Folder(Folder { id, name: String::new(), open: true, projects });
                    }
                }
            }
            (_, Dragged::Folder(_)) => unreachable!("a folder only goes between others"),
        }
        spots.retain(|spot| !matches!(spot, Spot::Folder(folder) if folder.projects.is_empty()));
        self.strip = spots;
    }

    /// Changes the folder `id`.
    pub fn folder(&mut self, id: u64, change: impl FnOnce(&mut Folder)) {
        let mut folders = self.strip.iter_mut().filter_map(|spot| match spot {
            Spot::Folder(folder) => Some(folder),
            Spot::Project(_) => None,
        });
        if let Some(folder) = folders.find(|folder| folder.id == id) {
            change(folder);
        }
    }

    /// Puts the projects of the folder `id` where it stands.
    pub fn ungroup(&mut self, id: u64) {
        let apart = std::mem::take(&mut self.strip).into_iter().flat_map(|spot| match spot {
            Spot::Folder(folder) if folder.id == id => folder.projects.into_iter().map(Spot::Project).collect(),
            other => vec![other],
        });
        self.strip = apart.collect();
    }
}

fn is(spot: &Spot, dragged: &Dragged) -> bool {
    match (spot, dragged) {
        (Spot::Project(home), Dragged::Project(dragged)) => home == dragged,
        (Spot::Folder(folder), Dragged::Folder(id)) => folder.id == *id,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(names: &str) -> Vec<String> {
        names.chars().map(String::from).collect()
    }

    /// The strip in a line: `a(bc)d` has `b` and `c` in a folder.
    fn line(spots: &[Spot]) -> String {
        let one = |spot: &Spot| match spot {
            Spot::Project(home) => home.clone(),
            Spot::Folder(folder) => format!("({})", folder.projects.concat()),
        };
        spots.iter().map(one).collect()
    }

    fn project(name: &str) -> Dragged {
        Dragged::Project(name.into())
    }

    #[test]
    fn a_project_on_another_makes_a_folder_and_leaving_it_takes_it_apart() {
        let (known, mut kept) = (known("abcd"), Kept::default());
        kept.put(&known, &project("d"), &Target::With("b".into()), 1);
        assert_eq!(line(&kept.strip), "a(bd)c");
        kept.put(&known, &project("a"), &Target::Within(1, 1), 2);
        assert_eq!(line(&kept.strip), "(bad)c");
        kept.put(&known, &project("b"), &Target::Within(1, 3), 2);
        assert_eq!(line(&kept.strip), "(adb)c");
        for name in ["a", "d", "b"] {
            kept.put(&known, &project(name), &Target::Between(0), 2);
        }
        assert_eq!(line(&kept.strip), "bdac", "an empty folder goes");
    }

    #[test]
    fn what_is_dragged_lands_where_the_line_was() {
        let known = known("abcd");
        // Every project to every place, against the same done by hand.
        for from in 0..4 {
            for to in 0..=4 {
                let mut kept = Kept::default();
                kept.put(&known, &project(&known[from]), &Target::Between(to), 1);
                let mut wanted: Vec<Option<&String>> = known.iter().map(Some).collect();
                wanted[from] = None;
                wanted.insert(to, Some(&known[from]));
                let wanted: String = wanted.into_iter().flatten().cloned().collect();
                assert_eq!(line(&kept.strip), wanted, "{from} to {to}");
            }
        }
    }

    #[test]
    fn a_folder_moves_as_a_whole_and_never_into_another() {
        let (known, mut kept) = (known("abcd"), Kept::default());
        kept.put(&known, &project("b"), &Target::With("a".into()), 1);
        kept.put(&known, &project("d"), &Target::With("c".into()), 2);
        kept.put(&known, &Dragged::Folder(1), &Target::Between(2), 3);
        assert_eq!(line(&kept.strip), "(cd)(ab)");
        kept.put(&known, &Dragged::Folder(1), &Target::Within(2, 0), 3);
        assert_eq!(line(&kept.strip), "(cd)(ab)");
        kept.ungroup(2);
        assert_eq!(line(&kept.strip), "cd(ab)");
    }

    #[test]
    fn a_project_that_is_missing_for_a_while_keeps_its_place() {
        let mut kept = Kept::default();
        kept.put(&known("abc"), &project("c"), &Target::With("a".into()), 1);
        assert_eq!(line(&kept.shown(&known("cbd"))), "(c)bd");
        kept.put(&known("cbd"), &project("d"), &Target::Between(0), 2);
        assert_eq!(line(&kept.shown(&known("abcd"))), "d(ac)b");
    }

    #[test]
    fn no_project_is_there_twice() {
        let folder = Folder { id: 1, name: String::new(), open: false, projects: known("ab") };
        let strip = vec![Spot::Project("a".into()), Spot::Folder(folder), Spot::Project("b".into())];
        let kept = Kept { strip, ..Kept::default() };
        assert_eq!(line(&kept.spots(&known("abc"))), "a(b)c");
    }
}
