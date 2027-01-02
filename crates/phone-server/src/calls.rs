//! Which calls of a paired phone are passed on. Everything that isn't listed is refused: OpenCode also has calls that open
//! a terminal, run a command, write files, change its settings and hand out its sign-ins, and the phone needs none of them.

use serde_json::{Value, json};
use types::tracker::KINDS;

/// What a call needs beyond being on the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    None,
    /// The answer is a list that can have keys to the providers in it. Only what the phone reads goes out.
    Settings,
    Providers,
    Integrations,
    Plugins,
    /// It has to name a folder. Without one OpenCode takes the folder that it was started in.
    InFolder,
    /// It makes a session, in a folder that its body names.
    MakesSession,
    /// It makes a worktree of the checkout that its body names, and answers with the new folder.
    MakesWorktree,
    /// It puts something on a display, which the computer shows too.
    Shows,
    /// It is a message, which can have files with it.
    Brings,
}

/// The calls of OpenCode. `{ses}` stands for an id that begins with `ses_`, and so on, `{owner}` for a session or for what
/// asks without one, and `**` at the end for a path in the folder that the call names.
const OPENCODE: &[(&str, &str, Care)] = &[
    ("GET", "/api/event", Care::None),
    ("GET", "/api/project", Care::None),
    ("GET", "/api/location", Care::None),
    ("GET", "/api/info", Care::None),
    // What can be picked.
    ("GET", "/api/agent", Care::None),
    ("GET", "/api/model", Care::None),
    ("GET", "/api/model/default", Care::None),
    ("GET", "/api/config", Care::Settings),
    ("GET", "/api/provider", Care::Providers),
    ("GET", "/api/integration", Care::Integrations),
    ("GET", "/api/command", Care::None),
    ("GET", "/api/skill", Care::None),
    ("GET", "/api/plugin", Care::Plugins),
    // Whether the plugin runs that holds what is forbidden while no window is open.
    ("POST", "/api/rpc/projectile-committing.setups/version", Care::None),
    // What changed in a repository inside of a project. The plugin looks into nothing outside of it.
    ("POST", "/api/rpc/projectile-committing.setups/within", Care::InFolder),
    // Conversations and threads.
    ("GET", "/api/session", Care::None),
    ("POST", "/api/session", Care::MakesSession),
    ("GET", "/api/session/active", Care::None),
    ("GET", "/api/session/{ses}", Care::None),
    ("GET", "/api/session/{ses}/message", Care::None),
    ("GET", "/api/session/{ses}/message/{msg}", Care::None),
    ("GET", "/api/session/{ses}/diff", Care::None),
    ("POST", "/api/session/{ses}/prompt", Care::Brings),
    ("POST", "/api/session/{ses}/agent", Care::None),
    ("POST", "/api/session/{ses}/model", Care::None),
    ("POST", "/api/session/{ses}/interrupt", Care::None),
    ("POST", "/api/session/{ses}/view", Care::None),
    ("POST", "/api/experimental/session/{ses}/wait", Care::None),
    ("GET", "/api/experimental/session/{ses}/context/usage", Care::None),
    // The commands that agents left running: which there are, what one wrote, and its end.
    ("GET", "/api/experimental/job", Care::None),
    ("GET", "/api/shell/{sh}/output", Care::InFolder),
    ("POST", "/api/experimental/job/{sh}/cancel", Care::None),
    // What a message can do: wait in the queue, run a command of the user's, be told to an agent, make a copy. Going back
    // isn't among them, because it can change files.
    ("GET", "/api/session/{ses}/inbox", Care::None),
    ("PATCH", "/api/session/{ses}/inbox/{msg}", Care::None),
    ("DELETE", "/api/session/{ses}/inbox/{msg}", Care::None),
    ("POST", "/api/session/{ses}/command", Care::Brings),
    ("POST", "/api/session/{ses}/synthetic", Care::None),
    ("POST", "/api/session/{ses}/fork", Care::None),
    ("POST", "/api/session/{ses}/compact", Care::None),
    // Its name, whether it is put away, what it may do without asking, and what the app notes on it.
    ("PATCH", "/api/session/{ses}", Care::None),
    // The folders of a project, to tell its clones apart. The list of projects names one of them already.
    ("GET", "/api/worktree", Care::None),
    ("POST", "/api/worktree", Care::MakesWorktree),
    // What the display shows: files and changes. They are only read.
    ("GET", "/api/fs/read/**", Care::InFolder),
    ("GET", "/api/fs/list", Care::InFolder),
    ("GET", "/api/fs/find", Care::InFolder),
    ("POST", "/api/experimental/fs/watch", Care::InFolder),
    ("GET", "/api/vcs/diff", Care::InFolder),
    // An empty list of changes doesn't say whether anybody could look, and these do.
    ("GET", "/api/vcs", Care::InFolder),
    ("POST", "/api/rpc/projectile-committing.setups/repository", Care::InFolder),
    // Usage.
    ("GET", "/api/experimental/session/stats", Care::None),
    // What waits for the user.
    ("GET", "/api/form", Care::None),
    ("GET", "/api/session/{owner}/form", Care::None),
    ("POST", "/api/session/{owner}/form/{frm}/reply", Care::None),
    ("DELETE", "/api/session/{owner}/form/{frm}", Care::None),
    ("GET", "/api/session/{ses}/permission", Care::None),
    ("POST", "/api/session/{ses}/permission/{per}/reply", Care::None),
    // "Always" allows other requests of the same folder too, so the phone looks at those first.
    ("GET", "/api/permission/request", Care::InFolder),
    // When those are denied that nobody answers, and a late answer. The plugin hears by it that the phone shows them.
    ("POST", "/api/rpc/projectile-committing.tasks/requests", Care::None),
    ("POST", "/api/rpc/projectile-committing.tasks/answer", Care::None),
    // The display's plugin.
    ("POST", "/api/rpc/command-center.canvas/read", Care::None),
    ("POST", "/api/rpc/command-center.canvas/show", Care::Shows),
    ("POST", "/api/rpc/command-center.canvas/open", Care::None),
    ("POST", "/api/rpc/command-center.canvas/resize", Care::None),
    ("POST", "/api/rpc/command-center.canvas/close", Care::None),
];

/// The calls of the tracker (format/README.md).
const TRACKER: &[(&str, &str)] = &[
    ("GET", "/v1/records"),
    ("GET", "/v1/records/{record}"),
    ("PUT", "/v1/records/{record}"),
    ("DELETE", "/v1/records/{record}"),
    ("GET", "/v1/changes"),
];

/// Whether `part` is an id of the kind that `wanted` names. Its beginning is asked for too: OpenCode has words in the same
/// place, such as `active`, and a later version can have others, which nobody has looked at. It has only letters and digits
/// after that, so nothing in it can be read as another path by whoever gets it.
fn is_id(wanted: &str, part: &str) -> bool {
    let begins = |kind: &str| {
        let rest = part.strip_prefix(kind).and_then(|rest| rest.strip_prefix('_'));
        rest.is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_alphanumeric()))
    };
    match wanted {
        "owner" => part == "global" || begins("ses"),
        "record" => KINDS.iter().any(|kind| begins(kind)),
        kind => begins(kind),
    }
}

/// Whether `path` is `pattern`.
fn fits(pattern: &str, path: &str) -> bool {
    let (mut wanted, mut parts) = (pattern.split('/'), path.split('/'));
    loop {
        let (Some(wanted), Some(part)) = (wanted.next(), parts.next()) else {
            // Both have to end here. The first `next` may have taken one from the longer.
            return pattern.split('/').count() == path.split('/').count();
        };
        let kind = wanted.strip_prefix('{').and_then(|kind| kind.strip_suffix('}'));
        match kind {
            _ if wanted == "**" => return std::iter::once(part).chain(parts).all(is_name),
            Some(kind) if is_id(kind, part) => {}
            None if wanted == part => {}
            _ => return false,
        }
    }
}

/// Whether `part` names a file or a folder in the one before it, and nothing above it.
fn is_name(part: &str) -> bool {
    // A `+` is one in a path.
    decoded(&part.replace('+', "%2B")).is_some_and(|name| {
        !["", ".", ".."].contains(&&*name) && !name.contains(['/', '\\']) && !name.contains(char::is_control)
    })
}

/// Whether OpenCode gets this call.
pub fn opencode(method: &str, path: &str) -> Option<Care> {
    OPENCODE.iter().find(|(known, pattern, _)| *known == method && fits(pattern, path)).map(|(_, _, care)| *care)
}

/// Whether the tracker gets this call.
pub fn tracker(method: &str, path: &str) -> bool {
    TRACKER.iter().any(|(known, pattern)| *known == method && fits(pattern, path))
}

/// What the settings can hold a secret in, or the way to one. All else of them goes to the phone: the adapter there works
/// out what a session may do, so a rule that is missing would give it more rights, and nobody would notice.
const SECRET: &[&str] = &[
    "providers",
    "provider",
    "identities",
    "mcp",
    "plugins",
    "lsp",
    "formatter",
    "enterprise",
    "websearch",
    "references",
];
/// The same for parts of a name, anywhere in them.
const SECRET_NAMES: &[&str] = &["key", "token", "secret", "password", "auth", "credential", "header", "env", "options"];

/// Whether the phone may put on a display what this body names. A web page would open in the computer's browser, with the
/// user's own sign-ins if the body says so, and a terminal runs on the computer.
pub fn may_show(body: &[u8]) -> bool {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let kind = body["input"]["item"]["kind"].as_str();
    kind.is_some_and(|kind| ["file", "folder", "changes", "chat"].contains(&kind))
}

/// Whether the files that go with a message are all in the message itself. OpenCode would also take the address of any file
/// that the user can read, and show what is in it to whoever asks for the conversation.
pub fn brings_its_files(body: &[u8]) -> bool {
    let Ok(Value::Object(body)) = serde_json::from_slice(body) else { return false };
    let is_whole = |file: &Value| file["uri"].as_str().is_some_and(|uri| uri.starts_with("data:"));
    match body.get("files") {
        None => true,
        Some(files) => files.as_array().is_some_and(|files| files.iter().all(is_whole)),
    }
}

fn without_secrets(value: &Value) -> Value {
    match value {
        Value::Object(all) => {
            let open = |name: &&String| {
                let name = name.to_ascii_lowercase();
                !SECRET.contains(&&*name) && !SECRET_NAMES.iter().any(|part| name.contains(part))
            };
            let kept = all.iter().filter(|(name, _)| open(name));
            // The names in there are the user's own, such as "monkey". Without its rules an agent would seem to be allowed more.
            let inside = |name: &str, value: &Value| match value {
                Value::Object(agents) if name == "agents" => {
                    let agents = agents.iter().map(|(agent, about)| (agent.clone(), without_secrets(about)));
                    agents.collect::<serde_json::Map<_, _>>().into()
                }
                _ => without_secrets(value),
            };
            kept.map(|(name, value)| (name.clone(), inside(name, value))).collect::<serde_json::Map<_, _>>().into()
        }
        Value::Array(all) => all.iter().map(without_secrets).collect(),
        other => other.clone(),
    }
}

/// The folders that the settings were read from, in the answer about them.
pub fn settings_folders(answer: &[u8]) -> Vec<String> {
    let answer: Value = serde_json::from_slice(answer).unwrap_or_default();
    let rows = answer.as_array().into_iter().flatten().filter(|row| row["type"] == "directory");
    rows.filter_map(|row| row["path"].as_str().map(str::to_owned)).collect()
}

/// The folder with a full path whose entries `query` asks for. The adapter looks above a project for settings that
/// OpenCode couldn't read.
pub fn listed(query: &str) -> Option<String> {
    let path = query.split('&').find_map(|pair| pair.strip_prefix("path="))?;
    decoded(path).filter(|path| path.starts_with('/') && is_full(path))
}

/// Whether `path` is one from the root, without a step back.
fn is_full(path: &str) -> bool {
    path == "/" || path[1..].trim_end_matches('/').split('/').all(is_plain_name)
}

/// Whether `folder` is `inside` or one that it lies in.
pub fn is_above(folder: &str, inside: &str) -> bool {
    let rest = inside.strip_prefix(folder.trim_end_matches('/'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The folders that `query` names. `None`: it can't be read, so it isn't passed on.
pub fn folders(query: &str) -> Option<Vec<String>> {
    let mut found = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (key, value) = (decoded(key)?, decoded(value)?);
        match key.as_str() {
            "location[directory]" | "directory" => found.push(value),
            "path" if !value.is_empty() && !value.trim_end_matches('/').split('/').all(is_plain_name) => return None,
            // Any other way to name a place is one that nobody checks.
            _ if key.starts_with("location") => return None,
            _ => {}
        }
    }
    Some(found)
}

/// Like [`is_name`], for a path that was decoded already.
fn is_plain_name(part: &str) -> bool {
    !["", ".", ".."].contains(&part) && !part.contains('\\') && !part.contains(char::is_control)
}

fn decoded(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut out = Vec::new();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'%' => {
                let digits = [bytes.next()?, bytes.next()?];
                let digits = std::str::from_utf8(&digits).ok()?;
                if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
                    return None;
                }
                u8::from_str_radix(digits, 16).ok()?
            }
            b'+' => b' ',
            other => other,
        });
    }
    String::from_utf8(out).ok()
}

/// The folder that a new session would work in. `None`: the body doesn't say it in the way that is known.
pub fn folder_of_new(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let place = body["location"].as_object()?;
    // Whatever else names a place would have to be checked too.
    place.keys().all(|key| key == "directory").then_some(())?;
    place["directory"].as_str().map(str::to_owned)
}

/// The checkout that a new worktree would be made from.
pub fn folder_of_worktree(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    // Whatever else names a folder would have to be checked too.
    let known = ["projectID", "from", "branch"];
    body.as_object()?.keys().all(|key| known.contains(&&**key)).then_some(())?;
    body["from"].as_str().map(str::to_owned)
}

/// The folder in the answer about a new worktree.
pub fn made_worktree(answer: &[u8]) -> Option<String> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    answer.get("data").unwrap_or(&answer)["directory"].as_str().map(str::to_owned)
}

/// The answer to a call that needs [`Care`], with only what the phone reads.
pub fn reduced(care: Care, answer: &[u8]) -> Option<Vec<u8>> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let rows = answer.get("data").unwrap_or(&answer).as_array()?;
    let kept: Vec<Value> = match care {
        Care::Settings => rows.iter().map(without_secrets).collect(),
        Care::Plugins => {
            let of = |row: &Value| json!({ "id": row["id"], "state": { "status": row["state"]["status"] } });
            rows.iter().map(of).collect()
        }
        Care::Providers => rows.iter().map(|row| json!({ "id": row["id"], "name": row["name"] })).collect(),
        Care::Integrations => {
            let of = |row: &Value| -> Vec<Value> {
                let all = row["connections"].as_array().into_iter().flatten();
                all.map(|connection| json!({ "method": connection["method"] })).collect()
            };
            rows.iter().map(|row| json!({ "id": row["id"], "name": row["name"], "connections": of(row) })).collect()
        }
        Care::None | Care::InFolder | Care::MakesSession | Care::MakesWorktree | Care::Shows | Care::Brings => {
            return None;
        }
    };
    // In the shape that it came in.
    let kept = if answer.get("data").is_some() { json!({ "data": kept }) } else { Value::from(kept) };
    Some(serde_json::to_vec(&kept).expect("all keys are text"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_phone_does_is_passed_on() {
        for (method, path) in [
            ("GET", "/api/event"),
            ("GET", "/api/session/ses_1/message"),
            ("POST", "/api/session/ses_1/permission/per_1/reply"),
            ("DELETE", "/api/session/ses_1/form/frm_1"),
        ] {
            assert_eq!(opencode(method, path), Some(Care::None), "{method} {path}");
        }
        assert_eq!(opencode("GET", "/api/fs/read/docs/%C5%BC%C3%B3%C5%82w%20a+b.md"), Some(Care::InFolder));
        assert_eq!(opencode("POST", "/api/rpc/projectile-committing.setups/within"), Some(Care::InFolder));
        assert_eq!(opencode("POST", "/api/session"), Some(Care::MakesSession));
        assert_eq!(opencode("GET", "/api/permission/request"), Some(Care::InFolder));
        for (method, path) in [
            ("GET", "/api/vcs/diff"),
            ("GET", "/api/vcs"),
            ("POST", "/api/rpc/projectile-committing.setups/repository"),
        ] {
            assert_eq!(opencode(method, path), Some(Care::InFolder), "{method} {path}: the changes need it");
        }
        assert_eq!(opencode("POST", "/api/shell"), None);
        assert!(tracker("PUT", "/v1/records/reaction_1"));
    }

    #[test]
    fn everything_else_is_refused() {
        for (method, path) in [
            ("POST", "/api/session/ses_1/shell"),
            ("POST", "/api/pty"),
            ("GET", "/api/pty/pty_1/connect"),
            ("POST", "/api/vcs/init"),
            ("GET", "/api/credential"),
            // Accounts are only for the page on the computer.
            ("POST", "/api/credential"),
            ("DELETE", "/api/credential/cred_1"),
            ("POST", "/api/credential/cred_1/activate"),
            ("GET", "/api/integration/openai"),
            ("POST", "/api/integration/openai/connect/key"),
            ("POST", "/api/integration/openai/connect/external"),
            ("POST", "/api/integration/openai/connect/oauth"),
            ("GET", "/api/integration/openai/connect/oauth/con_1"),
            ("POST", "/api/integration/openai/connect/oauth/con_1/complete"),
            ("DELETE", "/api/integration/openai/connect/oauth/con_1"),
            ("POST", "/api/integration/openai/connect/command"),
            ("POST", "/api/experimental/fs/write"),
            ("GET", "/api/experimental/machine/file/read"),
            ("PATCH", "/api/config"),
            ("POST", "/api/session/ses_1/permission"),
            ("DELETE", "/api/session/ses_1"),
            ("POST", "/api/event"),
            ("GET", "/api/event/"),
            ("GET", "//api/event"),
            ("GET", "/api/session/../pty"),
            ("GET", "/api/session/%2e%2e"),
            ("GET", "/api/session/ses_1%2fshell"),
            ("GET", "/api/session/a\\b"),
            ("GET", "/api/fs/read/../../etc/passwd"),
            ("GET", "/api/fs/read/a/%2e%2e/%2e%2e/b"),
            ("GET", "/api/fs/read/a%2f..%2fb"),
            ("GET", "/api/fs/read/a%5c..%5cb"),
            ("GET", "/api/fs/read//etc/passwd"),
            ("GET", "/api/fs/read/"),
            ("GET", "/api/session/{ses}"),
            ("GET", "/api/session/ses_"),
            ("GET", "/api/session/ses_1.."),
            ("GET", "/api/session/global"),
            ("GET", "/api/session/global/message"),
            ("GET", "/api/session/*/shell"),
            ("GET", "/api/session//message"),
            ("GET", ""),
        ] {
            assert_eq!(opencode(method, path), None, "{method} {path}");
        }
        for (method, path) in
            [("POST", "/mcp"), ("GET", "/v1/records/../../mcp"), ("PUT", "/v1/records"), ("GET", "/v1/records/new")]
        {
            assert!(!tracker(method, path), "{method} {path}");
        }
    }

    #[test]
    fn a_phone_opens_neither_web_pages_nor_terminals_on_the_computer() {
        let show =
            |item: Value| may_show(json!({ "input": { "session": "ses_1", "item": item } }).to_string().as_bytes());
        assert!(show(json!({ "kind": "file", "path": "notes.md" })));
        assert!(show(json!({ "kind": "changes", "since": "last_commit" })));
        assert!(!show(json!({ "kind": "web", "address": "https://example.com", "profile": "user" })));
        assert!(!show(json!({ "kind": "terminal", "name": "sh" })));
        assert!(!show(json!({ "kind": "from_the_future" })));
        assert!(!may_show(b"") && !may_show(b"[]"));
        // As the plugin reads it, there is no other place for the item.
        assert!(!may_show(br#"{"item": {"kind": "file"}}"#));
    }

    /// The list says what is allowed, so a call that a later OpenCode adds is refused until somebody puts it there.
    #[test]
    fn a_call_that_is_new_is_refused() {
        let id = |part: &str| match part {
            "**" => "a/b".to_owned(),
            "{owner}" => "global".to_owned(),
            part => part.strip_prefix('{').map_or(part.to_owned(), |kind| kind.replace('}', "_1a")),
        };
        for (method, pattern, care) in OPENCODE {
            let parts: Vec<&str> = pattern.split('/').collect();
            let path = parts.iter().map(|part| id(part)).collect::<Vec<_>>().join("/");
            assert_eq!(opencode(method, &path), Some(*care), "{method} {path}");
            for other in ["PUT", "OPTIONS", "TRACE", "CONNECT", "get", "NEW"] {
                assert_eq!(opencode(other, &path), None, "{other} {path}");
            }
            // Any word in place of an id, and anything behind the path.
            let mut new: Vec<String> = (0..parts.len())
                .filter(|at| parts[*at].starts_with('{'))
                .map(|at| {
                    let all = parts.iter().enumerate().map(|(i, part)| if i == at { "new".into() } else { id(part) });
                    all.collect::<Vec<_>>().join("/")
                })
                .collect();
            if !pattern.ends_with("**") {
                new.push(format!("{path}/new"));
            }
            for path in new {
                for method in ["GET", "POST", "PATCH", "DELETE"] {
                    assert_eq!(opencode(method, &path), None, "{method} {path}");
                }
            }
            assert_eq!(opencode(method, &path.replacen("/api/", "/api/v2/", 1)), None, "{path} in another version");
        }
        assert_eq!(opencode("POST", "/api/new"), None);
        assert_eq!(opencode("GET", "/api/experimental/new"), None);
    }

    #[test]
    fn a_folder_is_found_however_it_is_written() {
        let one = |folder: &str| Some(vec![folder.to_owned()]);
        assert_eq!(folders("location%5Bdirectory%5D=%2Fwork%2F%C5%BC%C3%B3%C5%82w&limit=5"), one("/work/żółw"));
        assert_eq!(folders("location[directory]=/a+b"), one("/a b"));
        assert_eq!(folders("directory=/a&directory=/b").map(|found| found.len()), Some(2));
        assert_eq!(folders("limit=80&order=desc&path=docs%2Fa+b&path="), Some(Vec::new()));
        for odd in [
            "location=%7B%7D",
            "location[workspace]=x",
            "a=%zz",
            "a=%+1",
            "a=%f",
            "directory=%ff",
            "path=../x",
            "path=%2Fetc",
            "path=a%2F..%2Fb",
        ] {
            assert_eq!(folders(odd), None, "{odd}");
        }
    }

    #[test]
    fn a_full_path_is_only_for_folders_above() {
        assert_eq!(listed("location=x&path=%2Fhome%2Fme"), Some("/home/me".into()));
        for other in ["path=docs", "path=%2Fhome%2F..%2Fetc", "path=", "x=1"] {
            assert_eq!(listed(other), None, "{other}");
        }
        assert!(is_above("/", "/work/app") && is_above("/work", "/work/app") && is_above("/work/app/", "/work/app"));
        assert!(!is_above("/work/ap", "/work/app") && !is_above("/work/app/src", "/work/app"));
    }

    #[test]
    fn an_agent_keeps_its_rules_whatever_its_name_is() {
        let rules = json!([{ "action": "shell", "resource": "*", "effect": "deny" }]);
        let agent = json!({ "permissions": rules, "options": { "apiKey": "stays" }, "token": "stays" });
        let named = |name: &str| json!([{ "type": "document", "info": { "agents": { name: agent.clone() } } }]);
        for name in ["monkey", "author", "secretary", "options", "mcp", "agents"] {
            let answer = reduced(Care::Settings, named(name).to_string().as_bytes()).unwrap();
            let answer: Value = serde_json::from_slice(&answer).unwrap();
            assert_eq!(answer[0]["info"]["agents"], json!({ name: { "permissions": rules } }), "{name}");
        }
    }

    #[test]
    fn a_message_brings_its_own_files_and_no_address() {
        let with = |files: Value| brings_its_files(json!({ "text": "Look", "files": files }).to_string().as_bytes());
        assert!(brings_its_files(br#"{"text": "Look"}"#) && with(json!([])));
        assert!(with(json!([{ "uri": "data:text/plain;base64,aGk=" }])));
        for uri in
            ["file:///etc/passwd", "FILE:///etc/passwd", "/etc/passwd", " data:x", "media:1", "https://a.example"]
        {
            assert!(!with(json!([{ "uri": "data:,a" }, { "uri": uri }])), "{uri}");
        }
        assert!(!with(json!([{}])) && !with(json!({ "uri": "data:,a" })) && !with(json!("file:///a")));
        assert!(!brings_its_files(b"") && !brings_its_files(b"[]"));
        // Two of the same name are read by us and by OpenCode as the last one.
        assert!(!brings_its_files(br#"{"files": [], "files": [{"uri": "file:///a"}]}"#));
    }

    #[test]
    fn no_key_leaves_with_the_settings() {
        let config = br#"[{"info":{"model":"p/m","permissions":[{"effect":"deny"}],"agents":{"b":{"permissions":[{"effect":"ask"}],"request":{"headers":{"x":"hidden"}}}},"new":{"apiKey":"hidden","rule":1},"providers":{"p":{"settings":{"apiKey":"hidden"}}}}}]"#;
        let sent = String::from_utf8(reduced(Care::Settings, config).unwrap()).unwrap();
        assert_eq!(
            sent,
            concat!(
                r#"[{"info":{"model":"p/m","permissions":[{"effect":"deny"}],"#,
                r#""agents":{"b":{"permissions":[{"effect":"ask"}],"request":{}}},"new":{"rule":1}}}]"#
            )
        );
        let providers = br#"{"data":[{"id":"p","name":"P","headers":{"authorization":"hidden"}}]}"#;
        let sent = String::from_utf8(reduced(Care::Providers, providers).unwrap()).unwrap();
        assert_eq!(sent, r#"{"data":[{"id":"p","name":"P"}]}"#);
        let integrations = br#"{"data":[{"id":"p","name":"P","connections":[{"method":"key","label":"hidden"}]}]}"#;
        let sent = String::from_utf8(reduced(Care::Integrations, integrations).unwrap()).unwrap();
        assert_eq!(sent, r#"{"data":[{"id":"p","name":"P","connections":[{"method":"key"}]}]}"#);
        assert_eq!(reduced(Care::Settings, b"<html>"), None);
    }
}
