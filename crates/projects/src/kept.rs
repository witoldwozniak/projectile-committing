//! What this part keeps for the next window ([`host::Host::keep`]): how the strip is grouped, what was put away, what was
//! read, and how the window is laid out.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use types::{Decided, Time};

use crate::wrong;

/// The name that it is kept under.
pub const PART: &str = "projects";

/// Two windows change this at once. The window writes only the keys that it changed (`crates/app/src/kept.rs`), so whatever
/// belongs together stands under a key of its own, and nothing is a list whose order means something.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Where each project stands that was moved once, by its folder on the computer. The others come after them.
    pub places: BTreeMap<String, Spot>,
    /// When each project was added that the user added. It is shown from then on, also without a conversation.
    pub added: BTreeMap<String, Time>,
    /// When each project was taken off the list that isn't there now. It counts more than `added`.
    pub removed: BTreeMap<String, Time>,
    /// The names that the user gave to projects. Only the app knows them.
    pub names: BTreeMap<String, String>,
    /// The projects with a picture that the user chose, and what tells it from the one before. The window has the picture.
    pub pictures: BTreeMap<String, String>,
    /// The color of each project, as the number of its tint. It gets one when it first shows and keeps that wherever it
    /// goes, because people find a project by its color.
    pub colors: BTreeMap<String, usize>,
    /// The projects from before colors were kept have theirs: the one that their names always got.
    pub colored: bool,
    /// The folders of the strip, by their ids.
    pub folders: BTreeMap<u64, Named>,
    /// What the user did with a finished thread, by its session.
    pub settled: BTreeMap<String, Settled>,
    /// The main channels whose place a new one takes, by the new one. That one is on its way to the server, and the window
    /// can close before it is there.
    pub succeeds: BTreeMap<String, String>,
    /// Up to when the user has read a thread. The harness keeps it for conversations only.
    pub read: BTreeMap<String, Time>,
    /// When the user last wrote in a thread, by its session. Only its messages say it, and those come once it is opened.
    pub wrote: BTreeMap<String, Time>,
    /// When this was first kept. What ended before that isn't news.
    pub since: Time,
    pub timeline: Looked,
    pub failures: wrong::Seen,
    pub updates: Updates,
    /// What each task gave when the user had their last word about it, by its id: each part by its name.
    pub agreed: BTreeMap<String, BTreeMap<String, String>>,
    /// The tasks that the user started and nobody took up since, by their ids. The window can close before that.
    pub untaken: BTreeSet<String>,
    /// The display is in the center, and the chat on the right.
    pub swapped: bool,
    /// How much of the room the column in the center gets. `None`: as designed.
    pub share: Option<f32>,
    /// How wide the list of the channels is, once the user moved its edge.
    pub channels: Option<f32>,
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

/// What the last look for new versions found. A look a day is enough for all windows, and the harness counts a model as new
/// only once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// When it was.
    pub at: Time,
    pub programs: BTreeMap<String, Program>,
    /// New models, as `provider/id`, by when they were found.
    pub models: BTreeMap<String, Time>,
}

/// The versions of a program. `None`: it isn't installed, or nobody could tell.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Program {
    pub installed: Option<String>,
    pub newest: Option<String>,
}

/// How far the user has looked at the timeline.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looked {
    /// When they were there last.
    pub last: Time,
    /// Where the line stands on this visit.
    pub line: Time,
    /// Where it stood on earlier visits, by when it left there. Those of the last day, because a night can be looked at in
    /// several short visits.
    pub lines: BTreeMap<Time, Time>,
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

/// Where it goes. The neighbors are named and not counted: another window may have changed the strip since this one was
/// drawn. When both are gone, it goes to the end.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// On the strip itself.
    Between { above: Option<Dragged>, below: Option<Dragged> },
    /// Into the folder, between two of its projects.
    Within { folder: u64, above: Option<String>, below: Option<String> },
    /// Together with the project, in a new folder.
    With(String),
}

impl Target {
    /// Before the item at the place `at` of the strip.
    pub fn between(shown: &[Item], at: usize) -> Target {
        let named = |at: usize| shown.get(at).map(Item::named);
        Target::Between { above: at.checked_sub(1).and_then(named), below: named(at) }
    }

    /// Before the project at the place `at` of the folder.
    pub fn within(folder: &Folder, at: usize) -> Target {
        let named = |at: usize| folder.projects.get(at).cloned();
        Target::Within { folder: folder.id, above: at.checked_sub(1).and_then(named), below: named(at) }
    }
}

impl Item {
    pub fn projects(self) -> Vec<String> {
        match self {
            Item::Project(home) => vec![home],
            Item::Folder(folder) => folder.projects,
        }
    }

    fn named(&self) -> Dragged {
        match self {
            Item::Project(home) => Dragged::Project(home.clone()),
            Item::Folder(folder) => Dragged::Folder(folder.id),
        }
    }
}

/// Two places that are closer than this get new numbers, before something between them has none left.
const TIGHT: f64 = 1e-6;

impl Kept {
    /// What the window has to know to list the projects.
    pub fn decided(&self) -> Decided {
        let mut added: Vec<(&Time, &String)> = self.added.iter().map(|(home, at)| (at, home)).collect();
        added.sort_unstable();
        Decided {
            added: added.into_iter().map(|(_, home)| home.clone()).collect(),
            removed: self.removed.keys().cloned().collect(),
            names: self.names.clone().into_iter().collect(),
        }
    }

    /// Takes the project off the list. Where it stands, its name and its color stay for when it is added again.
    pub fn remove(&mut self, known: &[String], home: &str, now: Time) {
        self.settle(known);
        self.removed.insert(home.to_owned(), now);
    }

    /// The project in `old` is in `new` now, with its place, its name and its color. What `new` has already counts.
    pub fn relocate(&mut self, known: &[String], old: &str, new: &str, now: Time) {
        self.settle(known);
        fn goes<T>(all: &mut BTreeMap<String, T>, old: &str, new: &str) {
            if let Some(what) = all.remove(old) {
                all.entry(new.to_owned()).or_insert(what);
            }
        }
        goes(&mut self.places, old, new);
        goes(&mut self.names, old, new);
        goes(&mut self.colors, old, new);
        self.added.remove(old);
        self.removed.remove(new);
        self.added.entry(new.to_owned()).or_insert(now);
    }

    /// An empty name, and its `own`, give it that again.
    pub fn rename(&mut self, home: &str, own: &str, name: &str) {
        match name.trim() {
            name if name.is_empty() || name == own => _ = self.names.remove(home),
            name => _ = self.names.insert(home.to_owned(), name.to_owned()),
        }
    }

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

    /// Where it stands. Everything that is shown was given a place before.
    fn at(&self, what: &Dragged) -> f64 {
        match what {
            Dragged::Project(home) => self.places[home].at,
            Dragged::Folder(id) => self.folders[id].at,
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

    /// Counts the places of the strip anew, or those in a folder, in the order that they have.
    fn renumber(&mut self, known: &[String], folder: Option<u64>) {
        // The order that `shown` gives to equal places.
        let nth = |home: &String| known.iter().position(|one| one == home).unwrap_or(usize::MAX);
        let on = |spot: &Spot| spot.folder.filter(|id| self.folders.contains_key(id));
        let projects = self.places.iter().filter(|(_, spot)| on(spot) == folder);
        let mut all: Vec<(f64, usize, Dragged)> =
            projects.map(|(home, spot)| (spot.at, nth(home), Dragged::Project(home.clone()))).collect();
        if folder.is_none() {
            all.extend(self.folders.iter().map(|(id, named)| (named.at, usize::MAX, Dragged::Folder(*id))));
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (nth, (_, _, what)) in all.into_iter().enumerate() {
            match what {
                Dragged::Project(home) => {
                    self.places.entry(home).and_modify(|spot| spot.at = nth as f64);
                }
                Dragged::Folder(id) => self.folder(id, |folder| folder.at = nth as f64),
            }
        }
    }

    /// The place for `dragged` in the row `all`, between the two that are named. `folder` is where the row is.
    fn free(
        &mut self,
        known: &[String],
        folder: Option<u64>,
        all: &[Dragged],
        dragged: &Dragged,
        (above, below): (Option<&Dragged>, Option<&Dragged>),
    ) -> f64 {
        let find = |one: Option<&Dragged>| one.and_then(|one| all.iter().position(|known| known == one));
        let other = |one: Option<&Dragged>| find(one.filter(|one| *one != dragged));
        // Beside itself it stays where it is.
        let own = find([above, below].into_iter().flatten().find(|one| *one == dragged));
        let place = other(above).map(|at| at + 1).or_else(|| other(below)).or(own).unwrap_or(all.len());
        // What is dragged leaves its own place, so it doesn't count as a neighbor.
        let before = all[..place].iter().rfind(|one| *one != dragged);
        let after = all[place..].iter().find(|one| *one != dragged);
        if let (Some(before), Some(after)) = (before, after)
            && self.at(after) - self.at(before) < TIGHT
        {
            self.renumber(known, folder);
        }
        match (before.map(|one| self.at(one)), after.map(|one| self.at(one))) {
            (Some(before), Some(after)) => f64::midpoint(before, after),
            (Some(before), None) => before + 1.0,
            (None, Some(after)) => after - 1.0,
            (None, None) => 0.0,
        }
    }

    /// Puts `dragged` at `target`. `id` names a folder that is made.
    pub fn put(&mut self, known: &[String], dragged: &Dragged, target: &Target, id: u64) {
        self.settle(known);
        let shown = self.shown(known);
        let folder_with = |fits: &dyn Fn(&Folder) -> bool| {
            shown.iter().find_map(|item| match item {
                Item::Folder(folder) if fits(folder) => Some(folder),
                _ => None,
            })
        };
        let named = |home: &Option<String>| home.clone().map(Dragged::Project);
        match (target, dragged) {
            // A folder never goes into another one, and nothing onto itself.
            (Target::Within { .. } | Target::With(_), Dragged::Folder(_)) => {}
            (Target::With(other), Dragged::Project(home)) if other == home => {}
            (Target::With(other), Dragged::Project(home)) => {
                if let Some(folder) = folder_with(&|folder| folder.projects.contains(other)) {
                    // Somebody put it into a folder meanwhile.
                    let target = Target::Within { folder: folder.id, above: Some(other.clone()), below: None };
                    return self.put(known, dragged, &target, id);
                }
                if !shown.contains(&Item::Project(other.clone())) {
                    return self.put(known, dragged, &Target::Between { above: None, below: None }, id);
                }
                let at = self.places[other].at;
                self.folders.insert(id, Named { name: String::new(), open: true, at });
                self.places.insert(other.clone(), Spot { folder: Some(id), at: 0.0 });
                self.places.insert(home.clone(), Spot { folder: Some(id), at: 1.0 });
            }
            (Target::Within { folder, above, below }, Dragged::Project(home)) => {
                let (above, below) = (named(above), named(below));
                let Some(folder) = folder_with(&|known| known.id == *folder) else {
                    // Somebody took it apart, so its projects stand on the strip.
                    return self.put(known, dragged, &Target::Between { above, below }, id);
                };
                let all: Vec<Dragged> = folder.projects.iter().cloned().map(Dragged::Project).collect();
                let folder = Some(folder.id);
                let at = self.free(known, folder, &all, dragged, (above.as_ref(), below.as_ref()));
                self.places.insert(home.clone(), Spot { folder, at });
            }
            (Target::Between { above, below }, _) => {
                let all: Vec<Dragged> = shown.iter().map(Item::named).collect();
                let at = self.free(known, None, &all, dragged, (above.as_ref(), below.as_ref()));
                match dragged {
                    Dragged::Project(home) => _ = self.places.insert(home.clone(), Spot { folder: None, at }),
                    Dragged::Folder(id) => self.folder(*id, |folder| folder.at = at),
                }
            }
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
        let Some(place) = shown.iter().position(|item| item.named() == Dragged::Folder(id)) else { return };
        let next = shown.get(place + 1).map(Item::named);
        if next.as_ref().is_some_and(|next| self.at(next) - self.folders[&id].at < TIGHT) {
            self.renumber(known, None);
        }
        let Some(folder) = self.folders.remove(&id) else { return };
        let after = next.map_or(folder.at + 1.0, |next| self.at(&next));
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

/// `after` with what stands in `file` and this version can't know: it is neither in `known`, which is `file` as this version
/// understands it, nor gone with what it belonged to. So a newer version finds what it kept.
pub fn with_unknown(file: &Value, known: &Value, after: &mut Value) {
    let (Value::Object(file), Value::Object(known), Value::Object(after)) = (file, known, after) else { return };
    for (key, value) in file {
        match (known.get(key), after.get_mut(key)) {
            (Some(known), Some(after)) => with_unknown(value, known, after),
            (None, None) => _ = after.insert(key.clone(), value.clone()),
            _ => {}
        }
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

    fn between(kept: &Kept, known: &[String], at: usize) -> Target {
        let mut kept = kept.clone();
        kept.settle(known);
        Target::between(&kept.shown(known), at)
    }

    fn within(kept: &Kept, known: &[String], id: u64, at: usize) -> Target {
        let shown = kept.shown(known);
        let folder = shown.iter().find_map(|item| match item {
            Item::Folder(folder) if folder.id == id => Some(folder),
            _ => None,
        });
        Target::within(folder.expect("the folder is there"), at)
    }

    fn project(name: &str) -> Dragged {
        Dragged::Project(name.into())
    }

    #[test]
    fn a_project_on_another_makes_a_folder_and_leaving_it_takes_it_apart() {
        let (known, mut kept) = (known("abcd"), Kept::default());
        kept.put(&known, &project("d"), &Target::With("b".into()), 1);
        assert_eq!(line(&kept, &known), "a(bd)c");
        let target = within(&kept, &known, 1, 1);
        kept.put(&known, &project("a"), &target, 2);
        assert_eq!(line(&kept, &known), "(bad)c");
        let target = within(&kept, &known, 1, 3);
        kept.put(&known, &project("b"), &target, 2);
        assert_eq!(line(&kept, &known), "(adb)c");
        for name in ["a", "d", "b"] {
            let target = between(&kept, &known, 0);
            kept.put(&known, &project(name), &target, 2);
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
                    let target = between(&kept, &known, to);
                    kept.put(&known, &project(&order[from]), &target, 1);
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
        let target = between(&kept, &known, 2);
        kept.put(&known, &Dragged::Folder(1), &target, 3);
        assert_eq!(line(&kept, &known), "(cd)(ab)");
        let target = within(&kept, &known, 2, 0);
        kept.put(&known, &Dragged::Folder(1), &target, 3);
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
        let target = between(&kept, &some, 0);
        kept.put(&some, &project("d"), &target, 2);
        assert_eq!(line(&kept, &known("abcd")), "d(ac)b");
        // A folder whose projects are all missing is there again with them.
        let target = between(&kept, &known("bd"), 0);
        kept.put(&known("bd"), &project("b"), &target, 3);
        assert_eq!(line(&kept, &known("abcd")), "bd(ac)");
    }

    #[test]
    fn a_folder_that_another_window_took_apart_leaves_its_projects() {
        let places = [("a", None, 1.0), ("b", Some(7), 0.0)];
        let places = places.map(|(home, folder, at)| (home.to_owned(), Spot { folder, at })).into();
        let kept = Kept { places, ..Kept::default() };
        assert_eq!(line(&kept, &known("abc")), "bac");
    }

    #[test]
    fn a_place_holds_in_a_strip_that_another_window_changed() {
        let known = known("abcde");
        let mut grouped = Kept::default();
        grouped.put(&known, &project("c"), &Target::With("b".into()), 1);
        assert_eq!(line(&grouped, &known), "a(bc)de");
        let mut plain = Kept::default();
        plain.settle(&known);
        // What each window can name in its own strip, done in the other's.
        let targets = |kept: &Kept| {
            let shown = kept.shown(&known);
            let mut all: Vec<Target> = (0..=shown.len()).map(|at| Target::between(&shown, at)).collect();
            all.extend(known.iter().map(|home| Target::With(home.clone())));
            for item in &shown {
                if let Item::Folder(folder) = item {
                    all.extend((0..=folder.projects.len()).map(|at| Target::within(folder, at)));
                }
            }
            all
        };
        for (from, to) in [(&grouped, &plain), (&plain, &grouped), (&grouped, &Kept::default())] {
            for target in targets(from) {
                for what in known.iter().map(|home| Dragged::Project(home.clone())).chain([Dragged::Folder(1)]) {
                    let mut kept = to.clone();
                    kept.put(&known, &what, &target, 9);
                    let mut there: Vec<char> = line(&kept, &known).chars().filter(|c| c.is_alphabetic()).collect();
                    there.sort_unstable();
                    assert_eq!(there.iter().collect::<String>(), "abcde", "{what:?} to {target:?}");
                }
            }
        }
        // It lands beside the neighbor that is still there, and at the end when both are gone from the strip.
        let mut kept = grouped.clone();
        kept.put(&known, &project("a"), &between(&plain, &known, 4), 9);
        assert_eq!(line(&kept, &known), "(bc)dae", "between d and e");
        let mut kept = grouped.clone();
        kept.put(&known, &project("a"), &between(&plain, &known, 2), 9);
        assert_eq!(line(&kept, &known), "(bc)dea", "between b and c, which are in a folder now");
        let mut kept = plain.clone();
        kept.put(&known, &project("e"), &within(&grouped, &known, 1, 1), 9);
        assert_eq!(line(&kept, &known), "abecd", "the folder is gone, and b stands on the strip");
        let mut kept = grouped.clone();
        kept.put(&known, &project("e"), &Target::With("b".into()), 9);
        assert_eq!(line(&kept, &known), "a(bec)d", "b is in a folder already");
    }

    #[test]
    fn the_same_gap_never_gets_too_small() {
        let known = known("abcd");
        let mut kept = Kept::default();
        for step in 0..300 {
            // The last one goes between the first two, again and again.
            let shown = kept.shown(&known);
            let Item::Project(last) = shown[3].clone() else { panic!("there is no folder") };
            let mut wanted: Vec<String> = line(&kept, &known).chars().map(String::from).collect();
            wanted.pop();
            wanted.insert(1, last.clone());
            let target = between(&kept, &known, 1);
            kept.put(&known, &project(&last), &target, 1);
            assert_eq!(line(&kept, &known), wanted.concat(), "step {step}");
        }
        let mut kept = Kept::default();
        kept.put(&known, &project("b"), &Target::With("a".into()), 1);
        kept.put(&known, &project("c"), &within(&kept.clone(), &known, 1, 1), 1);
        kept.put(&known, &project("d"), &within(&kept.clone(), &known, 1, 1), 1);
        for step in 0..300 {
            let mut wanted: Vec<char> = line(&kept, &known).chars().collect();
            let last = wanted.remove(4);
            wanted.insert(2, last);
            let target = within(&kept, &known, 1, 1);
            kept.put(&known, &project(&last.to_string()), &target, 1);
            assert_eq!(line(&kept, &known), wanted.iter().collect::<String>(), "in a folder, step {step}");
        }
    }

    #[test]
    fn what_a_newer_version_kept_stays() {
        let file = serde_json::json!({
            "places": { "a": { "at": 1.0, "tint": 3 }, "b": { "at": 2.0, "tint": 4 } },
            "later": { "x": [1] },
            "swapped": true
        });
        let mut kept: Kept = serde_json::from_value(file.clone()).unwrap();
        let known = serde_json::to_value(&kept).unwrap();
        kept.places.remove("b");
        kept.swapped = false;
        let mut after = serde_json::to_value(&kept).unwrap();
        with_unknown(&file, &known, &mut after);
        assert_eq!((&after["later"], &after["swapped"]), (&file["later"], &false.into()));
        assert_eq!(after["places"], serde_json::json!({ "a": { "at": 1.0, "tint": 3 } }), "what goes, goes whole");
    }
}
