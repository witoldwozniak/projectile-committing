//! Files, changes and terminals of a session's folder.

use std::time::Duration;

use opencode_kit::async_task::sleep_async;
use opencode_kit::client::{Server, UploadError, data_url};
use opencode_kit::integration::location_query;
use opencode_kit::persistent_pty::TerminalCreate;
use opencode_kit::pty::PtyStatus;
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::{Value, json};
use types::agents::{Entry, Refusal, Since, Terminal, Update};
use types::{Attachment, Change, ChangeKind, Ticket};

use crate::calls::{Heard, refusal, refused};
use crate::guard::{Shared, is_no_file};
use crate::server::encode;

/// How many files a search brings.
const FOUND: usize = 50;
/// How many unchanged lines stand around a change.
const AROUND: usize = 3;

pub(crate) enum What {
    Find {
        directory: String,
        words: String,
    },
    List {
        directory: String,
        path: String,
    },
    Read {
        directory: String,
        path: String,
    },
    Write {
        directory: String,
        path: String,
        text: String,
        from: Option<String>,
    },
    Watch {
        directory: String,
        path: String,
    },
    Changes {
        directory: String,
        since: Since,
    },
    Terminals {
        session: String,
    },
    StartTerminal {
        session: String,
        name: String,
        command: Option<String>,
    },
    /// `session` is where it runs, when that is known.
    EndTerminal {
        terminal: String,
        session: Option<String>,
    },
}

pub(crate) async fn answer(server: &Server, shared: &Shared, ticket: Option<Ticket>, what: What) -> Vec<Heard> {
    let result = match what {
        What::Terminals { session } => return terminals(server, shared, ticket, session).await,
        What::StartTerminal { session, name, command } => {
            let terminal = TerminalCreate::new(name);
            let terminal = match command {
                // The server ends a terminal with its program, so the person's shell follows.
                Some(command) => {
                    let line = format!("{command}\nexec \"${{SHELL:-sh}}\"");
                    terminal.command(Some("sh".into()), vec!["-c".into(), line])
                }
                None => terminal,
            };
            // Without a folder the server starts it in the root of the file system.
            let started = match server.get(&format!("/api/session/{session}")).await {
                Ok(info) => {
                    let folder = info["data"]["location"]["directory"].as_str().map(str::to_owned);
                    server.terminal_create(&session, &terminal.cwd(folder)).await
                }
                Err(error) => Err(error),
            };
            return changed_terminals(server, shared, ticket, started.map(|_| ()), Some(session)).await;
        }
        What::EndTerminal { terminal, session } => {
            let ended = server.terminal_remove(&terminal).await;
            return changed_terminals(server, shared, ticket, ended, session).await;
        }
        What::Watch { directory, path } => {
            let watched = format!("/api/experimental/fs/watch{}", location_query(Some(&directory)));
            let watched = server.write("POST", &watched, Some(json!({"path": path}))).await;
            // Nobody asked for it when it's only renewed.
            let watched = watched.map(|_| ticket.map(Update::Done));
            watched.map_err(|e| if is_no_file(&e) { no_file(&path) } else { refusal(&e) })
        }
        what => {
            let ticket = ticket.expect("only a command asks for this");
            read(server, ticket, what).await.map(Some)
        }
    };
    match result {
        Ok(update) => update.map(Heard::Update).into_iter().collect(),
        Err(why) => vec![refused(ticket, why)],
    }
}

async fn read(server: &Server, ticket: Ticket, what: What) -> Result<Update, Refusal> {
    let get = async |path: String| server.get(&path).await.map(|mut answer| answer["data"].take());
    let failed = |error: WireError| refusal(&error);
    Ok(match what {
        What::Find { directory, words } => {
            let query = format!("&query={}&type=file&limit={FOUND}", encode(&words));
            let found =
                get(format!("/api/fs/find{}{query}", location_query(Some(&directory)))).await.map_err(failed)?;
            let paths = entries(&found)?.into_iter().map(|entry| entry.path).collect();
            Update::Found { ticket, paths }
        }
        What::List { directory, path } => {
            let query = if path.is_empty() { String::new() } else { format!("&path={}", encode(&path)) };
            let listed = get(format!("/api/fs/list{}{query}", location_query(Some(&directory)))).await;
            let listed = listed.map_err(|e| if is_no_file(&e) { no_file(&path) } else { refusal(&e) })?;
            Update::Listed { ticket, entries: entries(&listed)? }
        }
        What::Read { directory, path } => {
            let bytes = content(server, &directory, &path).await.map_err(|error| unread(&path, &error))?;
            let bytes = bytes.ok_or_else(|| no_file(&path))?;
            let mime = mime(&path, &bytes);
            let data = data_url(mime, &bytes);
            let data = data.split_once("base64,").map(|(_, data)| data.to_owned());
            // A data address of nothing may leave the comma out.
            let file = Attachment { name: path, mime: mime.into(), data: Some(data.unwrap_or_default()) };
            Update::File { ticket, file, version: version(&bytes) }
        }
        What::Write { directory, path, text, from } => {
            if text.len() > LARGEST {
                let (now, most) = (text.len().div_ceil(1 << 20), LARGEST >> 20);
                let why = format!("it is {now} MB now, and one of more than {most} MB couldn't be opened again.");
                return Err(Refusal::Failed(format!("{path} wasn't written: {why}")));
            }
            let before = content(server, &directory, &path).await.map_err(|error| unread(&path, &error))?;
            let now = before.as_deref().map(version);
            if now != from {
                if now.is_none() {
                    let why = format!("{path} was deleted since you opened it.");
                    return Err(Refusal::NoFile { why, path });
                }
                return Err(Refusal::Changed(format!("{path} was changed since you opened it.")));
            }
            if now.is_none() {
                // One that leads out of the folder isn't there either, says the server, but it would write to it.
                no_links(server, &directory, &path).await?;
            }
            if let Err(why) = write(server, &directory, &path, text.as_bytes()).await? {
                let now = content(server, &directory, &path).await.ok();
                if now == Some(before) {
                    return Err(Refusal::Failed(format!("{path} wasn't written: {why}")));
                }
                if now.flatten().as_deref() != Some(text.as_bytes()) {
                    return Err(Refusal::Unsure(format!("{path} may not have been written whole: {why}")));
                }
            }
            Update::Written { ticket, version: version(text.as_bytes()) }
        }
        What::Changes { directory, since } => {
            let mode = match since {
                Since::LastCommit => "working",
                Since::MainBranch => "branch",
            };
            let query = format!("&mode={mode}&context={AROUND}");
            let rows =
                get(format!("/api/vcs/diff{}{query}", location_query(Some(&directory)))).await.map_err(failed)?;
            let rows =
                rows.as_array().ok_or_else(|| Refusal::Failed("OpenCode's list of changes isn't one.".into()))?;
            Update::Changes { ticket, changes: rows.iter().filter_map(change).collect() }
        }
        _ => unreachable!("answered before"),
    })
}

fn no_file(path: &str) -> Refusal {
    Refusal::NoFile { why: format!("There is no file {path}."), path: path.to_owned() }
}

fn entries(rows: &Value) -> Result<Vec<Entry>, Refusal> {
    let rows = rows.as_array().ok_or_else(|| Refusal::Failed("OpenCode's list of files isn't one.".into()))?;
    let entry = |row: &Value| {
        let path = row["path"].as_str()?.trim_end_matches('/').to_owned();
        Some(Entry { path, folder: row["type"] == "directory" })
    };
    Ok(rows.iter().filter_map(entry).collect())
}

pub(crate) fn change(row: &Value) -> Option<Change> {
    let count = |key: &str| row[key].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    Some(Change {
        path: row["file"].as_str()?.to_owned(),
        change: match row["status"].as_str() {
            Some("added") => ChangeKind::Added,
            Some("deleted") => ChangeKind::Deleted,
            _ => ChangeKind::Modified,
        },
        added: count("additions"),
        removed: count("deletions"),
        patch: row["patch"].as_str().filter(|patch| !patch.is_empty()).map(str::to_owned),
    })
}

/// The largest file that is read, and so the largest that is written: one that can't be read again would be lost to its
/// editor.
pub const LARGEST: usize = 64 << 20;

fn too_large(path: &str) -> Refusal {
    Refusal::Failed(format!("{path} is larger than {} MB.", LARGEST >> 20))
}

/// Why a file wasn't read, without the address that was asked.
fn unread(path: &str, error: &WireError) -> Refusal {
    if let WireKind::TooLarge { .. } = error.kind { too_large(path) } else { refusal(error) }
}

/// `None`: there is no such file.
pub(crate) async fn content(server: &Server, directory: &str, path: &str) -> Result<Option<Vec<u8>>, WireError> {
    let parts: Vec<String> = path.split('/').map(encode).collect();
    let address = format!("/api/fs/read/{}{}", parts.join("/"), location_query(Some(directory)));
    match server.get_bytes_with_limit(&address, LARGEST as u64).await {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if is_no_file(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Two contents that differ have different ones.
fn version(bytes: &[u8]) -> String {
    let hash = rune_core::blake3::hash(bytes);
    hash.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// OpenCode's client sends the bytes of a file only as an upload, to a name in the server's folder for those. The name may
/// lead out of it, which the server allows: it writes to any path.
///
/// The inner error is why the server didn't say that it wrote the file.
async fn write(server: &Server, directory: &str, path: &str, bytes: &[u8]) -> Result<Result<(), String>, Refusal> {
    if !directory.starts_with('/') || path.split('/').any(|part| part == "..") || path.starts_with('/') {
        return Err(Refusal::NotSupported(format!("{path} can't be written: it isn't in the project's folder.")));
    }
    let info = server.get("/api/info").await.map_err(|e| refusal(&e))?;
    let folder = info["paths"]["tmp"].as_str().unwrap_or_default();
    // The client puts it into `uploads` there, in a new folder.
    let deep = folder.split('/').filter(|part| !part.is_empty()).count() + 2;
    let name = format!("{}{}/{path}", "../".repeat(deep), directory.trim_matches('/'));
    let mut body = bytes;
    let sent = server.upload(directory, &name, &mut body, bytes.len() as u64, &mut |_| true).await;
    let sent = match sent {
        Ok(sent) => sent,
        Err(error) => {
            // The client hands on the server's status, and nothing else it said.
            let why = match error {
                UploadError::Aborted => "the upload was stopped".to_owned(),
                UploadError::Unauthorized(status) => format!("the server refused the sign-in ({status})"),
                UploadError::Redirected(status) => {
                    format!("something between here and the server answered in its place ({status})")
                }
                UploadError::Failed(why) => *why,
            };
            return Ok(Err(why));
        }
    };
    let meant = format!("{}/{path}", directory.trim_end_matches('/'));
    if sent != meant {
        return Err(Refusal::Failed(format!("{path} was written to {sent} instead of {meant}.")));
    }
    Ok(Ok(()))
}

/// Refuses a new file whose path has a link in it: only the server's computer knows where that leads. OpenCode leaves
/// links out of its lists and has no other question for them than a command.
async fn no_links(server: &Server, directory: &str, path: &str) -> Result<(), Refusal> {
    let unclear = |why: &str| Refusal::Failed(format!("{path} wasn't written: {why}."));
    let command = is_link(path).ok_or_else(|| unclear("its name has a backslash"))?;
    let query = location_query(Some(directory));
    let failed = |error: WireError| refusal(&error);
    let body = json!({"command": command, "timeout": 5000});
    let started = server.write("POST", &format!("/api/shell{query}"), Some(body)).await.map_err(failed)?;
    let mut info = started["data"].clone();
    let address = format!("/api/shell/{}{query}", info["id"].as_str().unwrap_or_default());
    while info["status"] == "running" {
        sleep_async(Duration::from_millis(10)).await;
        info = server.get(&address).await.map_err(failed)?["data"].take();
    }
    // It is only a record of the command by now.
    server.write("DELETE", &address, None).await.ok();
    match info["exit"].as_i64().filter(|_| info["status"] == "exited") {
        Some(1) => Ok(()),
        Some(0) => Err(Refusal::NotSupported(format!(
            "{path} can't be written: a link stands in its place or on the way to it, and may lead out of the project."
        ))),
        _ => Err(unclear("the server didn't say whether a link stands in its place")),
    }
}

/// The command that ends with 0 when something on `path` is a link, and with 1 otherwise. `None`: the shells don't agree
/// on how to write that name.
fn is_link(path: &str) -> Option<String> {
    if path.contains('\\') {
        return None;
    }
    let ends = path.match_indices('/').map(|(at, _)| at).chain([path.len()]);
    let looks = ends.map(|end| format!("[ -L './{}' ]", path[..end].replace('\'', "'\\''")));
    Some(looks.collect::<Vec<_>>().join(" || "))
}

/// The kinds that a view tells apart. Everything else is text, or bytes that nobody can show.
const KINDS: [(&str, &str); 14] = [
    ("md", "text/markdown"),
    ("html", "text/html"),
    ("htm", "text/html"),
    ("csv", "text/csv"),
    ("json", "application/json"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("pdf", "application/pdf"),
    ("mp4", "video/mp4"),
    ("mp3", "audio/mpeg"),
];

fn mime(path: &str, bytes: &[u8]) -> &'static str {
    let end = path.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase()).unwrap_or_default();
    let known = KINDS.iter().find(|(known, _)| *known == end).map(|(_, mime)| *mime);
    let text = || std::str::from_utf8(bytes).is_ok_and(|text| !text.contains('\0'));
    known.unwrap_or_else(|| if text() { "text/plain" } else { "application/octet-stream" })
}

// Terminals

async fn terminals(server: &Server, shared: &Shared, ticket: Option<Ticket>, session: String) -> Vec<Heard> {
    let look = shared.look();
    match server.terminal_list(&session).await {
        Ok(list) => {
            let terminals = list.into_iter().map(|info| Terminal {
                id: info.id,
                name: info.user_title.unwrap_or(info.title),
                runs: matches!(info.status, PtyStatus::Running),
            });
            vec![Heard::Terminals { session, look, terminals: terminals.collect() }]
        }
        Err(error) => vec![refused(ticket, terminal_refusal(&error))],
    }
}

async fn changed_terminals(
    server: &Server,
    shared: &Shared,
    ticket: Option<Ticket>,
    result: Result<(), WireError>,
    session: Option<String>,
) -> Vec<Heard> {
    if let Err(error) = result {
        return vec![refused(ticket, terminal_refusal(&error))];
    }
    let mut heard: Vec<Heard> = ticket.map(|ticket| Heard::Update(Update::Done(ticket))).into_iter().collect();
    if let Some(session) = session {
        heard.extend(terminals(server, shared, None, session).await);
    }
    heard
}

fn terminal_refusal(error: &WireError) -> Refusal {
    match error.kind {
        // A server without them doesn't know the address.
        WireKind::Status { status: 501, .. } => Refusal::NotSupported("This OpenCode server has no terminals.".into()),
        _ => refusal(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn different_contents_have_different_versions() {
        assert_eq!(version(b"a"), version(b"a"));
        assert_ne!(version(b"a"), version(b"b"));
        assert_ne!(version(b""), version(b"\0"));
    }

    #[test]
    fn every_part_of_a_path_is_looked_at_for_a_link() {
        assert_eq!(is_link("a b/it's.md").as_deref(), Some("[ -L './a b' ] || [ -L './a b/it'\\''s.md' ]"));
        assert_eq!(is_link("a\\b"), None);
    }

    #[test]
    fn a_file_is_known_by_its_name_or_its_content() {
        assert_eq!(mime("docs/A.MD", b"x"), "text/markdown");
        assert_eq!(
            (mime("Makefile", b"all:"), mime("data.bin", b"\0\x01")),
            ("text/plain", "application/octet-stream")
        );
    }
}
