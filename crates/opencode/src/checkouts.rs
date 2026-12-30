//! Which checkout of its repository a conversation works in. All clones of a repository have the same project in OpenCode,
//! and its list names one folder for them. Without this, a conversation in one clone would show under another, and the user
//! would have an agent change files in a folder that they don't see.

use opencode_kit::client::Server;
use opencode_kit::wire_error::WireError;

use crate::guard::{is_folder_gone, is_no_file};
use crate::server::encode;

/// The main folder of the checkout that each of `directories` is in. `None`: the project has one checkout only, or the
/// folder is gone, so nobody can tell any more.
pub async fn find(
    server: &Server,
    project: &str,
    directories: Vec<String>,
) -> Result<Vec<(String, Option<String>)>, WireError> {
    // This only reads what OpenCode noted. The question about a folder starts all that belongs to that folder.
    let known = server.get(&format!("/api/worktree?projectID={}", encode(project))).await?;
    let known = known.get("data").unwrap_or(&known).as_array().cloned().unwrap_or_default();
    let several = known.iter().filter(|one| one["strategy"].is_null()).count() > 1;
    let mut found = Vec::new();
    for directory in directories {
        let main = if several { main_of(server, project, &directory).await? } else { None };
        found.push((directory, main));
    }
    Ok(found)
}

async fn main_of(server: &Server, project: &str, directory: &str) -> Result<Option<String>, WireError> {
    let place = match server.resolve_location(directory).await {
        Ok(place) => place,
        Err(error) if is_folder_gone(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    // A worktree whose checkout is gone is a project of its own for the server.
    if place.project_id != project {
        return Ok(None);
    }
    // It also names a folder that was renamed since it was opened. Only a look at the disk tells.
    match server.get(&format!("/api/fs/list?location%5Bdirectory%5D={}", encode(&place.canonical))).await {
        Ok(_) => Ok(Some(place.canonical)),
        Err(error) if is_folder_gone(&error) || is_no_file(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use opencode_kit::async_task::block_on_fast;
    use serde_json::json;

    use super::*;
    use crate::calls::tests::played;

    #[test]
    fn only_a_project_with_several_checkouts_is_asked_about_its_folders() {
        for several in [false, true] {
            let (server, asked) = played(move |_, words| {
                let tree = json!({"directory": "/trees/one", "strategy": "git"});
                let clone = several.then(|| json!({"directory": "/work/clone"}));
                let all: Vec<_> = [tree, json!({"directory": "/work/plain"})].into_iter().chain(clone).collect();
                match words {
                    "GET /api/worktree?projectID=p" => Some((200, json!(all))),
                    words if words.contains("gone") => {
                        Some((404, json!({"_tag": "LocationNotFoundError", "message": "No."})))
                    }
                    words if words.contains("fs/list") && words.contains("renamed") => {
                        Some((404, json!({"_tag": "FileNotFoundError", "message": "No."})))
                    }
                    words if words.contains("fs/list") => Some((200, json!({"data": []}))),
                    words if words.contains("renamed") => {
                        let project = json!({"id": "p", "directory": "/work/renamed", "canonical": "/work/renamed"});
                        Some((200, json!({"directory": "/work/renamed", "project": project})))
                    }
                    words if words.contains("broken") => {
                        let project = json!({"id": "q", "directory": "/work/broken", "canonical": "/work/broken"});
                        Some((200, json!({"directory": "/work/broken", "project": project})))
                    }
                    words if words.contains("one") => {
                        let project = json!({"id": "p", "directory": "/trees/one", "canonical": "/work/clone"});
                        Some((200, json!({"directory": "/trees/one", "project": project})))
                    }
                    _ => None,
                }
            });
            let asks = ["/trees/one", "/work/gone", "/work/renamed", "/work/broken"].map(str::to_owned);
            let found = block_on_fast(find(&server, "p", asks.to_vec())).unwrap();
            let main = several.then(|| "/work/clone".to_owned());
            let mains = found.into_iter().map(|(_, main)| main).collect::<Vec<_>>();
            assert_eq!(mains, [main, None, None, None]);
            assert_eq!(asked.lock().unwrap().len(), if several { 7 } else { 1 });
        }
    }

    /// Nobody may be told that a conversation is in the project's own folder when the server only didn't say.
    #[test]
    fn what_goes_wrong_is_no_answer() {
        let (server, _) = played(|_, words| match words {
            "GET /api/worktree?projectID=p" => Some((200, json!([{"directory": "/a"}, {"directory": "/b"}]))),
            _ => Some((500, json!({"_tag": "UnknownError", "message": "No."}))),
        });
        assert!(block_on_fast(find(&server, "p", vec!["/b".into()])).is_err());
    }
}
