//! `setups.json`, which only the window writes. Agents are kept from it (`team/config/setups/guard.ts`), but a program that
//! hides what it does gets around that. So a copy of what the window wrote last stands beside it, and when the two differ,
//! the user is told and can put it back.

use std::collections::BTreeSet;
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;
use types::{Reach, Setups};

use crate::page::REACHES;

const NAME: &str = "setups.json";
/// What the window wrote last.
const WROTE: &str = "setups.last.json";
/// As many changed lines are named.
const NAMED: usize = 8;

/// What is wrong with the file, for the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Differs {
    /// Sentences for the user.
    pub says: String,
    /// Whether what is there now can be kept. A file that can't be read can't.
    pub can_stay: bool,
}

pub struct SetupsFile {
    folder: PathBuf,
    setups: Setups,
    differs: Option<Differs>,
    /// The state of the two files when they were read.
    stamp: Stamp,
}

type Stamp = [Option<(SystemTime, u64)>; 2];

impl SetupsFile {
    /// Reads what is in the window's folder. A file with a mistake in it is said, and never overwritten without the user.
    pub fn read(folder: PathBuf) -> SetupsFile {
        let mut file = SetupsFile { folder, setups: Setups::default(), differs: None, stamp: [None, None] };
        file.again();
        file
    }

    pub fn setups(&self) -> &Setups {
        &self.setups
    }

    pub fn differs(&self) -> Option<&Differs> {
        self.differs.as_ref()
    }

    /// Reads the file again when it changed, such as by another window. Returns whether it did.
    pub fn look(&mut self) -> bool {
        let changed = self.stamp != self.stamps();
        if changed {
            self.again();
        }
        changed
    }

    /// Stores `setups`. It is refused while something else has changed the file, so that nobody's change is lost.
    pub fn change(&mut self, setups: Setups) -> Result<(), String> {
        if self.look() {
            return Err("What agents have to work with was changed elsewhere in the meantime. It shows here now, and your last change wasn't made.".into());
        }
        if let Some(differs) = &self.differs {
            return Err(format!(
                "{} Decide about that first, on the page \"What agents have to work with\".",
                differs.says
            ));
        }
        self.store(&setups)
    }

    /// Writes again what the window wrote last.
    pub fn put_back(&mut self) -> Result<(), String> {
        let last: Setups = parsed(&self.folder.join(WROTE))?.unwrap_or_default();
        self.store(&last)
    }

    /// Takes what is in the file for the window's own.
    pub fn keep(&mut self) -> Result<(), String> {
        self.look();
        let now = parsed(&self.folder.join(NAME))?.unwrap_or_default();
        self.store(&now)
    }

    /// The copy first: when the window ends in between, the user is asked, and nothing is lost.
    fn store(&mut self, setups: &Setups) -> Result<(), String> {
        let written = write(&self.folder, WROTE, setups).and_then(|()| write(&self.folder, NAME, setups));
        self.again();
        written
    }

    fn again(&mut self) {
        self.stamp = self.stamps();
        let (file, copy) = (self.folder.join(NAME), self.folder.join(WROTE));
        let now = parsed(&file);
        let last = parsed(&copy).ok().flatten();
        self.differs = match (&now, &last) {
            (Err(problem), _) => Some(Differs {
                says: format!("{problem}. Until it is put right, agents can't run commands."),
                can_stay: false,
            }),
            (Ok(None), Some(last)) if *last != Setups::default() => Some(Differs {
                says: format!("{} is gone, and with it every limit that you set there.", file.display()),
                can_stay: true,
            }),
            (Ok(Some(now)), Some(last)) if now != last => Some(Differs {
                says: format!("Something other than this app changed {}: {}.", file.display(), changed(last, now)),
                can_stay: true,
            }),
            _ => None,
        };
        // Until the user decides, the page shows what holds for agents, which is what is in the file.
        self.setups = now.ok().flatten().unwrap_or_default();
    }

    fn stamps(&self) -> Stamp {
        let stamp = |found: Metadata| (found.modified().unwrap_or(SystemTime::UNIX_EPOCH), found.len());
        [NAME, WROTE].map(|name| fs::metadata(self.folder.join(name)).ok().map(stamp))
    }
}

/// `None`: there is no such file.
fn parsed(file: &Path) -> Result<Option<Setups>, String> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(problem) if problem.kind() == ErrorKind::NotFound => return Ok(None),
        Err(problem) => return Err(format!("{} can't be read: {problem}", file.display())),
    };
    // The parser's own words can repeat a part of the file, and somebody may have put a secret there.
    serde_json::from_str(&text).map(Some).map_err(|problem| {
        format!("{} has a mistake in it, in line {} at {}", file.display(), problem.line(), problem.column())
    })
}

/// Names the lines that aren't the same. For a tool it says how far agents may go, before and now. What other lines hold
/// isn't said, because somebody may have put a secret there.
fn changed(before: &Setups, after: &Setups) -> String {
    let value = |setups: &Setups| serde_json::to_value(setups).expect("all keys are text");
    let mut found = BTreeSet::new();
    lines(&value(before), &value(after), &[], &mut found);
    let more = found.len().saturating_sub(NAMED);
    let mut said: Vec<String> = found.into_iter().take(NAMED).collect();
    if more > 0 {
        said.push(format!("{more} more"));
    }
    said.join(", ")
}

fn lines(before: &Value, after: &Value, path: &[&str], found: &mut BTreeSet<String>) {
    let nothing = serde_json::Map::new();
    let map = |value: &Value| value.is_object() || value.is_null();
    // Down to a tool or a variable, and not into what it holds.
    let deep = if path.first() == Some(&"projects") { 4 } else { 3 };
    if path.len() < deep && map(before) && map(after) && before != after {
        let (before, after) = (before.as_object().unwrap_or(&nothing), after.as_object().unwrap_or(&nothing));
        let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
        for name in names {
            let of = |map: &serde_json::Map<String, Value>| map.get(name).cloned().unwrap_or(Value::Null);
            lines(&of(before), &of(after), &[path, &[name]].concat(), found);
        }
    } else if before != after {
        let path = path.strip_prefix(&["projects"]).unwrap_or(path);
        let levels = match path {
            [_, "tools", _] => format!(" (was {}, now {})", level(before), level(after)),
            _ => String::new(),
        };
        found.insert(path.join(" > ") + &levels);
    }
}

/// How far agents may go with a tool, in the words of the page.
fn level(value: &Value) -> String {
    let reach: Option<Reach> = serde_json::from_value(value.clone()).ok();
    REACHES.iter().find(|(one, ..)| Some(*one) == reach).map_or("not set".into(), |(.., name)| format!("\"{name}\""))
}

/// Writes beside the old file first, so that a crash leaves either the old one or the new one. Only the user can read it.
fn write(folder: &Path, name: &str, setups: &Setups) -> Result<(), String> {
    let (file, new) = (folder.join(name), folder.join(format!("{name}.{}.new", std::process::id())));
    let text = serde_json::to_string_pretty(setups).expect("all keys are text") + "\n";
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = fs::create_dir_all(folder)
        .and_then(|()| options.open(&new))
        .and_then(|mut to| to.write_all(text.as_bytes()).and_then(|()| to.sync_all()))
        .and_then(|()| fs::rename(&new, &file));
    written.map_err(|problem| format!("{} can't be written: {problem}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "projectile-committing-setups-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            );
            Folder(std::env::temp_dir().join(name))
        }
        fn read(&self) -> SetupsFile {
            SetupsFile::read(self.0.clone())
        }
        fn put(&self, text: &str) {
            fs::create_dir_all(&self.0).unwrap();
            fs::write(self.0.join(NAME), text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn with(tool: &str, reach: Reach) -> Setups {
        let mut setups = Setups::default();
        setups.general.tools.insert(tool.into(), reach);
        setups
    }

    #[test]
    fn what_is_stored_is_there_in_the_next_window_and_for_nobody_else() {
        let folder = Folder::new();
        let mut file = folder.read();
        assert_eq!((file.setups(), file.differs()), (&Setups::default(), None));
        file.change(with("gh", Reach::Never)).unwrap();
        let next = folder.read();
        assert_eq!((next.setups(), next.differs()), (&with("gh", Reach::Never), None));
        #[cfg(unix)]
        for name in [NAME, WROTE] {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(fs::metadata(folder.0.join(name)).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn a_change_that_the_window_did_not_make_is_said_and_can_be_put_back_or_kept() {
        let folder = Folder::new();
        let mut file = folder.read();
        file.change(with("gh", Reach::Never)).unwrap();
        let free = serde_json::to_string(&with("gh", Reach::Freely)).unwrap();
        folder.put(&free);
        assert!(file.look() && !file.look());
        let says = file.differs().unwrap().says.clone();
        assert!(says.contains(r#"general > tools > gh (was "Not at all", now "Freely")"#), "{says}");
        // What holds for agents is what shows, and nothing is changed over it.
        assert_eq!(file.setups(), &with("gh", Reach::Freely));
        assert!(file.change(with("cf", Reach::Never)).unwrap_err().contains("Decide about that first"));
        // The next window says it too.
        let mut next = folder.read();
        assert!(next.differs().is_some());
        next.put_back().unwrap();
        assert_eq!((next.setups(), next.differs()), (&with("gh", Reach::Never), None));
        folder.put(&free);
        file.look();
        file.keep().unwrap();
        assert_eq!((file.setups(), file.differs()), (&with("gh", Reach::Freely), None));
    }

    #[test]
    fn the_levels_of_tools_are_said_and_no_other_value() {
        let folder = Folder::new();
        folder.read().change(with("gh", Reach::Never)).unwrap();
        let project = r#"{"tools": {"cf": "look_only"}, "variables": {"LAMP": "hunter2"}, "secrets": {"KEY": "pass://hunter3/x/y"}}"#;
        folder.put(&format!(r#"{{"projects": {{"/garden": {project}}}}}"#));
        let says = folder.read().differs().unwrap().says.clone();
        for line in [
            r#"general > tools > gh (was "Not at all", now not set)"#,
            r#"/garden > tools > cf (was not set, now "Look only")"#,
            "/garden > variables > LAMP",
            "/garden > secrets > KEY",
        ] {
            assert!(says.contains(line), "{line} in {says}");
        }
        assert!(!says.contains("hunter"), "{says}");
    }

    #[test]
    fn a_file_that_is_gone_or_broken_is_said_without_what_is_in_it() {
        let folder = Folder::new();
        let mut file = folder.read();
        file.change(with("gh", Reach::Never)).unwrap();
        fs::remove_file(folder.0.join(NAME)).unwrap();
        file.look();
        assert!(file.differs().unwrap().says.contains("is gone, and with it every limit"));
        folder.put(r#"{"general": {"secrets": {"A": "hunter2"}}}"#);
        file.look();
        let differs = file.differs().unwrap().clone();
        assert!(!differs.can_stay && differs.says.contains("has a mistake in it") && !differs.says.contains("hunter2"));
        assert!(file.keep().is_err());
        file.put_back().unwrap();
        assert_eq!(file.setups(), &with("gh", Reach::Never));
    }

    #[test]
    fn a_file_from_before_the_copy_is_taken_as_it_is() {
        let folder = Folder::new();
        folder.put(&serde_json::to_string(&with("gh", Reach::Never)).unwrap());
        let mut file = folder.read();
        assert_eq!((file.setups(), file.differs()), (&with("gh", Reach::Never), None));
        file.change(with("gh", Reach::LookOnly)).unwrap();
        assert_eq!(folder.read().differs(), None);
    }

    #[test]
    fn a_change_of_another_window_is_not_overwritten() {
        let folder = Folder::new();
        let (mut one, mut two) = (folder.read(), folder.read());
        one.change(with("gh", Reach::Never)).unwrap();
        assert!(two.change(with("cf", Reach::Never)).unwrap_err().contains("your last change wasn't made"));
        assert_eq!((two.setups(), two.differs()), (&with("gh", Reach::Never), None));
        two.change(with("cf", Reach::Never)).unwrap();
        assert!(one.look());
        assert_eq!(one.setups(), &with("cf", Reach::Never));
    }
}
