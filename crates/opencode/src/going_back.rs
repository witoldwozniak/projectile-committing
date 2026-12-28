//! Finds the files that a step back, or forward again, would overwrite although the person changed them by hand. The server
//! doesn't look: it puts each file back as it was.
//!
//! OpenCode's diffs name Git's hash of a file's content after the change. A file that has another one now was changed
//! since.

use std::collections::{HashMap, HashSet};

use opencode_kit::client::Server;
use opencode_kit::wire_error::WireError;
use serde_json::Value;
use types::agents::Refusal;

use crate::files::content;
use crate::server::encode;

/// How many messages the server gives at once.
const PAGE: usize = 200;

/// The files that would be overwritten although they hold something of the person's.
#[derive(Default)]
pub struct Lost {
    changed: Vec<String>,
    /// Those for which the server doesn't say what the agent left in them.
    unclear: Vec<String>,
}

impl Lost {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.unclear.is_empty()
    }

    pub fn why(self) -> Refusal {
        let changed = (!self.changed.is_empty())
            .then(|| format!("This would overwrite what was changed by hand since: {}.", self.changed.join(", ")));
        let unclear = (!self.unclear.is_empty()).then(|| {
            let files = self.unclear.join(", ");
            format!("OpenCode doesn't say what the agent left in these files, so nobody knows whether they were changed by hand since: {files}.")
        });
        let why = changed.into_iter().chain(unclear).collect::<Vec<_>>().join(" ");
        Refusal::Overwrites { why, files: self.changed.into_iter().chain(self.unclear).collect() }
    }
}

/// What a file should hold now.
#[derive(Clone, Debug, PartialEq)]
enum Held {
    /// The beginning of the hash.
    Hash(String),
    Nothing,
}

/// The files that going back to the message `to` would overwrite, and that were changed since the agent's last change to
/// them. Also those for which the server doesn't say what the agent left.
pub async fn by_rewind(server: &Server, session: &str, to: &str) -> Result<Lost, WireError> {
    let rows = after(server, session, to).await?;
    let mut held: HashMap<String, Option<Held>> = HashMap::new();
    let turns = turns(&rows);
    if let (Some(first), Some(last)) =
        (turns.iter().find_map(|turn| turn.0), turns.iter().rev().find_map(|turn| turn.0))
    {
        let whole = diff(server, session, first, last).await?;
        for (at, (user, files)) in turns.iter().enumerate() {
            for file in files {
                let later = turns[at + 1..].iter().any(|(_, files)| files.contains(file));
                if later {
                    continue;
                }
                // A turn that no person began, after the last that one did, isn't in the server's diffs.
                let begun_after = turns[at..].iter().all(|(user, _)| user.is_none());
                let known = match (whole.get(*file), user) {
                    (Some(known), _) if !begun_after => known.clone(),
                    // It ended as it began, seen from the first message.
                    (None, Some(user)) => diff(server, session, user, user).await?.remove(*file).flatten(),
                    _ => None,
                };
                held.insert((*file).to_owned(), known);
            }
        }
    } else {
        held.extend(turns.iter().flat_map(|(_, files)| files.iter().map(|file| ((*file).to_owned(), None))));
    }
    let info = server.get(&format!("/api/session/{session}")).await?["data"].take();
    // It is back already: then the files hold what that step left.
    held.extend(changes(&info["revert"]["files"]));
    changed(server, &info, held).await
}

/// The files that going forward again would overwrite, and that were changed since the step back.
pub async fn by_undo(server: &Server, session: &str) -> Result<Lost, WireError> {
    let info = server.get(&format!("/api/session/{session}")).await?["data"].take();
    let held = changes(&info["revert"]["files"]);
    changed(server, &info, held).await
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

/// The turns among `rows`: the message of the person that began each, and the files that the agent changed in it.
fn turns(rows: &[Value]) -> Vec<(Option<&str>, HashSet<&str>)> {
    let mut turns: Vec<(Option<&str>, HashSet<&str>)> = vec![(None, HashSet::new())];
    for row in rows {
        let turn = turns.last_mut().expect("it begins with one");
        match row["type"].as_str() {
            Some("idle") => turns.push((None, HashSet::new())),
            Some("user") if turn.0.is_none() => turn.0 = row["id"].as_str(),
            Some("assistant") => {
                let files = row["snapshot"]["files"].as_array().into_iter().flatten();
                turn.1.extend(files.filter_map(Value::as_str));
            }
            _ => {}
        }
    }
    turns
}

async fn diff(
    server: &Server,
    session: &str,
    from: &str,
    to: &str,
) -> Result<HashMap<String, Option<Held>>, WireError> {
    let answer = server.get(&format!("/api/session/{session}/diff?from={from}&to={to}&context=0")).await?;
    Ok(changes(&answer["data"]))
}

/// What each file held after the changes in `files`. `None`: they don't say.
fn changes(files: &Value) -> HashMap<String, Option<Held>> {
    let files = files.as_array().into_iter().flatten();
    let held = files.filter_map(|file| {
        let held = if file["status"] == "deleted" {
            Some(Held::Nothing)
        } else {
            file["patch"].as_str().and_then(new_hash).map(Held::Hash)
        };
        Some((file["file"].as_str()?.to_owned(), held))
    });
    held.collect()
}

/// The hash after the change, from Git's line `index 7fc45da..8d06050 100644`.
fn new_hash(patch: &str) -> Option<String> {
    let line = patch.lines().take_while(|line| !line.starts_with("@@")).find_map(|line| line.strip_prefix("index "))?;
    let hash = line.split_once("..")?.1.split(' ').next()?;
    (hash.len() >= 7 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_owned())
}

/// Those of `held` that hold something else now.
async fn changed(server: &Server, info: &Value, held: HashMap<String, Option<Held>>) -> Result<Lost, WireError> {
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    let subpath = info["subpath"].as_str().filter(|path| !path.is_empty()).map(|path| format!("{path}/"));
    let mut lost = Lost::default();
    for (file, held) in held {
        // The names begin at the root of the repository, and the server reads from the session's folder.
        let path = subpath.as_ref().map_or(Some(file.as_str()), |subpath| file.strip_prefix(subpath.as_str()));
        let (Some(held), Some(path)) = (held, path) else {
            lost.unclear.push(file);
            continue;
        };
        let same = match (held, content(server, directory, path).await?) {
            (Held::Hash(hash), Some(bytes)) => blob(&bytes).starts_with(&hash),
            (Held::Nothing, None) => true,
            _ => false,
        };
        if !same {
            lost.changed.push(file);
        }
    }
    lost.changed.sort_unstable();
    lost.unclear.sort_unstable();
    Ok(lost)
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
    fn a_diff_says_what_a_file_held_after_it() {
        let patch =
            "diff --git a/a b/a\nindex 7fc45da..8d06050 100644\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-index 1..2\n+b\n";
        assert_eq!(new_hash(patch).as_deref(), Some("8d06050"));
        assert_eq!(new_hash("--- a\n+++ b\n@@ -1 +1 @@\n+index 1111111..2222222\n"), None);
        let files = json!([{"file": "gone", "status": "deleted", "patch": patch}, {"file": "odd", "patch": ""}]);
        let held = changes(&files);
        assert_eq!((&held["gone"], &held["odd"]), (&Some(Held::Nothing), &None));
    }

    #[test]
    fn what_nobody_knows_is_not_called_changed() {
        let lost = |changed: &[&str], unclear: &[&str]| {
            let owned = |all: &[&str]| all.iter().map(|file| (*file).to_owned()).collect();
            match (Lost { changed: owned(changed), unclear: owned(unclear) }).why() {
                Refusal::Overwrites { why, files } => (why, files),
                other => panic!("{other:?}"),
            }
        };
        let (why, files) = lost(&[], &["a"]);
        assert!(why.contains("nobody knows") && !why.contains("would overwrite"), "{why}");
        assert_eq!(files, ["a"]);
        let (why, files) = lost(&["b"], &["a"]);
        assert!(why.contains("would overwrite what was changed by hand since: b. OpenCode"), "{why}");
        assert_eq!(files, ["b", "a"]);
    }

    #[test]
    fn a_turn_goes_from_one_rest_to_the_next() {
        let step = |file: &str| json!({"type": "assistant", "snapshot": {"files": [file]}});
        let user = |id: &str| json!({"type": "user", "id": id});
        let idle = json!({"type": "idle"});
        let rows = [user("a"), step("1"), user("b"), step("2"), idle.clone(), step("3"), idle];
        let turns = turns(&rows);
        assert_eq!((turns[0].0, turns[0].1.len()), (Some("a"), 2), "one that was sent in between belongs to it");
        assert_eq!((turns[1].0, turns[1].1.contains("3")), (None, true));
    }
}
