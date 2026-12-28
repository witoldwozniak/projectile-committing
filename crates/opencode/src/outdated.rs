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
use types::Change;
use types::agents::Refusal;

use crate::calls::refusal;
use crate::files::{self, content, version};

/// What a file holds, by a name for its content. `None`: there is no such file.
type Held = Option<String>;

/// A file as it is now.
#[derive(Clone, Debug, PartialEq)]
struct Now {
    held: Held,
    /// Whether the lines that the change starts from are where it says.
    fits: bool,
}

/// What is known about the files of requests that wait, by request and path.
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

/// Remembers the files of the approval `row` of `session` as they are now, unless that was done before. Returns those that
/// can't be compared.
pub async fn remember(server: &Server, asked: &Asked, session: &str, row: &Value) -> Vec<String> {
    let id = row["id"].as_str().unwrap_or_default();
    // Without an answer it is tried again before the request is allowed.
    let Ok(now) = look(server, session, row).await else { return Vec::new() };
    let unknown = now.iter().filter(|(_, now)| now.is_none()).map(|(path, _)| path.clone()).collect();
    let held = now.into_iter().filter_map(|(path, now)| Some((path, now?.held))).collect();
    asked.first.lock().expect("nobody panics while holding it").entry(id.to_owned()).or_insert(held);
    unknown
}

/// Refuses to allow `request` when a file isn't as it was. `anyway`: the person knows what they were told.
pub async fn check(server: &Server, asked: &Asked, session: &str, request: &str, anyway: bool) -> Result<(), Refusal> {
    let listed = server.get(&format!("/api/session/{session}/permission")).await.map_err(|e| refusal(&e))?;
    let row = listed["data"].as_array().into_iter().flatten().find(|row| row["id"] == *request);
    // It is gone, and the server says so to the answer.
    let Some(row) = row else { return Ok(()) };
    let now = look(server, session, row).await.map_err(|e| refusal(&e))?;
    let first = asked.first(request);
    let is_other = |path: &str, now: &Now| !now.fits || first.get(path).is_some_and(|held| *held != now.held);
    let changed = now.into_iter().filter_map(|(path, now)| Some((path, now?)));
    let changed: BTreeMap<String, Held> =
        changed.filter(|(path, now)| is_other(path, now)).map(|(path, now)| (path, now.held)).collect();
    if changed.is_empty() || (anyway && asked.is_told(request, &changed)) {
        return Ok(());
    }
    let files: Vec<String> = changed.keys().cloned().collect();
    asked.tell(request, changed);
    let were = if files.len() == 1 { "was" } else { "were" };
    let why = format!("{} {were} changed since the agent asked. Allowing would undo that change.", files.join(" and "));
    Err(Refusal::Outdated { why, files })
}

/// The files that the approval `row` would change, as they are now. `None`: that can't be found out.
async fn look(server: &Server, session: &str, row: &Value) -> Result<BTreeMap<String, Option<Now>>, WireError> {
    let changes = row["metadata"]["files"].as_array().into_iter().flatten().filter_map(files::change);
    // A patch lists a file once for each of its parts.
    let mut patches: BTreeMap<String, Vec<Option<String>>> = BTreeMap::new();
    for Change { path, patch, .. } in changes {
        patches.entry(path).or_default().push(patch);
    }
    let mut found = BTreeMap::new();
    if patches.is_empty() {
        return Ok(found);
    }
    let info = server.get(&format!("/api/session/{session}")).await?["data"].take();
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    for (path, patches) in patches {
        let patches: Option<Vec<String>> = patches.into_iter().collect();
        let now = match patches.filter(|_| !path.starts_with('/')) {
            None => None,
            Some(patches) => match content(server, directory, &path).await {
                Ok(bytes) => Some(Now { fits: fits(bytes.as_deref(), &patches), held: bytes.as_deref().map(version) }),
                // The server answers, but doesn't show this one.
                Err(error) if matches!(error.kind, WireKind::Status { .. }) => None,
                Err(error) => return Err(error),
            },
        };
        found.insert(path, now);
    }
    Ok(found)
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
            if lines.get(at) != Some(&old) {
                return None;
            }
            all.extend(line.starts_with(' ').then_some(old));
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
