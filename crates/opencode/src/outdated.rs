//! Whether a file was changed since an agent asked to change it. OpenCode works out what `write`, `edit` and `patch` put into
//! a file before it asks, and writes that when the person allows it, whatever the file holds by then.
//!
//! The change that it shows has only a few lines around each place. So the files are read when the request is first heard of,
//! and once more right before it is allowed. When the window came later, those lines are all there is to compare with.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use opencode_kit::client::Server;
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::Value;
use types::agents::Refusal;
use types::{Change, Moved};

use crate::calls::refusal;
use crate::files::{self, content, version};

/// What a file holds, by a name for its content. `None`: there is no such file.
type Held = Option<String>;

/// A file that a request would write to or take away, as it is now.
#[derive(Clone, Debug, PartialEq)]
struct Now {
    /// The path in the change. A file that is moved stands there with its new one.
    name: String,
    /// Where it is, from the session's folder.
    path: String,
    held: Held,
    /// Whether it holds the lines that the change starts from.
    fits: bool,
    /// Whether the change says nothing of what is there: it calls the file new, or moves another one to it.
    is_silent: bool,
}

/// What a request would do, as far as its change doesn't say it.
#[derive(Debug, Default)]
struct Looked {
    files: Vec<Now>,
    uncompared: Vec<String>,
    moves: Vec<Moved>,
}

/// What was found out when a request was first heard of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub uncompared: Vec<String>,
    pub moves: Vec<Moved>,
    pub replaces: Vec<String>,
}

/// What is known about the files of requests that wait, by request and by where the file is.
#[derive(Default)]
pub struct Asked {
    /// As they were when the request was first heard of.
    first: Mutex<HashMap<String, BTreeMap<String, Held>>>,
    /// Those that the person was told of last, as they were then.
    told: Mutex<HashMap<String, BTreeMap<String, Held>>>,
}

impl Asked {
    fn first(&self, request: &str) -> BTreeMap<String, Held> {
        self.first.lock().expect("nobody panics while holding it").get(request).cloned().unwrap_or_default()
    }

    /// Whether the person knows all of `files`, as they are now.
    fn is_told(&self, request: &str, files: &BTreeMap<String, Held>) -> bool {
        let told = self.told.lock().expect("nobody panics while holding it");
        told.get(request).is_some_and(|told| files.iter().all(|(path, held)| told.get(path) == Some(held)))
    }

    fn tell(&self, request: &str, files: BTreeMap<String, Held>) {
        self.told.lock().expect("nobody panics while holding it").insert(request.to_owned(), files);
    }

    pub fn forget(&self, request: &str) {
        self.first.lock().expect("nobody panics while holding it").remove(request);
        self.told.lock().expect("nobody panics while holding it").remove(request);
    }
}

/// Remembers the files of the approval `row` of `session` as they are now, unless that was done before.
pub async fn remember(server: &Server, asked: &Asked, session: &str, row: &Value) -> Found {
    let id = row["id"].as_str().unwrap_or_default();
    // Without an answer it is tried again before the request is allowed.
    let Ok(Looked { files, uncompared, moves }) = look(server, session, row).await else { return Found::default() };
    let there = files.iter().filter(|now| now.is_silent && now.held.is_some());
    let mut replaces: Vec<String> = there.map(|now| now.name.clone()).collect();
    replaces.sort();
    replaces.dedup();
    let held = files.into_iter().map(|now| (now.path, now.held)).collect();
    asked.first.lock().expect("nobody panics while holding it").entry(id.to_owned()).or_insert(held);
    Found { uncompared, moves, replaces }
}

/// Refuses to allow `request` when a file isn't as it was. `anyway`: the person knows what they were told.
pub async fn check(server: &Server, asked: &Asked, session: &str, request: &str, anyway: bool) -> Result<(), Refusal> {
    let listed = server.get(&format!("/api/session/{session}/permission")).await.map_err(|e| refusal(&e))?;
    let row = listed["data"].as_array().into_iter().flatten().find(|row| row["id"] == *request);
    // It is gone, and the server says so to the answer.
    let Some(row) = row else { return Ok(()) };
    let mut now = look(server, session, row).await.map_err(|e| refusal(&e))?.files;
    let first = asked.first(request);
    now.retain(|now| match first.get(&now.path) {
        // What a silent change replaces was said with the request.
        Some(held) => *held != now.held || !(now.fits || now.is_silent),
        None => !now.fits,
    });
    let changed: BTreeMap<String, Held> = now.iter().map(|now| (now.path.clone(), now.held.clone())).collect();
    if changed.is_empty() || (anyway && asked.is_told(request, &changed)) {
        return Ok(());
    }
    let mut files: Vec<String> = Vec::new();
    for now in now {
        if !files.contains(&now.name) {
            files.push(now.name);
        }
    }
    asked.tell(request, changed);
    let were = if files.len() == 1 { "was" } else { "were" };
    let why = format!("{} {were} changed since the agent asked. Allowing would undo that change.", files.join(" and "));
    Err(Refusal::Outdated { why, files })
}

/// Looks at the files that the approval `row` would change.
async fn look(server: &Server, session: &str, row: &Value) -> Result<Looked, WireError> {
    let changes: Vec<Change> =
        row["metadata"]["files"].as_array().into_iter().flatten().filter_map(files::change).collect();
    let mut looked = Looked::default();
    if changes.is_empty() {
        return Ok(looked);
    }
    let info = server.get(&format!("/api/session/{session}")).await?["data"].take();
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    // By where the file is that the lines are from. A patch lists it once for each of its parts.
    let mut parts: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut targets: Vec<(String, String)> = Vec::new();
    for Change { path: name, patch, .. } in changes {
        let from = patch.as_deref().and_then(heading).map(|from| inside(directory, from)).unwrap_or(name.clone());
        if from != name {
            targets.push((name.clone(), name.clone()));
            looked.moves.push(Moved { from: from.clone(), to: name.clone() });
        }
        match (patch, parts.iter_mut().find(|(_, path, _)| *path == from)) {
            (Some(patch), Some((_, _, patches))) => patches.push(patch),
            (Some(patch), None) => parts.push((name, from, vec![patch])),
            (None, _) => looked.uncompared.push(name),
        }
    }
    for (name, path, patches) in parts {
        let is_new = patches.first().is_some_and(|patch| patch.contains("\n@@ -0,0 ") || patch.starts_with("@@ -0,0 "));
        match read(server, directory, &path).await? {
            Some(bytes) => {
                let (held, fits) = (bytes.as_deref().map(version), fits(bytes.as_deref(), &patches));
                // A file without anything in it is as good as none.
                let is_silent = is_new && bytes.is_some_and(|bytes| !bytes.is_empty());
                looked.files.push(Now { name, path, held, fits, is_silent });
            }
            None => looked.uncompared.push(name),
        }
    }
    for (name, path) in targets {
        match read(server, directory, &path).await? {
            Some(bytes) => {
                let held = bytes.as_deref().map(version);
                // On some computers a new name that differs only in its capitals is the same file.
                let is_same = looked.files.iter().any(|now| now.path.to_lowercase() == path.to_lowercase());
                if !is_same {
                    looked.files.push(Now { name, path, fits: held.is_none(), held, is_silent: true });
                }
            }
            None => looked.uncompared.push(name),
        }
    }
    looked.uncompared.sort();
    looked.uncompared.dedup();
    Ok(looked)
}

/// What the file `path` of `directory` holds: `Some(None)` when it isn't there, `None` when the server doesn't show it.
async fn read(server: &Server, directory: &str, path: &str) -> Result<Option<Option<Vec<u8>>>, WireError> {
    if path.starts_with('/') {
        return Ok(None);
    }
    match content(server, directory, path).await {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if matches!(error.kind, WireKind::Status { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The path that the heading of `patch` names: where the file is before the change.
fn heading(patch: &str) -> Option<&str> {
    let path = patch.lines().take_while(|line| !line.starts_with("@@")).find_map(|line| line.strip_prefix("--- "))?;
    Some(path.split('\t').next().unwrap_or(path))
}

/// `path` from `directory`, when it is in there.
fn inside(directory: &str, path: &str) -> String {
    let below = path.strip_prefix(directory.trim_end_matches('/')).and_then(|path| path.strip_prefix('/'));
    below.unwrap_or(path).to_owned()
}

/// Whether `bytes` have the lines that `patches` start from, one patch after the other.
fn fits(bytes: Option<&[u8]>, patches: &[String]) -> bool {
    // OpenCode doesn't change what isn't text, so there is nothing to look for.
    let Ok(text) = std::str::from_utf8(bytes.unwrap_or_default()) else { return true };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = lines(text);
    for patch in patches {
        match patched(&lines, patch) {
            Some(next) => lines = next,
            None => return false,
        }
    }
    true
}

fn lines(text: &str) -> Vec<&str> {
    if text.is_empty() { Vec::new() } else { text.strip_suffix('\n').unwrap_or(text).split('\n').collect() }
}

/// `lines` with the `patch` in them. `None`: it starts from others.
fn patched<'a>(lines: &[&'a str], patch: &'a str) -> Option<Vec<&'a str>> {
    let mut all: Vec<&str> = Vec::new();
    let mut at = 0;
    let mut is_inside = false;
    for line in patch.lines_with_returns() {
        if let Some(place) = line.strip_prefix("@@ -") {
            let (start, count) = place.split_once(' ')?.0.split_once(',').unwrap_or((place.split_once(' ')?.0, "1"));
            let (start, count): (usize, usize) = (start.parse().ok()?, count.parse().ok()?);
            // A change from an empty file replaces all of it.
            if (start, count) == (0, 0) && !lines.is_empty() {
                return None;
            }
            let begin = if count == 0 { start } else { start.checked_sub(1)? };
            all.extend(lines.get(at..begin)?);
            at = begin;
            is_inside = true;
        } else if !is_inside || line.starts_with('\\') {
        } else if let Some(new) = line.strip_prefix('+') {
            all.push(new);
        } else {
            let old = line.strip_prefix([' ', '-']).unwrap_or(line);
            // OpenCode's `patch` leaves out what the lines have in common at their beginning.
            if lines.get(at).is_none_or(|line| line.trim_start() != old.trim_start()) {
                return None;
            }
            all.extend(line.starts_with(' ').then_some(lines[at]));
            at += 1;
        }
    }
    all.extend(&lines[at..]);
    Some(all)
}

trait Lines {
    fn lines_with_returns(&self) -> impl Iterator<Item = &str>;
}

impl Lines for str {
    /// The lines with a `\r` at their end, which belongs to what the file holds.
    fn lines_with_returns(&self) -> impl Iterator<Item = &str> {
        self.strip_suffix('\n').unwrap_or(self).split('\n')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn does(text: &str, patches: &[&str]) -> bool {
        fits(Some(text.as_bytes()), &patches.iter().map(|patch| (*patch).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn a_change_fits_the_file_that_it_was_made_for() {
        let head = "Index: a\n===\n--- a\n+++ a\n";
        let patch = format!("{head}@@ -2,3 +2,4 @@\n two\n-three\n+3\n+3b\n four\n@@ -7,1 +8,1 @@\n-seven\n+7\n");
        let text = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";
        assert!(does(text, &[&patch]));
        assert!(!does(&text.replace("three", "by hand"), &[&patch]));
        assert!(does(&text.replace("t", "\tt"), &[&patch]), "shown without what is before the lines");
        assert!(!does(&format!("new\n{text}"), &[&patch]), "everything moved");
        assert!(!does(&text.replace("six\n", ""), &[&patch]));
        assert!(!does("", &[&patch]));
        assert!(!fits(None, std::slice::from_ref(&patch)), "it was deleted");
        // The second part starts from what the first one left.
        let second = format!("{head}@@ -3,2 +3,1 @@\n-3\n-3b\n+drei\n");
        assert!(does(text, &[&patch, &second]) && !does(text, &[&second]));
    }

    #[test]
    fn ends_of_lines_and_of_files_do_not_matter_where_they_need_not() {
        let patch = "@@ -1,2 +1,2 @@\n-one\r\n+1\r\n two\r\n";
        assert!(does("one\r\ntwo\r\n", &[patch]) && !does("one\ntwo\n", &[patch]));
        let patch = "@@ -1,1 +1,1 @@\n-one\n\\ No newline at end of file\n+1\n\\ No newline at end of file\n";
        assert!(does("one", &[patch]) && does("\u{feff}one", &[patch]));
        let new = "--- a\n+++ a\n@@ -0,0 +1,2 @@\n+one\n+two\n";
        assert!(does("", &[new]) && fits(None, &[new.to_owned()]) && !does("somebody else's\n", &[new]));
        assert!(does("anything", &["Index: a\n--- a\n+++ a\n"]), "it changes nothing");
        assert!(fits(Some(&[0xff, 0xfe]), &[new.to_owned()]), "no text");
    }
}
