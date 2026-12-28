//! What the window keeps for the next time, in two files of its folder: the settings, and what the parts keep for
//! themselves. Two windows can be open at once: each writes only what it changed into what the other wrote, so for each
//! setting the last change counts.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use types::Settings;

/// Its example is `format/settings.json`. The program that delivers to agents reads it too.
const SETTINGS: &str = "settings.json";
/// What each part keeps, by the part's name.
const PARTS: &str = "window.json";
/// Whoever holds it may read a file and write it again. It is empty.
const LOCK: &str = ".lock";

pub struct Kept {
    folder: PathBuf,
    settings: Settings,
    /// What this window's parts read or kept last. The file can hold what another window kept since.
    parts: Map<String, Value>,
    /// What to tell the user about the files once the window is open.
    pub problem: Option<String>,
}

/// `~/.config/projectile-committing`, or where `XDG_CONFIG_HOME` puts it.
pub fn folder() -> Result<PathBuf, String> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let config = set("XDG_CONFIG_HOME").filter(|folder| folder.is_absolute());
    let config = config.or_else(|| set("HOME").map(|home| home.join(".config")));
    Ok(config.ok_or("HOME isn't set, so there is no place for the settings.")?.join("projectile-committing"))
}

impl Kept {
    /// Reads what is in `folder`. A file that isn't there yet is empty. One that can't be read is an error, because the
    /// next change would overwrite it. A setting whose value this version doesn't know has the value it starts with, and
    /// stays in the file as it is.
    pub fn read(folder: PathBuf) -> Result<Kept, String> {
        Kept::read_and(folder, only_ours)
    }

    /// `close` is what keeps a file from others.
    fn read_and(folder: PathBuf, close: fn(&Path) -> io::Result<()>) -> Result<Kept, String> {
        let mut problems = Vec::new();
        // An earlier version may have let others read them. A file of somebody else can't be changed, but still be read.
        for file in [SETTINGS, PARTS].map(|name| folder.join(name)) {
            if let Err(problem) = close(&file)
                && problem.kind() != ErrorKind::NotFound
            {
                problems.push(format!("Others may be able to read {}: {problem}.", file.display()));
            }
        }
        let (settings, unknown) = settings_of(read(&folder.join(SETTINGS))?.unwrap_or_default());
        let parts = read(&folder.join(PARTS))?.unwrap_or_default();
        if !unknown.is_empty() {
            problems.push(format!(
                "{} has values that this version doesn't know, and uses its own for them: {}.",
                folder.join(SETTINGS).display(),
                unknown.join(", ")
            ));
        }
        let problem = (!problems.is_empty()).then(|| problems.join(" "));
        Ok(Kept { folder, settings, parts, problem })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Takes the settings over, also when they can't be written: then they hold until the window closes. What another
    /// window changed since comes along.
    pub fn change_settings(&mut self, settings: Settings) -> Result<(), String> {
        let before = std::mem::replace(&mut self.settings, settings);
        let value = |settings: &Settings| serde_json::to_value(settings).expect("all keys are text");
        let merged = change(&self.folder, SETTINGS, &value(&before), &value(&self.settings))?;
        let Value::Object(merged) = merged else { unreachable!("what is written holds the settings by their names") };
        (self.settings, _) = settings_of(merged);
        Ok(())
    }

    pub fn part(&self, part: &str) -> Option<&Value> {
        self.parts.get(part)
    }

    /// Keeps `what` for `part`. What another window changed since stays: objects are merged key by key, all the way down,
    /// and lists entry by entry. So whatever has to stay whole, such as a text with its attachments, must be one value,
    /// a text for example. Otherwise it can end up with one half from each window.
    ///
    /// A key that was there before and isn't in `what` is removed. A part that reads only the keys it knows has to add the
    /// others again, so that a newer version finds them (`projects::kept::with_unknown`).
    ///
    /// Costs a read and a write of the file, whatever the other parts keep, and nothing when `what` is the same as before.
    pub fn keep(&mut self, part: &str, what: Value) -> Result<(), String> {
        let before = self.parts.insert(part.to_owned(), what);
        let after = &self.parts[part];
        if before.as_ref() == Some(after) {
            return Ok(());
        }
        // Only this part, so that nothing is said about the others.
        let only = |value: Option<&Value>| {
            Value::Object(value.map(|value| (part.to_owned(), value.clone())).into_iter().collect())
        };
        change(&self.folder, PARTS, &only(before.as_ref()), &only(Some(after))).map(|_| ())
    }

    /// Reads again what `part` keeps, with what another window kept since. The next [`Self::keep`] starts from that.
    pub fn again(&mut self, part: &str) -> Result<Option<Value>, String> {
        let mut parts: Map<String, Value> = read(&self.folder.join(PARTS))?.unwrap_or_default();
        let found = parts.remove(part);
        if let Some(found) = &found {
            self.parts.insert(part.to_owned(), found.clone());
        }
        Ok(found)
    }

    /// Changes what `part` keeps in one step: `change` gets what the file holds now, and no other window reads or writes
    /// between that and the end. So what it takes out is this window's alone, such as the drafts of a window that is gone.
    /// When the file can't be written, nothing was taken, and what `change` returned is dropped.
    ///
    /// This window's own copy ([`Self::part`]) gets the same change, and nothing else that others wrote.
    #[allow(dead_code, reason = "the text box starts to use it for its drafts")]
    pub fn take<T>(&mut self, part: &str, change: impl FnOnce(&mut Map<String, Value>) -> T) -> Result<T, String> {
        let (before, after, taken) = in_one_step(&self.folder, PARTS, |file| {
            let mut parts = object(file, PARTS)?;
            let before = parts.remove(part).unwrap_or_else(|| Value::Object(Map::new()));
            let mut entries = object(before.clone(), part)?;
            let taken = change(&mut entries);
            let after = Value::Object(entries);
            parts.insert(part.to_owned(), after.clone());
            Ok((Value::Object(parts), (before, after, taken)))
        })?;
        let own = self.parts.remove(part).unwrap_or_else(|| Value::Object(Map::new()));
        self.parts.insert(part.to_owned(), merge(&before, &after, own));
        Ok(taken)
    }
}

fn object(value: Value, name: &str) -> Result<Map<String, Value>, String> {
    match value {
        Value::Object(entries) => Ok(entries),
        other => Err(format!("\"{name}\" should hold entries by their names, and holds this: {other}")),
    }
}

/// The settings in `file`, and the names of those whose value can't be understood.
fn settings_of(file: Map<String, Value>) -> (Settings, Vec<String>) {
    let mut unknown = Vec::new();
    let mut known = Map::new();
    for (name, value) in file {
        let alone = Value::Object([(name.clone(), value.clone())].into_iter().collect());
        match serde_json::from_value::<Settings>(alone) {
            Ok(_) => _ = known.insert(name, value),
            Err(_) => unknown.push(format!("\"{name}\": {value}")),
        }
    }
    let settings = serde_json::from_value(Value::Object(known)).expect("each of them can be read alone");
    (settings, unknown)
}

/// Makes the change from `before` to `after` in the file `name`, and returns what it holds then.
fn change(folder: &Path, name: &str, before: &Value, after: &Value) -> Result<Value, String> {
    in_one_step(folder, name, |theirs| {
        let merged = merge(before, after, theirs);
        Ok((merged.clone(), merged))
    })
}

/// Reads the file `name`, writes what `change` makes of it, and returns the other thing that it gives. Other windows wait
/// that long.
fn in_one_step<T>(
    folder: &Path,
    name: &str,
    change: impl FnOnce(Value) -> Result<(Value, T), String>,
) -> Result<T, String> {
    let file = folder.join(name);
    let lock = fs::create_dir_all(folder).and_then(|()| File::create(folder.join(LOCK)));
    // The system lets go of it when it is closed, at the end of this function or with the program.
    let lock = lock.and_then(|lock| lock.lock().map(|()| lock));
    let _lock = lock.map_err(|problem| format!("{} can't be written: {problem}", file.display()))?;
    let old: Value = read(&file)?.unwrap_or_else(|| Value::Object(Map::new()));
    let (new, given) = change(old.clone())?;
    if new != old {
        write(folder, name, &new)?;
    }
    Ok(given)
}

/// `theirs` with the change from `before` to `after` made to it. An object changes key by key. A list loses and gets single
/// entries, which are compared as a whole, and keeps an order that only this side changed. Everything else is replaced.
fn merge(before: &Value, after: &Value, theirs: Value) -> Value {
    if before == after {
        return theirs;
    }
    if *before == theirs {
        return after.clone();
    }
    // Whoever knew of nothing took nothing out.
    let nothing = match after {
        Value::Object(_) => Value::Object(Map::new()),
        _ => Value::Array(Vec::new()),
    };
    let before = if before.is_null() && (after.is_object() || after.is_array()) { &nothing } else { before };
    match (before, after, theirs) {
        (Value::Object(before), Value::Object(after), Value::Object(mut theirs)) => {
            for key in before.keys().filter(|key| !after.contains_key(*key)) {
                theirs.remove(key);
            }
            for (key, after) in after {
                let old = before.get(key).unwrap_or(&Value::Null);
                if old == after {
                    continue;
                }
                let merged = match theirs.remove(key) {
                    Some(theirs) => merge(old, after, theirs),
                    None => after.clone(),
                };
                theirs.insert(key.clone(), merged);
            }
            Value::Object(theirs)
        }
        (Value::Array(before), Value::Array(after), Value::Array(mut theirs)) => {
            theirs.retain(|one| after.contains(one) || !before.contains(one));
            // Both may have added the same.
            let new: Vec<Value> =
                after.iter().filter(|one| !before.contains(one) && !theirs.contains(one)).cloned().collect();
            theirs.extend(new);
            if before.iter().filter(|one| after.contains(one)).ne(after.iter().filter(|one| before.contains(one))) {
                let place = |one: &Value| after.iter().position(|known| known == one).unwrap_or(usize::MAX);
                theirs.sort_by_key(place);
            }
            Value::Array(theirs)
        }
        _ => after.clone(),
    }
}

fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, String> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(problem) if problem.kind() == ErrorKind::NotFound => return Ok(None),
        Err(problem) => return Err(format!("{} can't be read: {problem}", file.display())),
    };
    let what = serde_json::from_str(&text);
    what.map(Some).map_err(|problem| format!("{} has a mistake in it: {problem}", file.display()))
}

/// Lets nobody but the user read `file`: it can hold everything that they type.
fn only_ours(file: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut rights = fs::metadata(file)?.permissions();
        if rights.mode() & 0o777 != 0o600 {
            rights.set_mode(0o600);
            fs::set_permissions(file, rights)?;
        }
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

/// A new file that nobody else can read, from its first moment on.
fn create(file: &Path) -> io::Result<File> {
    match fs::remove_file(file) {
        Err(problem) if problem.kind() != ErrorKind::NotFound => return Err(problem),
        _ => {}
    }
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)
}

/// Writes beside the old file first, so that a crash leaves either the old one or the new one.
fn write(folder: &Path, name: &str, what: &impl Serialize) -> Result<(), String> {
    let (file, new) = (folder.join(name), folder.join(format!("{name}.{}.new", std::process::id())));
    let text = serde_json::to_string_pretty(what).expect("all keys are text") + "\n";
    let written = fs::create_dir_all(folder)
        .and_then(|()| create(&new))
        .and_then(|mut to| to.write_all(text.as_bytes()).and_then(|()| to.sync_all()))
        .and_then(|()| fs::rename(&new, &file));
    written.map_err(|problem| format!("{} can't be written: {problem}", file.display()))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder that no other test has. It isn't there yet.
    pub fn nowhere() -> PathBuf {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("projectile-committing-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        fs::remove_dir_all(&folder).ok();
        folder
    }

    #[test]
    fn what_is_kept_is_there_in_the_next_window() {
        let folder = nowhere();
        let mut kept = Kept::read(folder.clone()).unwrap();
        assert_eq!((kept.settings(), kept.part("projects")), (&Settings::default(), None));
        let silent = Settings { sounds: false, ..Settings::default() };
        kept.change_settings(silent.clone()).unwrap();
        kept.keep("projects", json!({ "groups": [["a", "b"]] })).unwrap();
        kept.keep("text-box", json!("a draft")).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        assert_eq!(next.settings(), &silent);
        assert_eq!(next.part("projects"), Some(&json!({ "groups": [["a", "b"]] })));
        assert_eq!(next.part("text-box"), Some(&json!("a draft")));
        let mut files: Vec<_> = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name()).collect();
        files.sort();
        assert_eq!(files, [LOCK, SETTINGS, PARTS], "nothing half written stays behind");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn two_windows_keep_what_the_other_changed() {
        let folder = nowhere();
        let mut one = Kept::read(folder.clone()).unwrap();
        let mut two = Kept::read(folder.clone()).unwrap();
        let change = |window: &mut Kept, change: fn(&mut Settings)| {
            let mut settings = window.settings().clone();
            change(&mut settings);
            window.change_settings(settings).unwrap();
        };
        change(&mut one, |settings| settings.sounds = false);
        change(&mut two, |settings| settings.less_motion = true);
        assert!(!two.settings().sounds, "it learns of the other's change");
        change(&mut one, |settings| _ = settings.muted.insert("/a".into()));
        change(&mut two, |settings| _ = settings.muted.insert("/b".into()));
        change(&mut one, |settings| _ = settings.muted.remove("/a"));
        // For the same setting the last change counts.
        change(&mut one, |settings| settings.colors = types::Colors::Lighter);
        let reset = |id: &str| types::BankedReset { id: id.into(), until: 7 };
        // Two resets that are lost on the same day, and a favorite from each window.
        for (window, id) in [(&mut one, "a"), (&mut two, "b")] {
            let mut settings = window.settings().clone();
            settings.resets.entry("p".into()).or_default().push(reset(id));
            settings.favorites.push(types::ModelChoice { provider: "p".into(), id: id.into(), effort: None });
            window.change_settings(settings).unwrap();
        }
        change(&mut two, |settings| settings.sounds = true);
        one.keep("projects", json!({ "swapped": true, "strip": ["a"] })).unwrap();
        two.keep("text-box", json!("a draft")).unwrap();
        two.keep("projects", json!({ "looked": 5 })).unwrap();
        // What the first one never heard of isn't gone when it keeps something else.
        one.keep("projects", json!({ "swapped": false, "strip": ["a"] })).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        let muted = ["/b".to_owned()].into();
        let colors = types::Colors::Lighter;
        let resets = [("p".to_owned(), vec![reset("a"), reset("b")])].into();
        let favorites = ["a", "b"].map(|id| types::ModelChoice { provider: "p".into(), id: id.into(), effort: None });
        let settings =
            Settings { less_motion: true, muted, colors, resets, favorites: favorites.into(), ..Settings::default() };
        assert_eq!(next.settings(), &settings);
        assert_eq!(next.part("projects"), Some(&json!({ "swapped": false, "strip": ["a"], "looked": 5 })));
        assert_eq!(next.part("text-box"), Some(&json!("a draft")));
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_what_is_kept() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = nowhere();
        let files = [SETTINGS, PARTS].map(|name| folder.join(name));
        let rights = || files.each_ref().map(|file: &PathBuf| fs::metadata(file).unwrap().permissions().mode() & 0o777);
        let mut kept = Kept::read(folder.clone()).unwrap();
        kept.change_settings(Settings { sounds: false, ..Settings::default() }).unwrap();
        kept.keep("text-box", json!("a draft")).unwrap();
        assert_eq!(rights(), [0o600; 2]);
        // Files that are open to others are closed when the window starts.
        files.iter().for_each(|file| fs::set_permissions(file, fs::Permissions::from_mode(0o644)).unwrap());
        Kept::read(folder.clone()).unwrap();
        assert_eq!(rights(), [0o600; 2]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_whose_rights_cannot_be_changed_is_said_and_the_window_opens() {
        let folder = nowhere();
        let settings = Settings { sounds: false, ..Settings::default() };
        Kept::read(folder.clone()).unwrap().change_settings(settings.clone()).unwrap();
        let mut kept = Kept::read_and(folder.clone(), |file| match file.ends_with(SETTINGS) {
            true => Err(ErrorKind::PermissionDenied.into()),
            false => Err(ErrorKind::NotFound.into()),
        })
        .unwrap();
        let problem = kept.problem.clone().expect("the user hears of it");
        assert!(problem.contains(SETTINGS) && !problem.contains(PARTS), "{problem}");
        assert_eq!(kept.settings(), &settings);
        kept.keep("projects", json!(1)).unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    /// The other process of the test below. By itself it does nothing.
    #[test]
    fn takes_entries_for_the_test_of_two_processes() {
        let Some(folder) = std::env::var_os("TAKES_ENTRIES_IN").map(PathBuf::from) else { return };
        let mut kept = Kept::read(folder.clone()).unwrap();
        println!("ready");
        while !folder.join("go").exists() {
            std::thread::yield_now();
        }
        while let Some((name, _)) = kept
            .take("text-box", |entries| {
                let name = entries.keys().next()?.clone();
                entries.remove_entry(&name)
            })
            .unwrap()
        {
            println!("took {name}");
        }
    }

    #[test]
    fn two_processes_never_take_the_same_entry() {
        use std::io::{BufRead as _, BufReader};
        use std::process::{Command, Stdio};
        const ENTRIES: usize = 120;
        let folder = nowhere();
        let mut kept = Kept::read(folder.clone()).unwrap();
        let entries = (0..ENTRIES).map(|at| (format!("draft_{at:03}"), json!(at))).collect();
        kept.keep("text-box", Value::Object(entries)).unwrap();
        kept.keep("projects", json!({ "swapped": true })).unwrap();
        let start = |_| {
            let mut other = Command::new(std::env::current_exe().unwrap());
            other.args(["--exact", "kept::tests::takes_entries_for_the_test_of_two_processes", "--nocapture"]);
            other.env("TAKES_ENTRIES_IN", &folder).stdout(Stdio::piped()).spawn().unwrap()
        };
        let mut processes = [0, 1].map(start);
        let mut said = processes.each_mut().map(|process| BufReader::new(process.stdout.take().unwrap()).lines());
        for lines in &mut said {
            assert!(lines.any(|line| line.unwrap().ends_with("ready")));
        }
        fs::write(folder.join("go"), "").unwrap();
        // Read together, so that neither waits for the reader.
        let taken = std::thread::scope(|scope| {
            let read = said.map(|lines| {
                scope.spawn(|| -> Vec<String> {
                    lines.filter_map(|line| line.unwrap().strip_prefix("took ").map(str::to_owned)).collect()
                })
            });
            read.map(|read| read.join().unwrap())
        });
        processes.iter_mut().for_each(|process| assert!(process.wait().unwrap().success()));
        let mut all = taken.concat();
        all.sort();
        let wanted: Vec<String> = (0..ENTRIES).map(|at| format!("draft_{at:03}")).collect();
        assert_eq!(all, wanted, "each was taken once");
        let next = Kept::read(folder.clone()).unwrap();
        assert_eq!(
            (next.part("text-box"), next.part("projects")),
            (Some(&json!({})), Some(&json!({ "swapped": true })))
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_window_that_took_something_leaves_what_others_write() {
        let folder = nowhere();
        let mut gone = Kept::read(folder.clone()).unwrap();
        gone.keep("text-box", json!({ "old": 1 })).unwrap();
        let mut one = Kept::read(folder.clone()).unwrap();
        let mut two = Kept::read(folder.clone()).unwrap();
        two.keep("text-box", json!({ "old": 1, "two": 2 })).unwrap();
        // It takes the draft over under a name of its own.
        let taken = one.take("text-box", |entries| {
            let old = entries.remove("old");
            entries.insert("one".into(), json!(1));
            old
        });
        assert_eq!(taken, Ok(Some(json!(1))));
        assert_eq!(one.part("text-box"), Some(&json!({ "one": 1 })));
        one.keep("text-box", json!({ "one": 3 })).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        assert_eq!(next.part("text-box"), Some(&json!({ "one": 3, "two": 2 })));
        // What isn't a list of entries is said and left alone.
        one.keep("notes", json!("words")).unwrap();
        assert!(one.take("notes", |_| ()).is_err());
        assert_eq!(Kept::read(folder.clone()).unwrap().part("notes"), Some(&json!("words")));
        fs::remove_dir_all(folder).unwrap();
    }

    /// Two windows move projects on the strip, and hear of each other late or never.
    #[test]
    fn what_a_window_did_not_touch_on_the_strip_stays_as_the_other_left_it() {
        use projects::kept::{Dragged, Item, Kept as Strip, PART, Target};
        let known: Vec<String> = ["a", "b", "c", "d", "e"].map(str::to_owned).into();
        // The same numbers every time, so that a failure can be repeated.
        let mut seed = 7_u64;
        let mut any = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        for round in 0..40 {
            let folder = nowhere();
            let mut windows = [Kept::read(folder.clone()).unwrap(), Kept::read(folder.clone()).unwrap()];
            let mut strips = [Strip::default(), Strip::default()];
            for step in 0..12 {
                let here = any(2);
                // What it aims at is a place on its own strip, as old as that is. Sometimes it takes in what the other did
                // before it moves something, as the window does, and sometimes both do it at the same moment.
                let shown = strips[here].shown(&known);
                let inside = shown.iter().find_map(|item| match item {
                    Item::Folder(folder) => Some(Target::within(folder, any(3).min(folder.projects.len()))),
                    Item::Project(_) => None,
                });
                let between = Target::between(&shown, any(4).min(shown.len()));
                if any(2) == 0
                    && let Some(fresh) = windows[here].again(PART).unwrap()
                {
                    strips[here] = serde_json::from_value(fresh).unwrap();
                }
                let strip = &mut strips[here];
                let before = strip.clone();
                let ids: Vec<u64> = strip.folders.keys().copied().collect();
                let what = Dragged::Project(known[any(5)].clone());
                match any(4) {
                    0 => strip.put(&known, &what, &Target::With(known[any(5)].clone()), round * 100 + step),
                    1 if !ids.is_empty() => strip.ungroup(&known, ids[any(ids.len())]),
                    2 if inside.is_some() => strip.put(&known, &what, inside.as_ref().unwrap(), 0),
                    _ => strip.put(&known, &what, &between, 0),
                }
                let left = Kept::read(folder.clone()).unwrap();
                let left: Strip =
                    left.part(PART).map(|kept| serde_json::from_value(kept.clone()).unwrap()).unwrap_or_default();
                windows[here].keep(PART, serde_json::to_value(&*strip).unwrap()).unwrap();
                let now = Kept::read(folder.clone()).unwrap();
                let now: Strip = serde_json::from_value(now.part(PART).expect("it was kept").clone()).unwrap();
                for home in known.iter().filter(|home| before.places.get(*home) == strip.places.get(*home)) {
                    assert_eq!(now.places.get(home), left.places.get(home), "{home} in round {round}, step {step}");
                }
                let mut shown = Vec::new();
                for item in now.shown(&known) {
                    match item {
                        Item::Project(home) => shown.push(home),
                        Item::Folder(folder) => shown.extend(folder.projects),
                    }
                }
                shown.sort();
                assert_eq!(shown, known, "each project is there once, in round {round}, step {step}");
            }
            fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn two_windows_keep_their_drafts_apart() {
        let folder = nowhere();
        let mut one = Kept::read(folder.clone()).unwrap();
        one.keep("text-box", json!({ "ses_a": "old", "ses_b": "old" })).unwrap();
        let mut two = Kept::read(folder.clone()).unwrap();
        one.keep("text-box", json!({ "ses_a": "from one", "ses_b": "old" })).unwrap();
        // The other sent what was in ses_b, and began something new.
        two.keep("text-box", json!({ "ses_a": "old", "ses_c": "from two" })).unwrap();
        one.keep("text-box", json!({ "ses_a": "from one, longer", "ses_b": "old" })).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        let drafts = json!({ "ses_a": "from one, longer", "ses_c": "from two" });
        assert_eq!(next.part("text-box"), Some(&drafts));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn many_windows_at_once_lose_nothing() {
        let folder = nowhere();
        // All of them know of nothing at first. One that starts later would have read what another wrote, and take it
        // out again by keeping only its own.
        let all_read = std::sync::Barrier::new(4);
        let write = |window: u32| {
            let mut kept = Kept::read(folder.clone()).unwrap();
            all_read.wait();
            let drafts = |last: u32| (0..=last).map(|at| (format!("ses_{window}_{at}"), json!(at))).collect();
            (0..20).for_each(|last| kept.keep("text-box", Value::Object(drafts(last))).unwrap());
        };
        std::thread::scope(|scope| (0..4).for_each(|window| _ = scope.spawn(move || write(window))));
        let next = Kept::read(folder.clone()).unwrap();
        assert_eq!(next.part("text-box").unwrap().as_object().unwrap().len(), 80);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_setting_that_this_version_does_not_know_stays() {
        let folder = nowhere();
        fs::create_dir_all(&folder).unwrap();
        let text = r#"{ "sounds": true, "from_later": 7, "colors": "high_contrast", "less_motion": true }"#;
        fs::write(folder.join(SETTINGS), text).unwrap();
        let mut kept = Kept::read(folder.clone()).unwrap();
        let problem = kept.problem.clone().expect("the user hears of it");
        assert!(problem.contains(r#""colors": "high_contrast""#) && !problem.contains("sounds"), "{problem}");
        let settings = Settings { less_motion: true, ..Settings::default() };
        assert_eq!(kept.settings(), &settings, "the others hold");
        kept.change_settings(Settings { sounds: false, ..settings.clone() }).unwrap();
        assert_eq!(kept.settings(), &Settings { sounds: false, ..settings });
        let file: Value = serde_json::from_str(&fs::read_to_string(folder.join(SETTINGS)).unwrap()).unwrap();
        assert_eq!((&file["sounds"], &file["from_later"]), (&json!(false), &json!(7)));
        assert_eq!(file["colors"], "high_contrast");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_broken_file_is_said_and_left_alone() {
        let folder = nowhere();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(SETTINGS), "{ \"sounds\": fal").unwrap();
        let problem = Kept::read(folder.clone()).err().expect("it can't be read");
        assert!(problem.contains(SETTINGS), "{problem}");
        assert_eq!(fs::read_to_string(folder.join(SETTINGS)).unwrap(), "{ \"sounds\": fal");
        fs::remove_dir_all(folder).unwrap();
    }
}
