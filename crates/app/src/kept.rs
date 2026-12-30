//! What the window keeps for the next time, in two files of its folder: the settings, and what the parts keep for
//! themselves. Two windows can be open at once: each writes only what it changed into what the other wrote, so for each
//! setting the last change counts.

use std::collections::BTreeMap;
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
/// A text that is longer has a file of its own beside [`PARTS`], and [`ASIDE`] names it there. What is typed in a file with
/// pictures can be 50 MB, and [`PARTS`] is read and written whole.
const LONG: usize = 1 << 20;
const ASIDE: &str = "in the file";
/// The parts that can have such texts. The text box can't: [`Kept::take`] doesn't know of them.
const WITH_LONG: [&str; 1] = [editors::UNSAVED];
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

/// The size that the user picked, for the small windows that open without the main one. They have to open whatever is wrong
/// with the settings, and the main window says that.
pub fn size() -> Option<u16> {
    let file = read(&folder().ok()?.join(SETTINGS)).ok()??;
    settings_of(file).0.size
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
        let parts = read_parts(&folder)?;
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

    pub fn folder(&self) -> &Path {
        &self.folder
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
        let (before, after) = (only(before.as_ref()), only(Some(after)));
        if !WITH_LONG.contains(&part) {
            return change(&self.folder, PARTS, &before, &after).map(|_| ());
        }
        let (before, after) = (aside(&before), aside(&after));
        in_one_step(&self.folder, PARTS, |theirs| {
            // While no other window can let go of the same text.
            after.files.iter().try_for_each(|(name, text)| write_text(&self.folder, name, text))?;
            Ok((merge(&before.rest, &after.rest, theirs), ()))
        })?;
        // Nobody else knows of those that this window has let go of: a name is made of the content, so another window that
        // keeps the same text names the same file.
        let old: Vec<&String> = before.files.keys().filter(|name| !after.files.contains_key(*name)).collect();
        if !old.is_empty() {
            in_one_step(&self.folder, PARTS, |parts| {
                let still = parts.to_string();
                for name in old.into_iter().filter(|name| !still.contains(name.as_str())) {
                    if let Err(problem) = fs::remove_file(self.folder.join(name))
                        && problem.kind() != ErrorKind::NotFound
                    {
                        return Err(format!("{name} can't be removed: {problem}"));
                    }
                }
                Ok((parts, ()))
            })?;
        }
        Ok(())
    }

    /// Reads again what `part` keeps, with what another window kept since. The next [`Self::keep`] starts from that.
    pub fn again(&mut self, part: &str) -> Result<Option<Value>, String> {
        let mut parts = read_parts(&self.folder)?;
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

/// What goes into [`PARTS`], and the long texts by the names of their files.
pub struct Aside {
    pub rest: Value,
    pub files: BTreeMap<String, String>,
}

pub fn aside(value: &Value) -> Aside {
    let mut files = BTreeMap::new();
    let rest = without_long(value, &mut files);
    Aside { rest, files }
}

fn without_long(value: &Value, files: &mut BTreeMap<String, String>) -> Value {
    match value {
        Value::String(text) if text.len() > LONG => {
            let name = format!("text-{}.txt", rune_core::blake3::hash(text.as_bytes()).to_hex());
            files.insert(name.clone(), text.clone());
            serde_json::json!({ ASIDE: name })
        }
        Value::Array(all) => all.iter().map(|one| without_long(one, files)).collect(),
        Value::Object(all) => {
            Value::Object(all.iter().map(|(key, one)| (key.clone(), without_long(one, files))).collect())
        }
        other => other.clone(),
    }
}

/// What the parts keep, with their long texts.
fn read_parts(folder: &Path) -> Result<Map<String, Value>, String> {
    let file = folder.join(PARTS);
    let mut parts: Map<String, Value> = read(&file)?.unwrap_or_default();
    if parts.values().any(names_long) {
        // Another window may let go of a text between the two, and take its file away.
        let _lock = lock(folder).map_err(|problem| format!("{} can't be read: {problem}", file.display()))?;
        parts = read(&file)?.unwrap_or_default();
        parts.values_mut().try_for_each(|part| with_long(folder, part))?;
    }
    Ok(parts)
}

/// Whether there is a long text in a file of its own somewhere in it.
fn names_long(value: &Value) -> bool {
    match value {
        Value::Array(all) => all.iter().any(names_long),
        Value::Object(all) => all.contains_key(ASIDE) || all.values().any(names_long),
        _ => false,
    }
}

pub fn with_long(folder: &Path, value: &mut Value) -> Result<(), String> {
    if let Some(name) = value.get(ASIDE).and_then(Value::as_str) {
        // Only a name of ours, so that nothing else is read by it.
        if !name.starts_with("text-") || name.contains(['/', '\\']) {
            return Err(format!("{PARTS} names a file that it can't have: {name}"));
        }
        let file = folder.join(name);
        let text =
            fs::read_to_string(&file).map_err(|problem| format!("{} can't be read: {problem}", file.display()))?;
        *value = Value::String(text);
        return Ok(());
    }
    match value {
        Value::Array(all) => all.iter_mut().try_for_each(|one| with_long(folder, one)),
        Value::Object(all) => all.values_mut().try_for_each(|one| with_long(folder, one)),
        _ => Ok(()),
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

/// Keeps other windows from the files. The system lets go of it when it is closed: when it is dropped, or with the program.
pub fn lock(folder: &Path) -> io::Result<File> {
    fs::create_dir_all(folder)?;
    let lock = File::create(folder.join(LOCK))?;
    lock.lock()?;
    Ok(lock)
}

/// Reads the file `name`, writes what `change` makes of it, and returns the other thing that it gives. Other windows wait
/// that long.
fn in_one_step<T>(
    folder: &Path,
    name: &str,
    change: impl FnOnce(Value) -> Result<(Value, T), String>,
) -> Result<T, String> {
    let file = folder.join(name);
    let _lock = lock(folder).map_err(|problem| format!("{} can't be written: {problem}", file.display()))?;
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

fn write(folder: &Path, name: &str, what: &impl Serialize) -> Result<(), String> {
    write_text(folder, name, &(serde_json::to_string_pretty(what).expect("all keys are text") + "\n"))
}

/// Writes beside the old file first, so that a crash leaves either the old one or the new one.
pub fn write_text(folder: &Path, name: &str, text: &str) -> Result<(), String> {
    write_bytes(folder, name, text.as_bytes())
}

pub fn write_bytes(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let (file, new) = (folder.join(name), folder.join(format!("{name}.{}.new", std::process::id())));
    let written = fs::create_dir_all(folder)
        .and_then(|()| create(&new))
        .and_then(|mut to| to.write_all(bytes).and_then(|()| to.sync_all()))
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

    #[test]
    fn a_long_text_has_a_file_of_its_own() {
        let folder = nowhere();
        let window = || Kept::read(folder.clone()).unwrap();
        let asides = || {
            let files = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
            files.filter(|name| name.starts_with("text-")).count()
        };
        let (long, other) = ("ż".repeat(LONG), "z".repeat(LONG + 1));
        let left =
            |texts: &[&str]| json!(texts.iter().map(|text| json!({"path": "a", "left": text})).collect::<Vec<_>>());
        window().keep(editors::UNSAVED, left(&[&long, "short"])).unwrap();
        assert!(fs::metadata(folder.join(PARTS)).unwrap().len() < 1000);
        #[cfg(unix)]
        for file in fs::read_dir(&folder).unwrap().map(Result::unwrap) {
            use std::os::unix::fs::PermissionsExt as _;
            let name = file.file_name();
            assert!(name == LOCK || file.metadata().unwrap().permissions().mode() & 0o777 == 0o600, "{name:?}");
        }

        // Two windows have it. The first one saves it, and the second one keeps it and another.
        let (mut first, mut second) = (window(), window());
        assert_eq!(first.part(editors::UNSAVED), Some(&left(&[&long, "short"])));
        second.keep(editors::UNSAVED, left(&[&long, "short", &other])).unwrap();
        assert_eq!(asides(), 2);
        first.keep(editors::UNSAVED, left(&["short"])).unwrap();
        assert_eq!((window().part(editors::UNSAVED), asides()), (Some(&left(&["short", &other])), 1));
        window().keep(editors::UNSAVED, json!([])).unwrap();
        assert_eq!(asides(), 0);

        fs::write(folder.join(PARTS), r#"{"editors-unsaved": {"in the file": "../secret"}}"#).unwrap();
        assert!(Kept::read(folder.clone()).err().unwrap().contains("can't have"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_window_opens_while_another_lets_go_of_a_long_text() {
        let folder = nowhere();
        let text = |with: &str| json!([with.repeat(LONG + 1)]);
        let mut other = Kept::read(folder.clone()).unwrap();
        other.keep(editors::UNSAVED, text("a")).unwrap();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let opens = || {
                while !done.load(Ordering::Relaxed) {
                    Kept::read(folder.clone()).map(drop)?;
                }
                Ok::<_, String>(())
            };
            let windows: Vec<_> = (0..3).map(|_| scope.spawn(opens)).collect();
            for with in ["b", "a"].into_iter().cycle().take(60) {
                other.keep(editors::UNSAVED, text(with)).unwrap();
            }
            done.store(true, Ordering::Relaxed);
            windows.into_iter().for_each(|window| assert_eq!(window.join().unwrap(), Ok(())));
        });
        fs::remove_dir_all(folder).unwrap();
    }
}
