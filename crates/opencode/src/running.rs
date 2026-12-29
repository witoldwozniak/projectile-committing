//! What runs in the terminals of all conversations. The window asks before it closes, because all of it ends then.

use std::time::{Duration, Instant};

use opencode_kit::async_task::block_on_fast;
use opencode_kit::client::Server;
use serde_json::Value;
use types::agents::{Refusal, Running};

use crate::server::encode;

/// How many conversations are asked at the same time for what runs in them.
const AT_ONCE: usize = 16;
/// How long all of them together may take. The window that closes waits a little longer (`crates/app/src/closing.rs`).
const ANSWERS: Duration = Duration::from_millis(2500);
/// What stands in a terminal's foreground when nothing runs in it.
const SHELLS: [&str; 13] =
    ["sh", "bash", "zsh", "fish", "dash", "ash", "ksh", "mksh", "csh", "tcsh", "nu", "xonsh", "elvish"];

/// What runs in the terminals of `sessions`. OpenCode's client blocks its thread, so asking many at the same time takes as
/// many threads.
pub(crate) fn in_terminals(server: &Server, sessions: &[String]) -> Result<Vec<Running>, Refusal> {
    let end = Instant::now() + ANSWERS;
    let some = |sessions: &[String]| {
        let mut found = Vec::new();
        for session in sessions {
            // OpenCode's own list of terminals leaves out what runs.
            let path = format!("/api/experimental/session/{}/terminal", encode(session));
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Refusal::Failed("OpenCode took too long to say what runs in terminals.".into()));
            }
            match block_on_fast(server.plugin_request("GET", &path, None, None, &[], Some(left))) {
                Ok((200, Some(list), _)) => {
                    found.extend(
                        list["data"].as_array().into_iter().flatten().filter_map(|info| runs_in(session, info)),
                    );
                }
                // A server without terminals.
                Ok((501, ..)) => return Ok(Vec::new()),
                Ok((status, _, words)) => return Err(Refusal::Failed(format!("GET {path}: status {status}: {words}"))),
                Err(why) => return Err(Refusal::Failed(format!("GET {path}: {why}"))),
            }
        }
        Ok(found)
    };
    let parts = sessions.chunks(sessions.len().div_ceil(AT_ONCE).max(1));
    let found: Result<Vec<_>, Refusal> = std::thread::scope(|threads| {
        let parts: Vec<_> = parts.map(|part| threads.spawn(move || some(part))).collect();
        parts.into_iter().map(|part| part.join().expect("it doesn't panic")).collect()
    });
    Ok(found?.into_iter().flatten().collect())
}

/// What the terminal `info` runs besides its shell.
fn runs_in(session: &str, info: &Value) -> Option<Running> {
    if info["status"] != "running" {
        return None;
    }
    let program = info["foregroundProcess"].as_str();
    // One that signs somebody in has a line before its name.
    if program.is_some_and(|name| SHELLS.contains(&name.trim_start_matches('-'))) {
        return None;
    }
    let terminal = info["userTitle"].as_str().or(info["title"].as_str()).unwrap_or_default().to_owned();
    Some(Running { session: session.to_owned(), terminal, program: program.map(str::to_owned) })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_shell_that_waits_is_nothing_that_runs() {
        let info = |status: &str, program: Value| json!({"status": status, "title": "T", "userTitle": null, "foregroundProcess": program});
        let runs = |status: &str, program: Value| runs_in("ses_a", &info(status, program)).map(|found| found.program);
        for shell in ["bash", "-zsh", "fish"] {
            assert_eq!(runs("running", json!(shell)), None);
        }
        assert_eq!(runs("running", json!("bun")), Some(Some("bun".into())));
        assert_eq!(runs("running", Value::Null), Some(None), "nobody can tell");
        assert_eq!(runs("exited", json!("bun")), None);
    }

    /// A server that takes `wait` for each answer, for any number of them at the same time.
    fn slow(wait: Duration, status: u16) -> Server {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server::new(&format!("http://{}", listener.local_addr().unwrap()));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.unwrap());
                    let mut line = String::new();
                    while reader.read_line(&mut line).is_ok_and(|length| length > 2) {
                        line.clear();
                    }
                    std::thread::sleep(wait);
                    let info = r#"{"status":"running","title":"T","foregroundProcess":"bun"}"#;
                    let body = format!(r#"{{"data":[{info}]}}"#);
                    let head = "content-type: application/json\r\nconnection: close";
                    let answer =
                        format!("HTTP/1.1 {status} X\r\n{head}\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                    // Who asked hangs up when it takes too long.
                    reader.get_mut().write_all(answer.as_bytes()).ok();
                });
            }
        });
        server
    }

    #[test]
    fn what_runs_is_known_soon_or_it_is_said_that_it_is_not() {
        let sessions: Vec<String> = (0..64).map(|at| format!("ses_{at}")).collect();
        // One after another they would take longer than there is time.
        let all = in_terminals(&slow(ANSWERS / 32, 200), &sessions).unwrap();
        assert_eq!(all.into_iter().map(|one| one.session).collect::<Vec<_>>(), sessions);
        let start = Instant::now();
        let hangs = in_terminals(&slow(Duration::from_secs(60), 200), &sessions);
        assert!(matches!(hangs, Err(Refusal::Failed(_))), "{hangs:?}");
        assert!(start.elapsed() < 6 * ANSWERS, "it doesn't wait for one after another");
        assert!(matches!(in_terminals(&slow(Duration::ZERO, 500), &sessions), Err(Refusal::Failed(_))));
        assert_eq!(in_terminals(&slow(Duration::ZERO, 501), &sessions), Ok(Vec::new()), "it has no terminals");
    }
}
