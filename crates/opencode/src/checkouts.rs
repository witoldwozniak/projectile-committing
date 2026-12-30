//! Which checkout of its repository a conversation works in. All clones of a repository have the same project in OpenCode,
//! and its list names one folder for them. Without this, a conversation in one clone would show under another, and the user
//! would have an agent change files in a folder that they don't see. So a folder that nobody answered for yet, or for which
//! the question failed, is [`Checkout::Unknown`] and never taken for the project's own.

use std::collections::BTreeMap;

use opencode_kit::client::Server;
use opencode_kit::wire_error::WireError;
use serde_json::Value;
use types::Checkout;

use crate::computer::Computer;
use crate::guard::{is_folder_gone, is_no_file};
use crate::server::encode;

/// The checkouts of worktrees by their folders, as OpenCode said them once. Another worktree can be in the same folder later,
/// from another clone.
const KEPT: &str = "checkouts.json";

/// What could be told at once, and the folders that OpenCode has to be asked about one by one.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub known: Vec<(String, Checkout)>,
    pub left: Vec<String>,
}

/// Looks through what OpenCode noted of `project`, for which it names the folder `main`. That is quick: nothing is started
/// for it but the clones themselves.
pub async fn find(
    server: &Server,
    computer: Option<&dyn Computer>,
    project: &str,
    main: &str,
    directories: Vec<String>,
) -> Result<Found, WireError> {
    let rows = server.get(&format!("/api/worktree?projectID={}", encode(project))).await?;
    let rows = rows.get("data").unwrap_or(&rows).as_array().cloned().unwrap_or_default();
    let is_main = |row: &&Value| row["strategy"].is_null();
    let mut found = Found::default();
    if rows.iter().filter(is_main).count() < 2 {
        found.known = directories.into_iter().map(|directory| (directory, Checkout::Own)).collect();
        return Ok(found);
    }
    let kept = kept(computer);
    // Whether each clone is there is asked once.
    let mut there: BTreeMap<String, bool> = BTreeMap::new();
    for directory in directories {
        let around = rows.iter().filter_map(|row| Some((row["directory"].as_str()?, is_main(&row))));
        let around = around.filter(|(folder, _)| is_in(folder, &directory)).max_by_key(|(folder, _)| folder.len());
        let checkout = match around {
            Some((folder, true)) => Some(folder.to_owned()),
            Some((folder, false)) => {
                let is_same = |main: &str| {
                    let now = computer.and_then(|computer| computer.checkout_of(folder));
                    now.is_none_or(|now| now == main)
                };
                let known = kept.get(folder).filter(|main| is_same(main)).filter(|main| {
                    rows.iter().filter(is_main).any(|row| row["directory"].as_str() == Some(main.as_str()))
                });
                known.cloned()
            }
            None => None,
        };
        let Some(checkout) = checkout else {
            found.left.push(directory);
            continue;
        };
        let is_there = match there.get(&checkout) {
            Some(is_there) => *is_there,
            None => {
                let is_there = is_there(server, &checkout).await?;
                there.insert(checkout.clone(), is_there);
                is_there
            }
        };
        found.known.push((directory, at(checkout, main, is_there)));
    }
    Ok(found)
}

/// Asks OpenCode about one folder. It starts all that belongs to that folder for the answer.
pub async fn of(server: &Server, project: &str, main: &str, directory: &str) -> Result<Checkout, WireError> {
    let place = match server.resolve_location(directory).await {
        Ok(place) => place,
        Err(error) if is_folder_gone(&error) => return Ok(Checkout::Own),
        Err(error) => return Err(error),
    };
    // A worktree whose checkout is gone is a project of its own for the server.
    if place.project_id != project {
        return Ok(Checkout::Own);
    }
    // It also names a folder that was renamed since it was opened. Only a look at the disk tells.
    let is_there = is_there(server, &place.canonical).await?;
    Ok(at(place.canonical, main, is_there))
}

/// Notes the answer for the next start of the window.
pub fn keep(computer: Option<&dyn Computer>, main: &str, directory: &str, checkout: &Checkout) {
    let Some(computer) = computer else { return };
    let mut all = kept(Some(computer));
    let of = match checkout {
        Checkout::In(checkout) => checkout,
        Checkout::Own => main,
        Checkout::Unknown => return,
    };
    if all.insert(directory.to_owned(), of.to_owned()).as_deref() != Some(of) {
        let text = serde_json::to_string(&all).expect("all keys are text");
        // It is only asked again next time.
        computer.keep(KEPT, &text).ok();
    }
}

fn kept(computer: Option<&dyn Computer>) -> BTreeMap<String, String> {
    // What can't be read is asked again.
    let text = computer.and_then(|computer| computer.recall(KEPT).ok().flatten());
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// The checkout that is gone has let go of its conversations, and they stay with the project.
fn at(checkout: String, main: &str, is_there: bool) -> Checkout {
    if is_there && checkout != main { Checkout::In(checkout) } else { Checkout::Own }
}

async fn is_there(server: &Server, folder: &str) -> Result<bool, WireError> {
    match server.get(&format!("/api/fs/list?location%5Bdirectory%5D={}", encode(folder))).await {
        Ok(_) => Ok(true),
        Err(error) if is_folder_gone(&error) || is_no_file(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

fn is_in(folder: &str, path: &str) -> bool {
    let rest = path.strip_prefix(folder.trim_end_matches('/'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use opencode_kit::async_task::block_on_fast;
    use serde_json::json;
    use types::Time;

    use super::*;
    use crate::calls::tests::played;

    #[derive(Default)]
    struct Memory(Mutex<Option<String>>, Mutex<Option<String>>);

    impl Computer for Memory {
        fn ask(&self, _: &str, _: &[&str], _: &str, _: &dyn Fn(&str) -> bool) -> Result<Option<String>, String> {
            unreachable!("no program is asked")
        }
        fn recall(&self, _: &str) -> Result<Option<String>, String> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn keep(&self, _: &str, text: &str) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(text.to_owned());
            Ok(())
        }
        fn checkout_of(&self, folder: &str) -> Option<String> {
            self.1.lock().unwrap().clone().filter(|_| folder == "/trees/one")
        }
        fn started(&self, _: u32, _: &str) -> Option<Time> {
            None
        }
    }

    /// A project with the folders in `rows`. The clone "gone" isn't there any more.
    fn project(rows: Value) -> (Server, std::sync::Arc<Mutex<Vec<String>>>) {
        played(move |_, words| {
            let place = |id: &str, folder: &str, main: &str| {
                let project = json!({"id": id, "directory": folder, "canonical": main});
                Some((200, json!({"directory": folder, "project": project})))
            };
            match words {
                "GET /api/worktree?projectID=p" => Some((200, rows.clone())),
                words if words.contains("fs/list") && words.contains("gone") => {
                    Some((404, json!({"_tag": "FileNotFoundError", "message": "No."})))
                }
                words if words.contains("fs/list") => Some((200, json!({"data": []}))),
                words if words.contains("nowhere") => {
                    Some((404, json!({"_tag": "LocationNotFoundError", "message": "No."})))
                }
                words if words.contains("one") => place("p", "/trees/one", "/work/clone"),
                words if words.contains("two") => place("p", "/trees/two", "/work/plain"),
                words if words.contains("three") => place("p", "/trees/three", "/work/gone"),
                words if words.contains("broken") => place("q", "/trees/broken", "/trees/broken"),
                _ => None,
            }
        })
    }

    fn tree(name: &str) -> Value {
        json!({"directory": format!("/trees/{name}"), "strategy": "git"})
    }

    fn folder(name: &str) -> Value {
        json!({ "directory": name })
    }

    fn clone() -> Checkout {
        Checkout::In("/work/clone".into())
    }

    #[test]
    fn a_project_with_one_checkout_needs_no_more_questions() {
        let (server, asked) = project(json!([tree("one"), folder("/work/plain")]));
        let found = block_on_fast(find(&server, None, "p", "/work/plain", vec!["/trees/one".into()])).unwrap();
        assert_eq!(found, Found { known: vec![("/trees/one".into(), Checkout::Own)], left: vec![] });
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn clones_are_known_at_once_and_worktrees_from_the_second_time_on() {
        let rows =
            json!([tree("one"), tree("two"), folder("/work/plain"), folder("/work/clone"), folder("/work/gone")]);
        let (server, asked) = project(rows);
        let memory = Memory::default();
        let folders = ["/work/clone", "/work/clone/src", "/work/gone", "/trees/one", "/trees/two"].map(str::to_owned);
        let look = || {
            let looked = find(&server, Some(&memory), "p", "/work/plain", folders.to_vec());
            let Found { known, left } = block_on_fast(looked).unwrap();
            (known.into_iter().map(|(_, checkout)| checkout).collect::<Vec<_>>(), left)
        };
        assert_eq!(look(), (vec![clone(), clone(), Checkout::Own], folders[3..].to_vec()));
        for (folder, is) in [(&folders[3], clone()), (&folders[4], Checkout::Own)] {
            let checkout = block_on_fast(of(&server, "p", "/work/plain", folder)).unwrap();
            assert_eq!(checkout, is);
            keep(Some(&memory), "/work/plain", folder, &checkout);
        }
        asked.lock().unwrap().clear();
        assert_eq!(look(), (vec![clone(), clone(), Checkout::Own, clone(), Checkout::Own], vec![]));
        assert!(!asked.lock().unwrap().iter().any(|words| words.contains("/api/location")), "none is started again");
        // What Git notes there says the same, and later that the folder is a worktree of another checkout.
        *memory.1.lock().unwrap() = Some("/work/clone".into());
        assert_eq!(look().1, Vec::<String>::new());
        *memory.1.lock().unwrap() = Some("/work/plain".into());
        assert_eq!(look(), (vec![clone(), clone(), Checkout::Own, Checkout::Own], vec!["/trees/one".into()]));
    }

    #[test]
    fn a_folder_that_leads_nowhere_stays_with_its_project() {
        let (server, _) = project(json!([]));
        for folder in ["/trees/nowhere", "/trees/three", "/trees/broken"] {
            assert_eq!(block_on_fast(of(&server, "p", "/work/plain", folder)).unwrap(), Checkout::Own, "{folder}");
        }
    }

    /// Nobody may be told that a conversation is in the project's own folder when the server only didn't say.
    #[test]
    fn what_goes_wrong_is_no_answer() {
        let (server, _) = played(|_, words| match words {
            "GET /api/worktree?projectID=p" => Some((200, json!([{"directory": "/a"}, {"directory": "/b"}]))),
            _ => Some((500, json!({"_tag": "UnknownError", "message": "No."}))),
        });
        assert!(block_on_fast(find(&server, None, "p", "/a", vec!["/b".into()])).is_err());
        assert!(block_on_fast(of(&server, "p", "/a", "/c")).is_err());
    }
}
