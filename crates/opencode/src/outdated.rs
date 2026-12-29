//! Whether a file was changed since an agent asked to change it. OpenCode works out what `write`, `edit` and `patch` put into
//! a file before it asks, and writes that when the person allows it, whatever the file holds by then.
//!
//! The change that it shows has only a few lines around each place. So the files are read when the request is first heard of,
//! and once more right before it is allowed. When the window came later, those lines are all there is to compare with as well.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use opencode_kit::client::Server;
use opencode_kit::integration::location_query;
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::Value;
use types::agents::Refusal;
use types::{Answer, Change, Moved};

use crate::approvals::folder;
use crate::calls::refusal;
use crate::files::{self, content, version};

/// What is at a path.
#[derive(Clone, Debug, PartialEq)]
enum Held {
    Nothing,
    /// A name for the content.
    Content(String),
    /// Something that the server doesn't show: it is outside the session's folder, for example, or too large.
    Hidden,
    /// Nobody can tell whether anything is there.
    Unknown,
}

/// A file that a request would write to or take away, as it is now.
#[derive(Clone, Debug, PartialEq)]
struct Now {
    /// The path in the change, or where a moved file is now.
    name: String,
    /// Where it is, from the session's folder.
    path: String,
    held: Held,
    /// Whether the change calls it new, or moves another one to it.
    is_new: bool,
    /// Whether it holds the lines that the change starts from, as far as anybody can tell.
    fits: bool,
}

impl Now {
    /// Whether the server says what is there. That there is no file can't be when the change starts from one: the server
    /// says so of a link that leads out of the folder, too.
    fn is_seen(&self) -> bool {
        match self.held {
            Held::Content(_) => true,
            Held::Nothing => self.is_new,
            Held::Hidden | Held::Unknown => false,
        }
    }

    /// Whether something would be replaced without the change saying so. A file without anything in it is as good as none.
    fn is_replaced(&self) -> bool {
        self.is_new
            && match &self.held {
                Held::Content(name) => *name != version(&[]),
                Held::Hidden => true,
                Held::Nothing | Held::Unknown => false,
            }
    }
}

/// What a request would do, as far as its change doesn't say it.
#[derive(Debug, Default)]
struct Looked {
    files: Vec<Now>,
    /// Those where the server doesn't say what would change.
    unknown: Vec<String>,
    moves: Vec<Moved>,
}

/// What was found out when a request was first heard of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub uncompared: Vec<String>,
    pub moves: Vec<Moved>,
    pub replaces: Vec<String>,
}

/// A request's files as they were when it was first heard of, by where they are.
#[derive(Clone)]
struct First {
    files: BTreeMap<String, Held>,
    /// Whether that was the moment when the agent asked. Otherwise they may have been changed before.
    in_time: bool,
}

/// What is known about the files of requests that wait, by request.
#[derive(Default)]
pub struct Asked {
    first: Mutex<HashMap<String, (First, Found)>>,
    /// Those that the person was told of last, as they were then.
    told: Mutex<HashMap<String, BTreeMap<String, Held>>>,
}

impl Asked {
    fn first(&self, request: &str) -> Option<(First, Found)> {
        self.first.lock().expect("nobody panics while holding it").get(request).cloned()
    }

    /// Whether the person knows all of `files`, as they are now.
    fn is_told(&self, request: &str, files: &BTreeMap<String, Held>) -> bool {
        let told = self.told.lock().expect("nobody panics while holding it");
        told.get(request).is_some_and(|told| files.iter().all(|(path, held)| told.get(path) == Some(held)))
    }

    /// Returns whether the person was told of other changes before.
    fn tell(&self, request: &str, files: BTreeMap<String, Held>) -> bool {
        let mut told = self.told.lock().expect("nobody panics while holding it");
        let before = told.insert(request.to_owned(), files);
        before.is_some_and(|before| Some(&before) != told.get(request))
    }

    pub fn forget(&self, request: &str) {
        self.first.lock().expect("nobody panics while holding it").remove(request);
        self.told.lock().expect("nobody panics while holding it").remove(request);
    }
}

/// `names` in their order, each once.
fn each(names: impl Iterator<Item = String>) -> Vec<String> {
    names.collect::<BTreeSet<_>>().into_iter().collect()
}

/// Remembers the files of the approval `row` of `session` as they are now, unless that was done before. `in_time`: the
/// agent asks this moment.
pub async fn remember(server: &Server, asked: &Asked, session: &str, row: &Value, in_time: bool) -> Found {
    let id = row["id"].as_str().unwrap_or_default();
    if let Some((_, found)) = asked.first(id) {
        return found;
    }
    let Ok(Looked { files, unknown, moves }) = look(server, session, row).await else {
        // It is looked at once more before the request is allowed.
        let uncompared = each(changes(row).into_iter().map(|change| change.path));
        return Found { uncompared, ..Found::default() };
    };
    // Of one that was there before anybody looked, only the lines around each change can be compared.
    let is_known = |now: &&Now| now.is_seen() && (in_time || now.held == Held::Nothing);
    let doubtful = files.iter().filter(|now| !is_known(now)).map(|now| now.name.clone());
    let found = Found {
        uncompared: each(unknown.into_iter().chain(doubtful)),
        moves,
        replaces: each(files.iter().filter(|now| now.is_replaced()).map(|now| now.name.clone())),
    };
    let files = files.into_iter().filter(Now::is_seen).map(|now| (now.path, now.held)).collect();
    let mut first = asked.first.lock().expect("nobody panics while holding it");
    first.entry(id.to_owned()).or_insert((First { files, in_time }, found)).1.clone()
}

/// Refuses to give `answer`, which allows `request`, when a file isn't as it was.
pub async fn check(
    server: &Server,
    asked: &Asked,
    session: &str,
    request: &str,
    answer: &Answer,
) -> Result<(), Refusal> {
    let listed = server.get(&format!("/api/session/{session}/permission")).await.map_err(|e| refusal(&e))?;
    let row = listed["data"].as_array().into_iter().flatten().find(|row| row["id"] == *request);
    // It is gone, and the server says so to the answer.
    let Some(row) = row else { return Ok(()) };
    let changed = changed(server, asked, session, row).await.map_err(|e| refusal(&e))?;
    let held: BTreeMap<String, Held> = changed.iter().map(|now| (now.path.clone(), now.held.clone())).collect();
    if !changed.is_empty() && !(*answer == Answer::Anyway && asked.is_told(request, &held)) {
        let again = if asked.tell(request, held) { "changed again" } else { "changed" };
        let files = names(changed);
        let why = format!("{} {again} since the agent asked. Allowing would undo that change.", were(&files));
        return Err(Refusal::Outdated { why, files });
    }
    if *answer == Answer::Always { check_others(server, asked, session, request).await } else { Ok(()) }
}

/// "Always" allows every other change that waits in the same folder too, without another question.
async fn check_others(server: &Server, asked: &Asked, session: &str, request: &str) -> Result<(), Refusal> {
    let info = server.get(&format!("/api/session/{session}")).await.map_err(|e| refusal(&e))?;
    let query = location_query(info["data"]["location"]["directory"].as_str());
    let listed = server.get(&format!("/api/permission/request{query}")).await.map_err(|e| refusal(&e))?;
    let rows = listed["data"].as_array().into_iter().flatten();
    let mut files = Vec::new();
    for row in rows.filter(|row| row["action"] == "edit" && row["id"] != *request) {
        let of = row["sessionID"].as_str().unwrap_or_default();
        files.extend(names(changed(server, asked, of, row).await.map_err(|e| refusal(&e))?));
    }
    let files = each(files.into_iter());
    if files.is_empty() {
        return Ok(());
    }
    Err(Refusal::Changed(format!(
        "\"Always\" would also allow another change that waits, and {} changed since the agent asked for that one. So \
         nothing was allowed. Allow this one once, or answer the other one first.",
        were(&files)
    )))
}

fn were(files: &[String]) -> String {
    format!("{} {}", files.join(" and "), if files.len() == 1 { "was" } else { "were" })
}

/// The names of `files` in their order, each once.
fn names(files: Vec<Now>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for now in files {
        if !names.contains(&now.name) {
            names.push(now.name);
        }
    }
    names
}

/// The files of the approval `row` that aren't as they were when the agent asked.
async fn changed(server: &Server, asked: &Asked, session: &str, row: &Value) -> Result<Vec<Now>, WireError> {
    let mut files = look(server, session, row).await?.files;
    let first = asked.first(row["id"].as_str().unwrap_or_default()).map(|(first, _)| first);
    // What a change replaces without saying so was said with the request, when that was looked at.
    let is_expected = |now: &Now| now.fits || (first.is_some() && now.is_replaced());
    files.retain(|now| match first.as_ref().and_then(|first| Some((first.files.get(&now.path)?, first.in_time))) {
        Some((held, in_time)) => *held != now.held || !(in_time || is_expected(now)),
        None => !is_expected(now),
    });
    Ok(files)
}

/// What the approval `row` would change.
fn changes(row: &Value) -> Vec<Change> {
    row["metadata"]["files"].as_array().into_iter().flatten().filter_map(files::change).collect()
}

/// Looks at the files that the approval `row` would change.
async fn look(server: &Server, session: &str, row: &Value) -> Result<Looked, WireError> {
    let changes = changes(row);
    let mut looked = Looked::default();
    if changes.is_empty() {
        return Ok(looked);
    }
    let info = server.get(&format!("/api/session/{session}")).await?["data"].take();
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    // By where the file is that the lines are from. A patch lists it once for each of its parts.
    let mut parts: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut targets: Vec<(String, String)> = Vec::new();
    // Where an earlier part of the change moved a file from or to. What is there then is its own work.
    let mut own: HashSet<String> = HashSet::new();
    for Change { path: name, patch, .. } in changes {
        let to = inside(directory, &name);
        let from = patch.as_deref().and_then(heading).map_or_else(|| to.clone(), |from| inside(directory, from));
        let is_own = own.contains(&from);
        // Where a file is that is moved, and not where it isn't yet.
        let shown = if from == to { name.clone() } else { from.clone() };
        if from != to {
            looked.moves.push(Moved { from: from.clone(), to: name.clone() });
            if !own.contains(&to) {
                targets.push((name.clone(), to.clone()));
            }
            own.extend([from.clone(), to]);
        }
        match (patch, parts.iter_mut().find(|(_, path, _)| *path == from)) {
            (None, _) => looked.unknown.push(name),
            (Some(_), _) if is_own => {}
            (Some(patch), Some((_, _, patches))) => patches.push(patch),
            (Some(patch), None) => parts.push((shown, from, vec![patch])),
        }
    }
    for (name, path, patches) in parts {
        let is_new = patches.first().is_some_and(|patch| patch.contains("\n@@ -0,0 ") || patch.starts_with("@@ -0,0 "));
        let (held, bytes) = read(server, directory, &path).await?;
        // OpenCode doesn't show everything that is there, and a change that starts from a file says that there is one.
        let fits = !matches!(held, Held::Content(_)) || fits(bytes.as_deref(), &patches);
        looked.files.push(Now { name, path, held, is_new, fits });
    }
    for (name, path) in targets {
        // On some computers a new name that differs only in its capitals is the same file.
        if !looked.files.iter().any(|now| now.path.to_lowercase() == path.to_lowercase()) {
            let held = read(server, directory, &path).await?.0;
            let fits = !matches!(held, Held::Content(_));
            looked.files.push(Now { name, path, held, is_new: true, fits });
        }
    }
    // The server says "there is no such file" of a link that leads out of the folder, too, and OpenCode would write there.
    let mut unseen: Vec<&mut Now> =
        looked.files.iter_mut().filter(|now| now.is_new && !matches!(now.held, Held::Content(_))).collect();
    let paths: Vec<&str> = unseen.iter().map(|now| &*now.path).collect();
    let there = files::exist(server, directory, &paths).await?;
    for (now, there) in unseen.iter_mut().zip(there) {
        now.held = there.map_or(Held::Unknown, |there| if there { Held::Hidden } else { Held::Nothing });
        now.fits = there != Some(true);
    }
    Ok(looked)
}

/// What is at `path` of `directory`, with its bytes.
async fn read(server: &Server, directory: &str, path: &str) -> Result<(Held, Option<Vec<u8>>), WireError> {
    if path.starts_with('/') {
        return Ok((Held::Hidden, None));
    }
    match content(server, directory, path).await {
        Ok(Some(bytes)) => Ok((Held::Content(version(&bytes)), Some(bytes))),
        Ok(None) => Ok((Held::Nothing, None)),
        // Otherwise nobody could ever allow it.
        Err(error) if matches!(error.kind, WireKind::Status { .. } | WireKind::TooLarge { .. }) => {
            Ok((Held::Hidden, None))
        }
        Err(error) => Err(error),
    }
}

/// The path that the heading of `patch` names: where the file is before the change.
fn heading(patch: &str) -> Option<&str> {
    let path = patch.lines().take_while(|line| !line.starts_with("@@")).find_map(|line| line.strip_prefix("--- "))?;
    Some(path.split('\t').next().unwrap_or(path))
}

/// `path` from `directory` and without its `..`. The whole path, when it isn't in there.
fn inside(directory: &str, path: &str) -> String {
    let path = folder(directory, path).unwrap_or_else(|| path.to_owned());
    let below = path.strip_prefix(directory.trim_end_matches('/')).and_then(|path| path.strip_prefix('/'));
    below.map(str::to_owned).unwrap_or(path)
}

/// Whether `bytes` have the lines that `patches` start from, one patch after the other. It works on the text as it is: a
/// list of the lines of a large file needs many times its memory.
fn fits(bytes: Option<&[u8]>, patches: &[String]) -> bool {
    // OpenCode doesn't change what isn't text, so there is nothing to look for.
    let Ok(text) = std::str::from_utf8(bytes.unwrap_or_default()) else { return true };
    let mut text = Cow::Borrowed(text.strip_prefix('\u{feff}').unwrap_or(text));
    for patch in patches {
        match patched(&text, patch) {
            Some(next) => text = Cow::Owned(next),
            None => return false,
        }
    }
    true
}

/// Takes the first `count` lines off `text`, with what ends them. The last one of a file may have no end.
fn lines<'a>(text: &mut &'a str, count: usize) -> Option<&'a str> {
    let Some(before) = count.checked_sub(1) else { return Some("") };
    let end = match text.match_indices('\n').nth(before) {
        Some((end, _)) => end + 1,
        None if text.lines().count() == count => text.len(),
        None => return None,
    };
    let (taken, rest) = text.split_at(end);
    *text = rest;
    Some(taken)
}

/// Ends the last line of `text`.
fn end(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
}

/// `text` with the `patch` in it, where every line has an end. `None`: it starts from others.
fn patched(text: &str, patch: &str) -> Option<String> {
    let mut all = String::with_capacity(text.len() + patch.len());
    // What comes after the first `at` lines.
    let (mut rest, mut at) = (text, 0);
    let mut is_inside = false;
    for line in patch.lines_with_returns() {
        if let Some(place) = line.strip_prefix("@@ -") {
            let (start, count) = place.split_once(' ')?.0.split_once(',').unwrap_or((place.split_once(' ')?.0, "1"));
            let (start, count): (usize, usize) = (start.parse().ok()?, count.parse().ok()?);
            // A change from an empty file replaces all of it.
            if (start, count) == (0, 0) && !text.is_empty() {
                return None;
            }
            let begin = if count == 0 { start } else { start.checked_sub(1)? };
            let kept = lines(&mut rest, begin.checked_sub(at)?)?;
            all.push_str(kept);
            end(&mut all);
            at = begin;
            is_inside = true;
        } else if !is_inside || line.starts_with('\\') {
        } else if let Some(new) = line.strip_prefix('+') {
            all.extend([new, "\n"]);
        } else {
            let old = line.strip_prefix([' ', '-']).unwrap_or(line);
            let now = lines(&mut rest, 1)?;
            // OpenCode's `patch` leaves out what the lines have in common at their beginning.
            if now.trim_end_matches('\n').trim_start() != old.trim_start() {
                return None;
            }
            if line.starts_with(' ') {
                all.push_str(now);
                end(&mut all);
            }
            at += 1;
        }
    }
    all.push_str(rest);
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
        // The last line has no end, and more comes after it.
        let more = "@@ -2,0 +3,1 @@\n+three\n";
        let then = "@@ -2,2 +2,1 @@\n-two\n three\n";
        assert!(does("one\ntwo", &[more, then]) && does("one\ntwo\n", &[more, then]) && !does("one\n", &[more]));
        assert!(does("anything", &["Index: a\n--- a\n+++ a\n"]), "it changes nothing");
        assert!(fits(Some(&[0xff, 0xfe]), &[new.to_owned()]), "no text");
    }
}
