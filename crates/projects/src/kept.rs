//! What this part keeps for the next window ([`host::Host::keep`]): how the strip is grouped, what was put away, what was
//! read, and how the window is laid out.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use types::Time;

/// The name that it is kept under.
pub const PART: &str = "projects";

/// Two windows change this at once. The window writes only the keys that it changed (`crates/app/src/kept.rs`), so whatever
/// belongs together stands under a key of its own, and nothing is a list whose order means something.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Where each project stands that was moved once, by its folder on the computer. The others come after them.
    pub places: BTreeMap<String, Spot>,
    /// The folders of the strip, by their ids.
    pub folders: BTreeMap<u64, Named>,
    /// What the user did with a finished thread, by its session.
    pub settled: BTreeMap<String, Settled>,
    /// Up to when the user has read a thread. The harness keeps it for conversations only.
    pub read: BTreeMap<String, Time>,
    /// When this was first kept. What ended before that isn't news.
    pub since: Time,
    pub timeline: Looked,
    /// The display is in the center, and the chat on the right.
    pub swapped: bool,
    /// How much of the room the column in the center gets. `None`: as designed.
    pub share: Option<f32>,
    /// Sections of the channels that are folded or unfolded, against how they start.
    pub turned: BTreeSet<String>,
}

/// Where a project stands.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// The folder that it is in. One that is gone counts as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<u64>,
    /// Its place among its neighbors, the smallest first. One that moves between two others gets a number between theirs.
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub open: bool,
    pub at: f64,
}

/// How far the user has looked at the timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looked {
    /// When they were there last.
    pub last: Time,
    /// Where the line stands on this visit.
    pub line: Time,
    /// Where it stood on the visit before, and when it left there.
    pub before: Option<(Time, Time)>,
}

/// A place of the strip as it is shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// By the project's folder on the computer.
    Project(String),
    Folder(Folder),
}

/// Projects that the user put together.
#[derive(Clone, Debug, PartialEq)]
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
    /// The strip, from top to bottom, with each project in `known` once.
    pub fn shown(&self, known: &[String]) -> Vec<Item> {
        // Those that never moved come last, in the order that they have.
        let place = |home: &String| self.places.get(home).copied().unwrap_or(Spot { folder: None, at: f64::MAX });
        let mut inside: BTreeMap<u64, Vec<(f64, &String)>> = BTreeMap::new();
        let mut all: Vec<(f64, Item)> = Vec::new();
        for home in known {
            let Spot { folder, at } = place(home);
            match folder.filter(|id| self.folders.contains_key(id)) {
                Some(id) => inside.entry(id).or_default().push((at, home)),
                None => all.push((at, Item::Project(home.clone()))),
            }
        }
        for (id, mut projects) in inside {
            projects.sort_by(|a, b| a.0.total_cmp(&b.0));
            let projects = projects.into_iter().map(|(_, home)| home.clone()).collect();
            let Named { name, open, at } = self.folders[&id].clone();
            all.push((at, Item::Folder(Folder { id, name, open, projects })));
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|(_, item)| item).collect()
    }

    /// Where the item stands. All of them were given a place before.
    fn at(&self, item: &Item) -> f64 {
        match item {
            Item::Project(home) => self.places[home].at,
            Item::Folder(folder) => self.folders[&folder.id].at,
        }
    }

    /// Gives a place to each project that never moved, so that something can stand between them.
    fn settle(&mut self, known: &[String]) {
        let ats = self.places.values().filter(|spot| spot.folder.is_none()).map(|spot| spot.at);
        let mut next = ats.chain(self.folders.values().map(|folder| folder.at)).fold(0.0, f64::max) + 1.0;
        for item in self.shown(known) {
            if let Item::Project(home) = item
                && !self.places.contains_key(&home)
            {
                self.places.insert(home, Spot { folder: None, at: next });
                next += 1.0;
            }
        }
    }

    /// Puts `dragged` at `target`, which counts the places of [`Self::shown`]. `id` names a folder that is made.
    pub fn put(&mut self, known: &[String], dragged: &Dragged, target: &Target, id: u64) {
        self.settle(known);
        let shown = self.shown(known);
        match (target, dragged) {
            (Target::Between(place), _) => {
                let ats: Vec<f64> = shown.iter().map(|item| self.at(item)).collect();
                // What is dragged leaves its own place, so it doesn't count as a neighbor.
                let own = shown.iter().position(|item| is(item, dragged));
                let before = (0..*place).rev().find(|at| Some(*at) != own).map(|at| ats[at]);
                let after = (*place..shown.len()).find(|at| Some(*at) != own).map(|at| ats[at]);
                let at = between(before, after);
                match dragged {
                    Dragged::Project(home) => _ = self.places.insert(home.clone(), Spot { folder: None, at }),
                    Dragged::Folder(id) => self.folder(*id, |folder| folder.at = at),
                }
            }
            (Target::Within(id, place), Dragged::Project(home)) => {
                let projects = shown.into_iter().find_map(|item| match item {
                    Item::Folder(folder) if folder.id == *id => Some(folder.projects),
                    _ => None,
                });
                let Some(projects) = projects else { return };
                let at = |other: &String| self.places[other].at;
                let before = projects.iter().take(*place).rfind(|other| *other != home).map(at);
                let after = projects.iter().skip(*place).find(|other| *other != home).map(at);
                self.places.insert(home.clone(), Spot { folder: Some(*id), at: between(before, after) });
            }
            (Target::With(other), Dragged::Project(home)) if other != home => {
                let at = self.places[other].at;
                self.folders.insert(id, Named { name: String::new(), open: true, at });
                self.places.insert(other.clone(), Spot { folder: Some(id), at: 0.0 });
                self.places.insert(home.clone(), Spot { folder: Some(id), at: 1.0 });
            }
            // A folder never goes into another one, and nothing onto itself.
            (Target::Within(..) | Target::With(_), _) => {}
        }
        // An empty folder goes, but not one whose projects are only missing right now.
        let places = &self.places;
        self.folders.retain(|id, _| places.values().any(|spot| spot.folder == Some(*id)));
    }

    /// Changes the folder `id`.
    pub fn folder(&mut self, id: u64, change: impl FnOnce(&mut Named)) {
        if let Some(folder) = self.folders.get_mut(&id) {
            change(folder);
        }
    }

    /// Puts the projects of the folder `id` where it stands.
    pub fn ungroup(&mut self, known: &[String], id: u64) {
        self.settle(known);
        let shown = self.shown(known);
        let Some(place) = shown.iter().position(|item| is(item, &Dragged::Folder(id))) else { return };
        let Some(folder) = self.folders.remove(&id) else { return };
        let after = shown.get(place + 1).map_or(folder.at + 1.0, |item| self.at(item));
        let mut inside: Vec<(f64, String)> = self
            .places
            .iter()
            .filter(|(_, spot)| spot.folder == Some(id))
            .map(|(home, spot)| (spot.at, home.clone()))
            .collect();
        inside.sort_by(|a, b| a.0.total_cmp(&b.0));
        let step = (after - folder.at) / (inside.len() + 1) as f64;
        for (nth, (_, home)) in inside.into_iter().enumerate() {
            self.places.insert(home, Spot { folder: None, at: folder.at + step * nth as f64 });
        }
    }
}

fn between(before: Option<f64>, after: Option<f64>) -> f64 {
    match (before, after) {
        (Some(before), Some(after)) => f64::midpoint(before, after),
        (Some(before), None) => before + 1.0,
        (None, Some(after)) => after - 1.0,
        (None, None) => 0.0,
    }
}

fn is(item: &Item, dragged: &Dragged) -> bool {
    match (item, dragged) {
        (Item::Project(home), Dragged::Project(dragged)) => home == dragged,
        (Item::Folder(folder), Dragged::Folder(id)) => folder.id == *id,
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
    fn line(kept: &Kept, known: &[String]) -> String {
        let one = |item: &Item| match item {
            Item::Project(home) => home.clone(),
            Item::Folder(folder) => format!("({})", folder.projects.concat()),
        };
        kept.shown(known).iter().map(one).collect()
    }

    fn project(name: &str) -> Dragged {
        Dragged::Project(name.into())
    }

    #[test]
    fn a_project_on_another_makes_a_folder_and_leaving_it_takes_it_apart() {
        let (known, mut kept) = (known("abcd"), Kept::default());
        kept.put(&known, &project("d"), &Target::With("b".into()), 1);
        assert_eq!(line(&kept, &known), "a(bd)c");
        kept.put(&known, &project("a"), &Target::Within(1, 1), 2);
        assert_eq!(line(&kept, &known), "(bad)c");
        kept.put(&known, &project("b"), &Target::Within(1, 3), 2);
        assert_eq!(line(&kept, &known), "(adb)c");
        for name in ["a", "d", "b"] {
            kept.put(&known, &project(name), &Target::Between(0), 2);
        }
        assert_eq!(line(&kept, &known), "bdac");
        assert!(kept.folders.is_empty(), "an empty folder goes");
    }

    #[test]
    fn what_is_dragged_lands_where_the_line_was() {
        let known = known("abcd");
        // Every project to every place, against the same done by hand, and again from what that led to.
        for from in 0..4 {
            for to in 0..=4 {
                let mut kept = Kept::default();
                let mut order = known.clone();
                for _ in 0..3 {
                    kept.put(&known, &project(&order[from]), &Target::Between(to), 1);
                    let mut wanted: Vec<Option<&String>> = order.iter().map(Some).collect();
                    wanted[from] = None;
                    wanted.insert(to, Some(&order[from]));
                    order = wanted.into_iter().flatten().cloned().collect();
                    assert_eq!(line(&kept, &known), order.concat(), "{from} to {to}");
                }
            }
        }
    }

    #[test]
    fn a_folder_moves_as_a_whole_and_never_into_another() {
        let (known, mut kept) = (known("abcd"), Kept::default());
        kept.put(&known, &project("b"), &Target::With("a".into()), 1);
        kept.put(&known, &project("d"), &Target::With("c".into()), 2);
        kept.put(&known, &Dragged::Folder(1), &Target::Between(2), 3);
        assert_eq!(line(&kept, &known), "(cd)(ab)");
        kept.put(&known, &Dragged::Folder(1), &Target::Within(2, 0), 3);
        assert_eq!(line(&kept, &known), "(cd)(ab)");
        kept.ungroup(&known, 2);
        assert_eq!(line(&kept, &known), "cd(ab)");
    }

    #[test]
    fn a_project_that_is_missing_for_a_while_keeps_its_place() {
        let (all, some) = (known("abc"), known("cbd"));
        let mut kept = Kept::default();
        kept.put(&all, &project("c"), &Target::With("a".into()), 1);
        assert_eq!(line(&kept, &some), "(c)bd");
        kept.put(&some, &project("d"), &Target::Between(0), 2);
        assert_eq!(line(&kept, &known("abcd")), "d(ac)b");
        // A folder whose projects are all missing is there again with them.
        kept.put(&known("bd"), &project("b"), &Target::Between(0), 3);
        assert_eq!(line(&kept, &known("abcd")), "bd(ac)");
    }

    #[test]
    fn a_folder_that_another_window_took_apart_leaves_its_projects() {
        let places = [("a", None, 1.0), ("b", Some(7), 0.0)];
        let places = places.map(|(home, folder, at)| (home.to_owned(), Spot { folder, at })).into();
        let kept = Kept { places, ..Kept::default() };
        assert_eq!(line(&kept, &known("abc")), "bac");
    }
}
