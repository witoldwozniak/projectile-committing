//! `setups.json`, as the window reads it. Only the plugin for OpenCode writes it, once the window told it what the user set
//! (`team/config/setups/kept.ts`), and what the plugin has in memory is what counts. When something else changed the file, the
//! plugin puts it back, and what stood there stands beside it until the user decides.

use std::collections::BTreeSet;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;
use types::{Reach, Setups};

use crate::page::REACHES;

const NAME: &str = "setups.json";
/// What the user set last.
const LAST: &str = "setups.last.json";
/// What something else wrote, while it waits for an answer.
const OUTSIDE: &str = "setups.outside.json";
/// As many changed lines are named in the line above every page, and on the page.
const NAMED: usize = 8;
const LISTED: usize = 60;

/// What is wrong with the file, for the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Differs {
    /// Sentences for the user.
    pub says: String,
    /// The changed lines, one by one.
    pub lines: Vec<String>,
    /// Whether what something else wrote can be taken over. What can't be read can't.
    pub can_stay: bool,
}

pub struct SetupsFile {
    folder: PathBuf,
    setups: Setups,
    outside: Option<Setups>,
    differs: Option<Differs>,
    /// The state of the files when they were read.
    stamp: Stamp,
}

type Stamp = [Option<(SystemTime, u64)>; 3];

impl SetupsFile {
    pub fn read(folder: PathBuf) -> SetupsFile {
        let stamp = [None, None, None];
        let mut file = SetupsFile { folder, setups: Setups::default(), outside: None, differs: None, stamp };
        file.again();
        file
    }

    /// What counts for agents.
    pub fn setups(&self) -> &Setups {
        &self.setups
    }

    pub fn differs(&self) -> Option<&Differs> {
        self.differs.as_ref()
    }

    /// What something else wrote, as [`SetupsFile::differs`] says it.
    pub fn outside(&self) -> Option<&Setups> {
        self.outside.as_ref()
    }

    /// Reads the files again when they changed. Returns whether they did.
    pub fn look(&mut self) -> bool {
        let changed = self.stamp != self.stamps();
        if changed {
            self.again();
        }
        changed
    }

    fn again(&mut self) {
        self.stamp = self.stamps();
        let [now, last, outside] = [NAME, LAST, OUTSIDE].map(|name| parsed(&self.folder.join(name)));
        let last = last.ok().flatten();
        let taken =
            "Something outside the app changed the file of the page \"Environment\", and nothing was taken over";
        self.differs = match (&now, &outside) {
            (Err(problem), _) => Some(Differs {
                says: format!("{problem}. Until it is put right, agents can't run commands."),
                lines: Vec::new(),
                can_stay: false,
            }),
            (Ok(_), Err(problem)) => {
                Some(Differs { says: format!("{taken}: {problem}."), lines: Vec::new(), can_stay: false })
            }
            (Ok(now), Ok(Some(outside))) => {
                let (mine, now) = (last.unwrap_or_default(), now.clone().unwrap_or_default());
                let lines = changed(&mine, outside);
                let until = if mine == now { "" } else { " Until you decide, the stricter of both counts." };
                Some(Differs { says: format!("{taken}: {}.{until}", some(&lines, NAMED)), lines, can_stay: true })
            }
            (Ok(_), Ok(None)) => None,
        };
        self.outside = outside.ok().flatten();
        self.setups = now.ok().flatten().unwrap_or_default();
    }

    fn stamps(&self) -> Stamp {
        let stamp = |found: Metadata| (found.modified().unwrap_or(SystemTime::UNIX_EPOCH), found.len());
        [NAME, LAST, OUTSIDE].map(|name| fs::metadata(self.folder.join(name)).ok().map(stamp))
    }
}

impl Differs {
    /// The lines for the page.
    pub fn listed(&self) -> Vec<String> {
        let more = self.lines.len().saturating_sub(LISTED);
        let more = (more > 0).then(|| format!("{more} more"));
        self.lines.iter().take(LISTED).cloned().chain(more).collect()
    }
}

fn some(lines: &[String], most: usize) -> String {
    let more = lines.len().saturating_sub(most);
    let more = (more > 0).then(|| format!("{more} more"));
    lines.iter().take(most).cloned().chain(more).collect::<Vec<_>>().join(", ")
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
fn changed(before: &Setups, after: &Setups) -> Vec<String> {
    let value = |setups: &Setups| serde_json::to_value(setups).expect("all keys are text");
    let mut found = BTreeSet::new();
    lines(&value(before), &value(after), &[], &mut found);
    found.into_iter().collect()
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
        // Something else wrote these names, so nothing in them may look like another line.
        let path: Vec<String> = path.iter().map(|name| name.escape_debug().to_string()).collect();
        found.insert(path.join(" > ") + &levels);
    }
}

/// How far agents may go with a tool, in the words of the page.
fn level(value: &Value) -> String {
    let reach: Option<Reach> = serde_json::from_value(value.clone()).ok();
    REACHES.iter().find(|(one, ..)| Some(*one) == reach).map_or("not set".into(), |(.., name)| format!("\"{name}\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Folder(PathBuf);

    impl Folder {
        /// The files as the plugin leaves them.
        fn new(files: &[(&str, &str)]) -> Folder {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("projectile-committing-setups-{}-{count}", std::process::id());
            let folder = Folder(std::env::temp_dir().join(name));
            fs::create_dir_all(&folder.0).unwrap();
            files.iter().for_each(|(name, text)| folder.put(name, text));
            folder
        }
        fn read(&self) -> SetupsFile {
            SetupsFile::read(self.0.clone())
        }
        fn put(&self, name: &str, text: &str) {
            fs::write(self.0.join(name), text).unwrap();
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

    const NEVER: &str = r#"{"general": {"tools": {"gh": "never"}}}"#;
    const FREE: &str = r#"{"general": {"tools": {"gh": "freely"}}}"#;

    #[test]
    fn what_counts_is_shown_and_read_again_when_it_changes() {
        let folder = Folder::new(&[]);
        let mut file = folder.read();
        assert_eq!((file.setups(), file.differs()), (&Setups::default(), None));
        folder.put(NAME, NEVER);
        folder.put(LAST, NEVER);
        assert!(file.look() && !file.look());
        assert_eq!((file.setups(), file.differs()), (&with("gh", Reach::Never), None));
    }

    #[test]
    fn what_something_else_wrote_is_said_and_does_not_show_as_what_counts() {
        let folder = Folder::new(&[(NAME, NEVER), (LAST, NEVER)]);
        let mut file = folder.read();
        folder.put(OUTSIDE, FREE);
        assert!(file.look());
        let differs = file.differs().unwrap();
        for wanted in ["nothing was taken over", r#"general > tools > gh (was "Block", now "Allow")"#] {
            assert!(differs.says.contains(wanted), "{}", differs.says);
        }
        assert!(differs.can_stay && !differs.says.contains("the stricter of both"));
        assert_eq!((file.setups(), file.outside()), (&with("gh", Reach::Never), Some(&with("gh", Reach::Freely))));
        fs::remove_file(folder.0.join(OUTSIDE)).unwrap();
        assert!(file.look());
        assert_eq!((file.differs(), file.outside()), (None, None));
    }

    #[test]
    fn after_a_start_it_is_said_that_the_stricter_of_both_counts() {
        let folder = Folder::new(&[(NAME, NEVER), (LAST, FREE), (OUTSIDE, NEVER)]);
        let says = folder.read().differs().unwrap().says.clone();
        assert!(says.contains(r#"(was "Allow", now "Block")"#), "{says}");
        assert!(says.ends_with("Until you decide, the stricter of both counts."), "{says}");
    }

    #[test]
    fn the_levels_of_tools_are_said_and_no_other_value() {
        let project = r#"{"tools": {"cf": "look_only"}, "variables": {"LAMP": "hunter2"}, "secrets": {"KEY": "pass://hunter3/x/y"}}"#;
        let outside = format!(r#"{{"projects": {{"/garden": {project}}}}}"#);
        let says =
            Folder::new(&[(NAME, NEVER), (LAST, NEVER), (OUTSIDE, &outside)]).read().differs().unwrap().says.clone();
        for line in [
            r#"general > tools > gh (was "Block", now not set)"#,
            r#"/garden > tools > cf (was not set, now "Read-only")"#,
            "/garden > variables > LAMP",
            "/garden > secrets > KEY",
        ] {
            assert!(says.contains(line), "{line} in {says}");
        }
        assert!(!says.contains("hunter"), "{says}");
    }

    #[test]
    fn many_lines_are_all_on_the_page_and_a_name_cannot_look_like_another_line() {
        let tools: Vec<String> = (10..30).map(|at| format!(r#""tool-{at}": "freely""#)).collect();
        let outside = format!(r#"{{"general": {{"tools": {{"a\nb\u202e": "freely", {}}}}}}}"#, tools.join(", "));
        let differs = Folder::new(&[(OUTSIDE, &outside)]).read().differs().unwrap().clone();
        assert!(differs.says.contains("13 more"), "{}", differs.says);
        assert_eq!(differs.listed().len(), 21);
        assert!(differs.lines[0].contains(r"a\nb\u{202e}"), "{}", differs.lines[0]);
    }

    #[test]
    fn a_broken_file_is_said_without_what_is_in_it() {
        let broken = r#"{"general": {"secrets": {"A": "hunter2"}}}"#;
        for (files, wanted) in [
            (vec![(NAME, broken)], "agents can't run commands"),
            (vec![(NAME, NEVER), (LAST, NEVER), (OUTSIDE, broken)], "nothing was taken over"),
        ] {
            let folder = Folder::new(&files);
            let file = folder.read();
            let differs = file.differs().unwrap();
            assert!(differs.says.contains(wanted) && differs.says.contains("has a mistake in it"), "{}", differs.says);
            assert!(!differs.can_stay && file.outside().is_none() && !differs.says.contains("hunter2"));
        }
    }
}
