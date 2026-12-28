//! What the window keeps for the next time, in two files of its folder: the settings, and what the parts keep for
//! themselves. Two windows can be open at once: each writes only what it changed into what the other wrote, so for each
//! setting the last change counts.

use std::fs::{self, File};
use std::io::{ErrorKind, Write as _};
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
    /// next change would overwrite it.
    pub fn read(folder: PathBuf) -> Result<Kept, String> {
        let settings = read(&folder.join(SETTINGS))?.unwrap_or_default();
        let parts = read(&folder.join(PARTS))?.unwrap_or_default();
        Ok(Kept { folder, settings, parts })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Takes the settings over, also when they can't be written: then they hold until the window closes. What another
    /// window changed since comes along.
    pub fn change_settings(&mut self, settings: Settings) -> Result<(), String> {
        let before = std::mem::replace(&mut self.settings, settings);
        self.settings = change(&self.folder, SETTINGS, &before, &self.settings)?;
        Ok(())
    }

    pub fn part(&self, part: &str) -> Option<&Value> {
        self.parts.get(part)
    }

    /// Costs a read and a write of the file, whatever the other parts keep, and nothing when `what` is the same as before.
    pub fn keep(&mut self, part: &str, what: Value) -> Result<(), String> {
        let before = self.parts.insert(part.to_owned(), what);
        let after = &self.parts[part];
        if before.as_ref() == Some(after) {
            return Ok(());
        }
        // Only this part, so that nothing is said about the others.
        let only = |value: Option<&Value>| value.map(|value| (part.to_owned(), value.clone())).into_iter().collect();
        let (before, after): (Map<String, Value>, Map<String, Value>) = (only(before.as_ref()), only(Some(after)));
        change(&self.folder, PARTS, &before, &after).map(|_| ())
    }
}

/// Makes the change from `before` to `after` in the file `name`, and returns what it holds then.
fn change<T: Serialize + DeserializeOwned>(folder: &Path, name: &str, before: &T, after: &T) -> Result<T, String> {
    let file = folder.join(name);
    let lock = fs::create_dir_all(folder).and_then(|()| File::create(folder.join(LOCK)));
    // It is let go of when it is closed, at the end of this function.
    let lock = lock.and_then(|lock| lock.lock().map(|()| lock));
    let _lock = lock.map_err(|problem| format!("{} can't be written: {problem}", file.display()))?;
    let value = |what: &T| serde_json::to_value(what).expect("all keys are text");
    let (before, after) = (value(before), value(after));
    let merged = match read::<Value>(&file)? {
        Some(theirs) => merge(&before, &after, theirs),
        None => after,
    };
    let what = serde_json::from_value(merged.clone());
    let what = what.map_err(|problem| format!("{} has a mistake in it: {problem}", file.display()))?;
    write(folder, name, &merged)?;
    Ok(what)
}

/// `theirs` with the change from `before` to `after` made to it. An object changes key by key, and a list of names loses
/// and gets single ones. Everything else is replaced.
fn merge(before: &Value, after: &Value, theirs: Value) -> Value {
    if before == after {
        return theirs;
    }
    if *before == theirs {
        return after.clone();
    }
    // Whoever knew of nothing took nothing out.
    let nothing = Value::Object(Map::new());
    let before = if before.is_null() && after.is_object() { &nothing } else { before };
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
        (Value::Array(before), Value::Array(after), Value::Array(mut theirs))
            if before.iter().chain(after).all(Value::is_string) =>
        {
            theirs.retain(|one| after.contains(one) || !before.contains(one));
            theirs.extend(after.iter().filter(|one| !before.contains(one)).cloned());
            // Both may have added the same.
            let mut seen = Vec::new();
            theirs.retain(|one| {
                !seen.contains(one) && {
                    seen.push(one.clone());
                    true
                }
            });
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

/// Writes beside the old file first, so that a crash leaves either the old one or the new one.
fn write(folder: &Path, name: &str, what: &impl Serialize) -> Result<(), String> {
    let (file, new) = (folder.join(name), folder.join(format!("{name}.{}.new", std::process::id())));
    let text = serde_json::to_string_pretty(what).expect("all keys are text") + "\n";
    let written = fs::create_dir_all(folder)
        .and_then(|()| File::create(&new))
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
        change(&mut two, |settings| settings.sounds = true);
        one.keep("projects", json!({ "swapped": true, "strip": ["a"] })).unwrap();
        two.keep("text-box", json!("a draft")).unwrap();
        two.keep("projects", json!({ "looked": 5 })).unwrap();
        // What the first one never heard of isn't gone when it keeps something else.
        one.keep("projects", json!({ "swapped": false, "strip": ["a"] })).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        let muted = ["/b".to_owned()].into();
        let colors = types::Colors::Lighter;
        assert_eq!(next.settings(), &Settings { less_motion: true, muted, colors, ..Settings::default() });
        assert_eq!(next.part("projects"), Some(&json!({ "swapped": false, "strip": ["a"], "looked": 5 })));
        assert_eq!(next.part("text-box"), Some(&json!("a draft")));
        fs::remove_dir_all(folder).unwrap();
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
        let write = |window: u32| {
            let mut kept = Kept::read(folder.clone()).unwrap();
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
        fs::write(folder.join(SETTINGS), r#"{ "sounds": true, "from_later": 7 }"#).unwrap();
        let mut kept = Kept::read(folder.clone()).unwrap();
        kept.change_settings(Settings { sounds: false, ..Settings::default() }).unwrap();
        let file: Value = serde_json::from_str(&fs::read_to_string(folder.join(SETTINGS)).unwrap()).unwrap();
        assert_eq!((&file["sounds"], &file["from_later"]), (&json!(false), &json!(7)));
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
