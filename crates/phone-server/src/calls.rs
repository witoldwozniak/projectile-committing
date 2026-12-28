//! Which calls of a paired phone are passed on. Everything that isn't listed is refused: OpenCode also has calls that open
//! a terminal, run a command, write files, change its settings and hand out its sign-ins, and the phone needs none of them.

use serde_json::Value;

/// What a call needs beyond being on the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    None,
    /// The answer is a list that can have keys to the providers in it. Only what the phone reads goes out.
    Settings,
    Providers,
    /// It makes a session, in a folder that its body names.
    MakesSession,
}

/// The calls of OpenCode. `*` stands for one id.
const OPENCODE: &[(&str, &str, Care)] = &[
    ("GET", "/api/event", Care::None),
    ("GET", "/api/project", Care::None),
    ("GET", "/api/location", Care::None),
    // What can be picked.
    ("GET", "/api/agent", Care::None),
    ("GET", "/api/model", Care::None),
    ("GET", "/api/config", Care::Settings),
    ("GET", "/api/provider", Care::Providers),
    // Conversations and threads.
    ("GET", "/api/session", Care::None),
    ("POST", "/api/session", Care::MakesSession),
    ("GET", "/api/session/active", Care::None),
    ("GET", "/api/session/*", Care::None),
    ("GET", "/api/session/*/message", Care::None),
    ("POST", "/api/session/*/prompt", Care::None),
    ("POST", "/api/session/*/agent", Care::None),
    ("POST", "/api/session/*/model", Care::None),
    ("POST", "/api/session/*/interrupt", Care::None),
    ("POST", "/api/session/*/view", Care::None),
    // What waits for the user.
    ("GET", "/api/form", Care::None),
    ("GET", "/api/session/*/form", Care::None),
    ("POST", "/api/session/*/form/*/reply", Care::None),
    ("DELETE", "/api/session/*/form/*", Care::None),
    ("GET", "/api/session/*/permission", Care::None),
    ("POST", "/api/session/*/permission/*/reply", Care::None),
    // The display's plugin.
    ("POST", "/api/rpc/command-center.canvas/read", Care::None),
    ("POST", "/api/rpc/command-center.canvas/show", Care::None),
    ("POST", "/api/rpc/command-center.canvas/resize", Care::None),
    ("POST", "/api/rpc/command-center.canvas/close", Care::None),
];

/// The calls of the tracker (format/README.md).
const TRACKER: &[(&str, &str)] = &[
    ("GET", "/v1/records"),
    ("GET", "/v1/records/*"),
    ("PUT", "/v1/records/*"),
    ("DELETE", "/v1/records/*"),
    ("GET", "/v1/changes"),
];

/// Whether `path` is `pattern`. An id has only plain letters and signs, so nothing in it can be read as another path by
/// whoever gets it: no `%`, no `..`, no `\`.
fn fits(pattern: &str, path: &str) -> bool {
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte))
    };
    let (mut wanted, mut parts) = (pattern.split('/'), path.split('/'));
    loop {
        match (wanted.next(), parts.next()) {
            (None, None) => return true,
            (Some("*"), Some(part)) if plain(part) => {}
            (Some(wanted), Some(part)) if wanted == part && wanted != "*" => {}
            _ => return false,
        }
    }
}

/// Whether OpenCode gets this call.
pub fn opencode(method: &str, path: &str) -> Option<Care> {
    OPENCODE.iter().find(|(known, pattern, _)| *known == method && fits(pattern, path)).map(|(_, _, care)| *care)
}

/// Whether the tracker gets this call.
pub fn tracker(method: &str, path: &str) -> bool {
    TRACKER.iter().any(|(known, pattern)| *known == method && fits(pattern, path))
}

/// The folders that `query` names. `None`: it can't be read, so it isn't passed on.
pub fn folders(query: &str) -> Option<Vec<String>> {
    let mut found = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (key, value) = (decoded(key)?, decoded(value)?);
        match key.as_str() {
            "location[directory]" | "directory" => found.push(value),
            // Any other way to name a place is one that nobody checks.
            _ if key.starts_with("location") => return None,
            _ => {}
        }
    }
    Some(found)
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
    body["location"]["directory"].as_str().map(str::to_owned)
}

/// The answer to a call that needs [`Care`], with only what the phone reads.
pub fn reduced(care: Care, answer: &[u8]) -> Option<Vec<u8>> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let rows = answer.get("data").unwrap_or(&answer).as_array()?;
    let kept: Vec<Value> = match care {
        Care::Settings => {
            rows.iter().map(|row| serde_json::json!({ "info": { "model": row["info"]["model"] } })).collect()
        }
        Care::Providers => rows.iter().map(|row| serde_json::json!({ "id": row["id"], "name": row["name"] })).collect(),
        Care::None | Care::MakesSession => return None,
    };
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
        assert_eq!(opencode("POST", "/api/session"), Some(Care::MakesSession));
        assert!(tracker("PUT", "/v1/records/reaction_1"));
    }

    #[test]
    fn everything_else_is_refused() {
        for (method, path) in [
            ("POST", "/api/session/ses_1/shell"),
            ("POST", "/api/pty"),
            ("GET", "/api/pty/pty_1/connect"),
            ("GET", "/api/credential"),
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
            ("GET", "/api/session/*/shell"),
            ("GET", "/api/session//message"),
            ("GET", ""),
        ] {
            assert_eq!(opencode(method, path), None, "{method} {path}");
        }
        for (method, path) in [("POST", "/mcp"), ("GET", "/v1/records/../../mcp"), ("PUT", "/v1/records")] {
            assert!(!tracker(method, path), "{method} {path}");
        }
    }

    #[test]
    fn a_folder_is_found_however_it_is_written() {
        let one = |folder: &str| Some(vec![folder.to_owned()]);
        assert_eq!(folders("location%5Bdirectory%5D=%2Fwork%2F%C5%BC%C3%B3%C5%82w&limit=5"), one("/work/żółw"));
        assert_eq!(folders("location[directory]=/a+b"), one("/a b"));
        assert_eq!(folders("directory=/a&directory=/b").map(|found| found.len()), Some(2));
        assert_eq!(folders("limit=80&order=desc"), Some(Vec::new()));
        for odd in ["location=%7B%7D", "location[workspace]=x", "a=%zz", "a=%+1", "a=%f", "directory=%ff"] {
            assert_eq!(folders(odd), None, "{odd}");
        }
    }

    #[test]
    fn no_key_leaves_with_the_settings() {
        let config = br#"[{"info":{"model":"p/m","providers":{"p":{"settings":{"apiKey":"hidden"}}}}}]"#;
        let sent = String::from_utf8(reduced(Care::Settings, config).unwrap()).unwrap();
        assert_eq!(sent, r#"[{"info":{"model":"p/m"}}]"#);
        let providers = br#"{"data":[{"id":"p","name":"P","headers":{"authorization":"hidden"}}]}"#;
        let sent = String::from_utf8(reduced(Care::Providers, providers).unwrap()).unwrap();
        assert_eq!(sent, r#"[{"id":"p","name":"P"}]"#);
        assert_eq!(reduced(Care::Settings, b"<html>"), None);
    }
}
