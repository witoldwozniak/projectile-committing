//! Finds the files that a step back, or forward again, would overwrite although the person changed them by hand. The server
//! doesn't look: it puts each file back as it was.
//!
//! And finds the files that the agent changed and that wouldn't go back: the server only keeps what Git knows.
//!
//! OpenCode's diffs name Git's hash of a file's content after the change. A file that has another one now was changed
//! since.

use std::collections::{BTreeSet, HashMap, HashSet};

use opencode_kit::client::Server;
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::Value;
use types::agents::Refusal;

use crate::files::content;
use crate::server::encode;

/// How many messages the server gives at once.
const PAGE: usize = 200;

/// The files that would be overwritten although they may hold something of the person's, and those that wouldn't go back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lost {
    /// Changed by hand for sure.
    changed: BTreeSet<String>,
    /// Nobody can tell who changed them.
    unclear: BTreeSet<String>,
    /// The agent changed them, and they stay as they are.
    stays: BTreeSet<String>,
    /// The agent may have changed files, and none goes back.
    nothing: bool,
    /// What each of the first two held when it was looked at. One that the server doesn't let be read isn't here.
    now: HashMap<String, Held>,
}

#[cfg(test)]
impl Lost {
    /// One `file` that was changed by hand and holds `hash`.
    pub fn one(file: &str, hash: &str) -> Lost {
        let now = HashMap::from([(file.to_owned(), Some(hash.to_owned()))]);
        Lost { changed: BTreeSet::from([file.to_owned()]), now, ..Lost::default() }
    }
}

impl Lost {
    /// Whether the person who was told of `named` knows all that would be overwritten or stay: no other file, and none that
    /// holds something else since.
    pub fn is_known(&self, named: &Lost) -> bool {
        let stays = self.stays.is_subset(&named.stays) && (named.nothing || !self.nothing);
        stays
            && self.changed.iter().chain(&self.unclear).all(|file| {
                let was_named = named.changed.contains(file) || named.unclear.contains(file);
                was_named && self.now.get(file) == named.now.get(file)
            })
    }

    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.unclear.is_empty() && self.stays.is_empty() && !self.nothing
    }

    pub fn why(self) -> Refusal {
        let list = |files: &BTreeSet<String>| files.iter().map(String::as_str).collect::<Vec<_>>().join(", ");
        let changed = (!self.changed.is_empty())
            .then(|| format!("This would overwrite what was changed since: {}.", list(&self.changed)));
        let unclear = (!self.unclear.is_empty()).then(|| {
            format!("It would also change files where nobody can tell who changed them last: {}.", list(&self.unclear))
        });
        let why = changed.iter().chain(&unclear).map(String::as_str).collect::<Vec<_>>().join(" ");
        let why = if changed.is_none() { why.replacen("It would also change", "This would change", 1) } else { why };
        let stays = match (self.nothing, self.stays.is_empty()) {
            (true, _) => "No file goes back, because there is no older version of what the agent changed.".to_owned(),
            (false, false) => {
                format!("There is no older version of these files, so they don't go back: {}.", list(&self.stays))
            }
            (false, true) => String::new(),
        };
        let why = format!("{why} {stays}").trim().to_owned();
        Refusal::Overwrites {
            why,
            files: self.changed.into_iter().collect(),
            unclear: self.unclear.into_iter().collect(),
            stays: self.stays.into_iter().collect(),
            nothing: self.nothing,
        }
    }
}

/// What a file holds, by the beginning of Git's hash. `None`: there is no such file.
type Held = Option<String>;

/// What the server says about one file in a diff.
#[derive(Clone, Debug, PartialEq)]
struct Changed {
    before: Held,
    after: Held,
}

/// Whether both are the same content. Git shortens a hash as far as it can.
fn same(a: &Held, b: &Held) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.starts_with(b.as_str()) || b.starts_with(a.as_str()),
        (a, b) => a == b,
    }
}

/// The files that going back to the message `to` would overwrite although the person may have changed them, and those that it
/// would leave as they are.
pub async fn by_rewind(server: &Server, session: &str, to: &str) -> Result<Lost, WireError> {
    let rows = after(server, session, to).await?;
    let info = server.get(&format!("/api/session/{session}")).await?["data"].take();
    let (turns, unclear) = turns(&rows, &info);
    let (stays, nothing) = stays(&rows, &info, &threads(server, &rows, &info).await?);
    let mut lost = Lost { unclear, stays, nothing, ..Lost::default() };
    let mut held: HashMap<String, Held> = HashMap::new();
    for Turn { users, files } in turns.into_iter().filter(|turn| !turn.files.is_empty()) {
        let (Some(first), Some(last)) = (users.first(), users.last()) else {
            // The server has no diff of what no message of the person began.
            lost.unclear.extend(files);
            continue;
        };
        let answer = server.get(&format!("/api/session/{session}/diff?from={first}&to={last}&context=0")).await?;
        let mut changes = changes(&answer["data"]);
        for file in files {
            match (changes.remove(&file), held.get(&file)) {
                (Some(Some(change)), left) => {
                    if left.is_some_and(|left| !same(left, &change.before)) {
                        // It didn't begin with what the turn before had left.
                        lost.changed.insert(file.clone());
                    }
                    held.insert(file, change.after);
                }
                // It ended as it began.
                (None, Some(_)) => {}
                (None, None) | (Some(None), _) => _ = lost.unclear.insert(file),
            }
        }
    }
    // It is back already: then the files hold what that step left.
    held.extend(changes(&info["revert"]["files"]).into_iter().filter_map(|(file, change)| Some((file, change?.after))));
    compare(server, &info, held, lost).await
}

/// The files that going forward again would overwrite, and that were changed since the step back.
pub async fn by_undo(server: &Server, session: &str) -> Result<Lost, WireError> {
    let info = server.get(&format!("/api/session/{session}")).await?["data"].take();
    let (mut held, mut lost) = (HashMap::new(), Lost::default());
    for (file, change) in changes(&info["revert"]["files"]) {
        match change {
            Some(change) => _ = held.insert(file, change.after),
            None => _ = lost.unclear.insert(file),
        }
    }
    compare(server, &info, held, lost).await
}

/// The messages from `to` on, the oldest first.
async fn after(server: &Server, session: &str, to: &str) -> Result<Vec<Value>, WireError> {
    let base = format!("/api/session/{session}/message?limit={PAGE}");
    let mut path = format!("{base}&order=desc");
    let mut found = Vec::new();
    loop {
        let page = server.get(&path).await?;
        let rows = page["data"].as_array().cloned().unwrap_or_default();
        let full = rows.len() == PAGE;
        for row in rows {
            let is_it = row["id"] == *to;
            found.push(row);
            if is_it {
                found.reverse();
                return Ok(found);
            }
        }
        match page["cursor"]["next"].as_str().filter(|_| full) {
            Some(cursor) => path = format!("{base}&cursor={}", encode(cursor)),
            None => {
                found.reverse();
                return Ok(found);
            }
        }
    }
}

/// The work from one rest to the next.
#[derive(Debug, Default, PartialEq)]
struct Turn {
    /// The person's messages in it.
    users: Vec<String>,
    /// What was changed while the agent worked, by path from the root of the repository.
    files: BTreeSet<String>,
}

/// The turns among `rows`, and the files where nobody can tell who changed them: no tool that edits files named them, or
/// something else changed between two steps before the agent changed them again.
fn turns(rows: &[Value], info: &Value) -> (Vec<Turn>, BTreeSet<String>) {
    let mut turns = vec![Turn::default()];
    let mut unclear = BTreeSet::new();
    // How the folder was after the last step, and the files that may have changed since they were touched in this turn.
    let mut end: Option<&str> = None;
    let mut stale: HashSet<&str> = HashSet::new();
    for row in rows {
        let turn = turns.last_mut().expect("it begins with one");
        match row["type"].as_str() {
            Some("idle") => {
                turns.push(Turn::default());
                (end, stale) = (None, HashSet::new());
            }
            Some("user") => turn.users.extend(row["id"].as_str().map(str::to_owned)),
            Some("assistant") => {
                let snapshot = &row["snapshot"];
                if end.is_some_and(|end| snapshot["start"].as_str().is_some_and(|start| start != end)) {
                    let known = rows.iter().take_while(|other| other["id"] != row["id"]);
                    stale.extend(known.flat_map(touched).filter(|file| turn.files.contains(*file)));
                }
                end = snapshot["end"].as_str().or(end);
                let named = named(row, info);
                for file in touched(row) {
                    if stale.contains(file) || !named.contains(file) {
                        unclear.insert(file.to_owned());
                    }
                    turn.files.insert(file.to_owned());
                }
            }
            _ => {}
        }
    }
    (turns, unclear)
}

/// What a thread did since the message that the person goes back to, with what the server says about its session.
type Thread = (Vec<Value>, Value);

/// The files that the agent or its `threads` changed, and that the server never saw change in a step of the agent itself. A
/// tool names them, but they are outside of what the server watches with Git: ignored, in a repository inside of this one,
/// or in a folder without Git. Or a thread changed them, which has steps of its own, and those don't go back. And whether no
/// file goes back although some may have been changed.
fn stays(rows: &[Value], info: &Value, threads: &[Thread]) -> (BTreeSet<String>, bool) {
    let steps =
        |rows: &'_ [Value]| -> Vec<Value> { rows.iter().filter(|row| row["type"] == "assistant").cloned().collect() };
    let own = steps(rows);
    let seen: HashSet<&str> = own.iter().flat_map(touched).collect();
    let theirs: Vec<(Vec<Value>, &Value)> = threads.iter().map(|(rows, info)| (steps(rows), info)).collect();
    let named_by = own.iter().flat_map(|row| named(row, info));
    let theirs_named = theirs.iter().flat_map(|(rows, info)| {
        rows.iter().flat_map(|row| named(row, info).into_iter().chain(touched(row).map(str::to_owned)))
    });
    let stays: BTreeSet<String> = named_by.chain(theirs_named).filter(|file| !seen.contains(file.as_str())).collect();
    // Without Git the server doesn't look at the folder at all, and nobody knows what a command did. Also one that was
    // stopped, which counts as an error, may have changed something.
    let looked = own.iter().any(|row| row["snapshot"].is_object());
    let ran = || {
        own.iter().chain(theirs.iter().flat_map(|(rows, _)| rows)).flat_map(tools).any(|tool| tool["name"] == "shell")
    };
    let nothing = seen.is_empty() && (!stays.is_empty() || !looked && ran());
    (stays, nothing)
}

/// The threads that were given work in `rows`, and theirs, with what they did since then. One that works in another folder,
/// such as a copy of the project, has nothing to do with the files here.
async fn threads(server: &Server, rows: &[Value], info: &Value) -> Result<Vec<Thread>, WireError> {
    let since = rows.first().and_then(|row| row["time"]["created"].as_i64()).unwrap_or(0);
    let named = |rows: &[Value]| -> Vec<String> {
        let calls = rows.iter().flat_map(tools).filter(|tool| tool["name"] == "subagent");
        calls.filter_map(|tool| tool["state"]["metadata"]["sessionID"].as_str().map(str::to_owned)).collect()
    };
    let (mut found, mut known) = (Vec::new(), HashSet::new());
    let mut next = named(rows);
    while let Some(id) = next.pop() {
        if !known.insert(id.clone()) {
            continue;
        }
        let session = match server.get(&format!("/api/session/{id}")).await {
            Ok(mut answer) => answer["data"].take(),
            // It was deleted, so nobody knows what it did.
            Err(error) if matches!(error.kind, WireKind::Status { .. }) => continue,
            Err(error) => return Err(error),
        };
        // All of them: none has an empty id.
        let mut theirs = after(server, &id, "").await?;
        theirs.retain(|row| row["time"]["created"].as_i64().is_none_or(|created| created >= since));
        next.extend(named(&theirs));
        if session["location"]["directory"] == info["location"]["directory"] {
            found.push((theirs, session));
        }
    }
    Ok(found)
}

/// The calls of tools in the step `row`.
fn tools(row: &Value) -> impl Iterator<Item = &Value> {
    row["content"].as_array().into_iter().flatten().filter(|part| part["type"] == "tool")
}

/// The files that changed while the step `row` ran.
fn touched(row: &Value) -> impl Iterator<Item = &str> {
    row["snapshot"]["files"].as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// The tools that change the files they name, and no others.
pub const EDITS: [&str; 4] = ["edit", "write", "patch", "apply_patch"];

/// The files that the step `row` changed with tools that say so, by path from the root of the repository.
fn named(row: &Value, info: &Value) -> HashSet<String> {
    let directory = info["location"]["directory"].as_str().unwrap_or_default().trim_end_matches('/');
    let below = info["subpath"].as_str().unwrap_or_default().trim_matches('/');
    let root = directory.strip_suffix(below).unwrap_or(directory).trim_end_matches('/');
    let place = |path: &str| {
        if let Some(path) = path.strip_prefix(root).and_then(|path| path.strip_prefix('/')) {
            return path.to_owned();
        }
        let path = path.trim_start_matches("./");
        if below.is_empty() { path.to_owned() } else { format!("{below}/{path}") }
    };
    let edits = tools(row).filter(|tool| tool["name"].as_str().is_some_and(|name| EDITS.contains(&name)));
    // One that failed or was refused changed nothing.
    let edits = edits.filter(|tool| tool["state"]["status"] != "error");
    let paths = edits.flat_map(|tool| {
        let files = tool["state"]["metadata"]["files"].as_array().into_iter().flatten().map(|file| &file["file"]);
        files.chain([&tool["state"]["input"]["path"]]).filter_map(Value::as_str)
    });
    paths.map(place).collect()
}

/// What the diffs `files` say about each file. `None`: they don't name its content, or it is a link.
fn changes(files: &Value) -> HashMap<String, Option<Changed>> {
    let files = files.as_array().into_iter().flatten();
    let changes = files.filter_map(|file| {
        let change = file["patch"].as_str().and_then(contents);
        Some((file["file"].as_str()?.to_owned(), change))
    });
    changes.collect()
}

/// The contents before and after, from Git's line `index 7fc45da..8d06050 100644`.
fn contents(patch: &str) -> Option<Changed> {
    let head: Vec<&str> = patch.lines().take_while(|line| !line.starts_with("@@")).collect();
    if head.iter().any(|line| line.ends_with(" 120000")) {
        return None;
    }
    let line = head.iter().find_map(|line| line.strip_prefix("index "))?;
    let (before, after) = line.split_once("..")?;
    let held = |hash: &str| {
        let is_hash = hash.len() >= 7 && hash.chars().all(|c| c.is_ascii_hexdigit());
        is_hash.then(|| (!hash.chars().all(|c| c == '0')).then(|| hash.to_owned()))
    };
    Some(Changed { before: held(before)?, after: held(after.split(' ').next()?)? })
}

/// Adds those of `held` to `lost` that hold something else now.
async fn compare(
    server: &Server,
    info: &Value,
    held: HashMap<String, Held>,
    mut lost: Lost,
) -> Result<Lost, WireError> {
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    let below = info["subpath"].as_str().filter(|path| !path.is_empty()).map(|path| format!("{path}/"));
    // Git may keep another content than the one on the disk.
    let attributes = content(server, directory, ".gitattributes").await?.unwrap_or_default();
    let converts = String::from_utf8_lossy(&attributes);
    let converts = ["filter=", "ident", "encoding"].iter().any(|word| converts.contains(word));
    for (file, held) in held {
        // The names begin at the root of the repository, and the server reads from the session's folder.
        let path = below.as_ref().map_or(Some(file.as_str()), |below| file.strip_prefix(below.as_str()));
        let Some(path) = path else {
            lost.unclear.insert(file);
            continue;
        };
        let now = content(server, directory, path).await?;
        let is_same = match &now {
            Some(now) => same(&held, &Some(blob(now))) || same(&held, &Some(blob(&without_returns(now)))),
            None => held.is_none(),
        };
        lost.now.insert(file.clone(), now.as_deref().map(blob));
        if !is_same {
            if converts {
                lost.unclear.insert(file)
            } else {
                lost.changed.insert(file)
            };
        }
    }
    // What nobody can tell isn't certain.
    lost.changed.retain(|file| !lost.unclear.contains(file));
    let Lost { changed, unclear, now, .. } = &mut lost;
    now.retain(|file, _| changed.contains(file) || unclear.contains(file));
    for file in changed.iter().chain(&*unclear) {
        let path = below.as_ref().map_or(Some(file.as_str()), |below| file.strip_prefix(below.as_str()));
        let Some(path) = path.filter(|_| !now.contains_key(file)) else { continue };
        match content(server, directory, path).await {
            Ok(held) => _ = now.insert(file.clone(), held.as_deref().map(blob)),
            // The server answers, but doesn't show this one: a link that leads out of the folder, for example.
            Err(error) if matches!(error.kind, WireKind::Status { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(lost)
}

/// `bytes` with the ends of lines that Git keeps when it's told to convert them.
fn without_returns(bytes: &[u8]) -> Vec<u8> {
    let ends = |at: usize| bytes[at] == b'\r' && bytes.get(at + 1) == Some(&b'\n');
    (0..bytes.len()).filter(|at| !ends(*at)).map(|at| bytes[at]).collect()
}

/// The hash that Git gives a file with this content.
fn blob(bytes: &[u8]) -> String {
    let whole = [format!("blob {}\0", bytes.len()).as_bytes(), bytes].concat();
    sha1(&whole).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// SHA-1 (RFC 3174), because Git names contents by it. Nothing here is protected by it.
fn sha1(bytes: &[u8]) -> [u8; 20] {
    let mut whole = bytes.to_vec();
    whole.push(0x80);
    whole.resize(whole.len().next_multiple_of(64), 0);
    if whole.len() - bytes.len() < 9 {
        whole.resize(whole.len() + 64, 0);
    }
    let end = whole.len() - 8;
    whole[end..].copy_from_slice(&(bytes.len() as u64 * 8).to_be_bytes());
    let mut state = [0x6745_2301_u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    for block in whole.as_chunks::<64>().0 {
        let mut words = [0_u32; 80];
        for (word, four) in words.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*four);
        }
        for at in 16..80 {
            words[at] = (words[at - 3] ^ words[at - 8] ^ words[at - 14] ^ words[at - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (at, word) in words.iter().enumerate() {
            let (mix, add) = match at {
                0..20 => ((b & c) | (!b & d), 0x5a82_7999),
                20..40 => (b ^ c ^ d, 0x6ed9_eba1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6_u32),
            };
            let next = a.rotate_left(5).wrapping_add(mix).wrapping_add(e).wrapping_add(add).wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (sum, new) in state.iter_mut().zip([a, b, c, d, e]) {
            *sum = sum.wrapping_add(new);
        }
    }
    let mut hash = [0; 20];
    hash.as_chunks_mut::<4>().0.iter_mut().zip(state).for_each(|(four, word)| *four = word.to_be_bytes());
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_content_has_the_hash_that_git_gives_it() {
        // `printf … | git hash-object --stdin`
        assert_eq!(blob(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        // Every length around the end of a block.
        for length in 40..140 {
            let bytes = vec![b'x'; length];
            let mut git = std::process::Command::new("git")
                .args(["hash-object", "--stdin"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            std::io::Write::write_all(&mut git.stdin.take().unwrap(), &bytes).unwrap();
            let said = String::from_utf8(git.wait_with_output().unwrap().stdout).unwrap();
            assert_eq!(blob(&bytes), said.trim(), "{length} bytes");
        }
    }

    #[test]
    fn a_diff_says_what_a_file_held_before_and_after_it() {
        let held = |hash: &str| Some(hash.to_owned());
        let patch =
            "diff --git a/a b/a\nindex 7fc45da..8d06050 100644\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-index 1..2\n+b\n";
        assert_eq!(contents(patch), Some(Changed { before: held("7fc45da"), after: held("8d06050") }));
        let new = "new file mode 100644\nindex 0000000..8d06050\n@@ -0,0 +1 @@\n+b\n";
        assert_eq!(contents(new), Some(Changed { before: None, after: held("8d06050") }));
        assert_eq!(contents("new file mode 120000\nindex 0000000..5d9c6cc\n@@ -0,0 +1 @@\n+a"), None, "a link");
        assert_eq!(contents("--- a\n+++ b\n@@ -1 +1 @@\n+index 1111111..2222222\n"), None);
        assert!(same(&held("7fc45da"), &held("7fc45da12")) && !same(&held("7fc45da"), &None));
    }

    fn step(id: &str, start: &str, end: &str, files: &[&str], tool: (&str, &str)) -> Value {
        let content = json!([{"type": "tool", "name": tool.0, "state": {"input": {"path": tool.1}}}]);
        json!({"type": "assistant", "id": id, "content": content,
            "snapshot": {"start": start, "end": end, "files": files}})
    }

    #[test]
    fn a_turn_goes_from_one_rest_to_the_next() {
        let user = |id: &str| json!({"type": "user", "id": id});
        let idle = json!({"type": "idle"});
        let rows = [
            user("a"),
            step("1", "x", "y", &["1"], ("write", "1")),
            user("b"),
            step("2", "y", "z", &["2"], ("edit", "/work/2")),
            idle.clone(),
            step("3", "q", "r", &["3"], ("write", "3")),
            idle,
        ];
        let (turns, unclear) = turns(&rows, &json!({"location": {"directory": "/work"}}));
        assert_eq!((turns[0].users.len(), turns[0].files.len()), (2, 2), "one that was sent in between belongs to it");
        assert_eq!((turns[1].users.len(), turns[1].files.len()), (0, 1));
        assert!(unclear.is_empty(), "{unclear:?}");
    }

    #[test]
    fn only_a_tool_that_names_a_file_says_who_changed_it() {
        let info = json!({"location": {"directory": "/work/sub"}, "subpath": "sub"});
        let unclear = |rows: &[Value]| turns(rows, &info).1.into_iter().collect::<Vec<_>>();
        assert_eq!(unclear(&[step("1", "x", "y", &["sub/a"], ("write", "a"))]), [""; 0]);
        assert_eq!(unclear(&[step("1", "x", "y", &["b"], ("write", "/work/b"))]), [""; 0]);
        assert_eq!(unclear(&[step("1", "x", "y", &["sub/a", "sub/own"], ("write", "a"))]), ["sub/own"]);
        assert_eq!(unclear(&[step("1", "x", "y", &["sub/a"], ("shell", "a"))]), ["sub/a"]);
        // Something changed between the steps, and the second one touched the file again.
        let write = |id, start, end, file| step(id, start, end, &[file], ("write", "/work/a"));
        assert_eq!(unclear(&[write("1", "x", "y", "a"), write("2", "y", "z", "a")]), [""; 0]);
        assert_eq!(unclear(&[write("1", "x", "y", "a"), write("2", "other", "z", "a")]), ["a"]);
    }

    /// As the server tells it: an ignored file, one in a repository inside of this one, and a folder without Git.
    #[test]
    fn what_the_server_never_saw_change_does_not_go_back() {
        let info = json!({"location": {"directory": "/work"}});
        let found = |rows: &[Value]| {
            let (files, nothing) = stays(rows, &info, &[]);
            (files.into_iter().collect::<Vec<_>>().join(" "), nothing)
        };
        let known = step("1", "x", "y", &["a"], ("write", "a"));
        let ignored = step("2", "y", "y", &[], ("write", "/work/local.env"));
        let inner = step("3", "y", "y", &[], ("edit", "inner/b"));
        assert_eq!(found(&[known.clone(), ignored.clone(), inner]), ("inner/b local.env".into(), false));
        assert_eq!(
            found(&[known.clone(), step("2", "y", "y", &[], ("write", "a"))]),
            (String::new(), false),
            "seen before"
        );
        assert_eq!(found(&[known]), (String::new(), false));
        assert_eq!(found(std::slice::from_ref(&ignored)), ("local.env".into(), true));
        // Without Git there is nothing that the server looked at.
        let without = |tool: &str, status: &str| {
            let mut row = step("1", "", "", &[], (tool, "a"));
            row["snapshot"] = Value::Null;
            row["content"][0]["state"]["status"] = status.into();
            row
        };
        assert_eq!(found(&[without("write", "completed")]), ("a".into(), true));
        assert_eq!(found(&[without("write", "error")]), (String::new(), false), "it changed nothing");
        assert_eq!(found(&[without("shell", "completed")]), (String::new(), true), "nobody knows what it did");
        assert_eq!(found(&[without("shell", "error")]), (String::new(), true), "it was stopped halfway");
        assert_eq!(found(&[without("read", "completed")]), (String::new(), false));
        assert_eq!(found(&[step("1", "x", "x", &[], ("shell", ""))]), (String::new(), false), "the server looked");
        // A thread has steps of its own. What a step of the agent saw too goes back with that.
        let thread = |rows: Vec<Value>| [(rows, info.clone())];
        let both = |rows: &[Value], theirs: Vec<Value>| {
            let (files, nothing) = stays(rows, &info, &thread(theirs));
            (files.into_iter().collect::<Vec<_>>().join(" "), nothing)
        };
        let own = step("1", "x", "y", &["a", "seen"], ("write", "a"));
        let theirs = ["seen", "b", "made by a command"].map(|file| step("2", "x", "y", &[file], ("shell", "")));
        assert_eq!(both(std::slice::from_ref(&own), theirs.to_vec()), ("b made by a command".into(), false));
        assert_eq!(both(&[], vec![without("shell", "completed")]), (String::new(), true), "without Git");
        // Whoever was told of one file wasn't told of another, nor that nothing goes back.
        let lost = |files: &[&str], nothing| Lost {
            stays: files.iter().map(|file| (*file).to_owned()).collect(),
            nothing,
            ..Lost::default()
        };
        assert!(lost(&["a"], false).is_known(&lost(&["a", "b"], false)) && !lost(&["a"], false).is_empty());
        assert!(!lost(&["a", "c"], false).is_known(&lost(&["a"], false)));
        assert!(!lost(&["a"], true).is_known(&lost(&["a"], false)) && !lost(&[], true).is_empty());
    }

    #[test]
    fn only_what_is_certain_is_called_changed_by_hand() {
        let lost = |changed: &[&str], unclear: &[&str]| {
            let owned = |all: &[&str]| all.iter().map(|file| (*file).to_owned()).collect();
            match (Lost { changed: owned(changed), unclear: owned(unclear), ..Lost::default() }).why() {
                Refusal::Overwrites { why, files, unclear, .. } => (why, files, unclear),
                other => panic!("{other:?}"),
            }
        };
        let (why, files, unclear) = lost(&[], &["a"]);
        assert_eq!(why, "This would change files where nobody can tell who changed them last: a.");
        assert_eq!((files.len(), unclear.len()), (0, 1));
        let (why, files, unclear) = lost(&["b"], &["a"]);
        assert!(why.starts_with("This would overwrite what was changed since: b. It would also change files"), "{why}");
        assert_eq!((files.len(), unclear.len()), (1, 1));
    }

    #[test]
    fn only_what_was_named_and_holds_the_same_is_known() {
        let lost = |changed: &[&str], unclear: &[&str], now: &[(&str, Option<&str>)]| {
            let owned = |all: &[&str]| all.iter().map(|file| (*file).to_owned()).collect();
            let now = now.iter().map(|(file, held)| ((*file).to_owned(), held.map(str::to_owned))).collect();
            Lost { changed: owned(changed), unclear: owned(unclear), now, ..Lost::default() }
        };
        let named = lost(&["a"], &["b"], &[("a", Some("1")), ("b", None)]);
        assert!(named.is_known(&named));
        assert!(lost(&["a"], &[], &[("a", Some("1"))]).is_known(&named), "fewer than named");
        assert!(Lost::default().is_known(&Lost::default()));
        assert!(!named.is_known(&Lost::default()), "nothing was named");
        assert!(!lost(&["a"], &["c"], &[("a", Some("1"))]).is_known(&named), "one that wasn't named");
        assert!(!lost(&["a"], &[], &[("a", Some("2"))]).is_known(&named), "it holds something else");
        assert!(!lost(&["a"], &[], &[("a", None)]).is_known(&named), "it was deleted");
        assert!(!lost(&[], &["b"], &[("b", Some("1"))]).is_known(&named), "it is there again");
    }

    #[test]
    fn git_keeps_other_ends_of_lines() {
        assert_eq!(without_returns(b"a\r\nb\rc\r\n"), b"a\nb\rc\n");
    }
}
