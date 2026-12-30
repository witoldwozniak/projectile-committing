//! Files, changes and terminals of a session's folder.

use std::time::Duration;

use opencode_kit::async_task::sleep_async;
use opencode_kit::client::{self, Server, UploadError, data_url};
use opencode_kit::integration::location_query;
use opencode_kit::persistent_pty::TerminalCreate;
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::{Value, json};
use types::agents::{Background, Entry, Refusal, Since, Terminal, Update};
use types::{Attachment, Change, ChangeKind, Ticket, Time};

use crate::calls::{Heard, refusal, refused};
use crate::display;
use crate::guard::{Shared, hold, is_no_file};
use crate::reasons::{note, plain};
use crate::save::{Saved, save};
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
    Within {
        directory: String,
        path: String,
    },
    StartGit {
        directory: String,
    },
    Terminals {
        session: String,
    },
    /// `folder` is where a conversation will work that the server doesn't have yet. It takes the terminal by the id that the
    /// conversation will have.
    StartTerminal {
        session: String,
        folder: Option<String>,
        name: String,
        command: Option<String>,
    },
    Running {
        #[cfg_attr(target_arch = "wasm32", expect(dead_code))]
        sessions: Vec<String>,
    },
    /// Which commands run in the background, of all sessions.
    Background,
    StopBackground {
        session: String,
        id: String,
    },
    BackgroundOutput {
        session: String,
        id: String,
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
        What::StartTerminal { session, folder, name, command } => {
            let terminal = TerminalCreate::new(&*name);
            let terminal = match command {
                // The server ends a terminal with its program, so the person's shell follows.
                Some(command) => {
                    let line = format!("{command}\nexec \"${{SHELL:-sh}}\"");
                    terminal.command(Some("sh".into()), vec!["-c".into(), line])
                }
                None => terminal,
            };
            // Without a folder the server starts it in the root of the file system.
            let folder = match folder {
                Some(folder) => Ok(Some(folder)),
                None => {
                    let info = server.get(&format!("/api/session/{session}")).await;
                    info.map(|info| info["data"]["location"]["directory"].as_str().map(str::to_owned))
                }
            };
            let started = match folder {
                Ok(folder) => server.terminal_create(&session, &terminal.cwd(folder)).await,
                Err(error) => Err(error),
            };
            // The title from the start goes as soon as the shell sets its own, and only one that is given later stays.
            let named = match started {
                Ok(info) => server.terminal_rename(&info.id, Some(&name)).await.map(|_| ()),
                Err(error) => return vec![refused(ticket, terminal_refusal(&error))],
            };
            let Err(error) = named else {
                return changed_terminals(server, shared, ticket, Ok(()), Some(session)).await;
            };
            // It runs all the same.
            let mut heard = terminals(server, shared, None, session).await;
            let why = terminal_refusal(&error);
            let why = format!("The terminal runs, but it may lose its name: {}", why.words());
            heard.push(refused(ticket, Refusal::Failed(why)));
            return heard;
        }
        What::EndTerminal { terminal, session } => {
            let ended = server.terminal_remove(&terminal).await;
            return changed_terminals(server, shared, ticket, ended, session).await;
        }
        What::Background => return background(server, shared, ticket).await,
        What::StopBackground { session, id } => {
            if let Err(error) = stop_background(server, shared, &session, &id).await {
                return vec![refused(ticket, refusal(&error))];
            }
            let mut heard: Vec<Heard> = ticket.map(|ticket| Heard::Update(Update::Done(ticket))).into_iter().collect();
            heard.extend(background(server, shared, None).await);
            return heard;
        }
        What::Watch { directory, path } => {
            let watched = format!("/api/experimental/fs/watch{}", location_query(Some(&directory)));
            let watched = server.write("POST", &watched, Some(json!({"path": path}))).await;
            // Nobody asked for it when it's only renewed.
            let watched = watched.map(|_| ticket.map(Update::Done));
            watched.map_err(|e| if is_no_file(&e) { no_file(&path) } else { refusal(&e) })
        }
        What::StartGit { directory } => {
            let path = format!("/api/vcs/init{}", location_query(Some(&directory)));
            match server.write("POST", &path, None).await {
                Ok(_) => Ok(ticket.map(Update::Done)),
                // Somebody was faster.
                Err(error) if error.status() == Some(409) => Ok(ticket.map(Update::Done)),
                Err(error) => Err(refusal(&error)),
            }
        }
        what => {
            let ticket = ticket.expect("only a command asks for this");
            read(server, shared, ticket, what).await.map(Some)
        }
    };
    match result {
        Ok(update) => update.map(Heard::Update).into_iter().collect(),
        Err(why) => vec![refused(ticket, why)],
    }
}

async fn read(server: &Server, shared: &Shared, ticket: Ticket, what: What) -> Result<Update, Refusal> {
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
            if !directory.starts_with('/') || path.split('/').any(|part| part == "..") || path.starts_with('/') {
                let why = format!("{path} can't be written: it isn't in the project's folder.");
                return Err(Refusal::NotSupported(why));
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
            match save(server, &directory, &path, before.as_deref(), text.as_bytes()).await? {
                Saved::Done => {}
                Saved::Not(why) => return Err(Refusal::Failed(format!("{path} wasn't written: {why}"))),
                Saved::Changed => {
                    return Err(Refusal::Changed(format!("{path} was changed since you opened it.")));
                }
                Saved::Unclear(why) => {
                    let now = content(server, &directory, &path).await.ok();
                    if now == Some(before) {
                        return Err(Refusal::Failed(format!("{path} wasn't written: {why}")));
                    }
                    if now.flatten().as_deref() != Some(text.as_bytes()) {
                        return Err(Refusal::Unsure(format!("{path} may not have been written whole: {why}")));
                    }
                }
            }
            Update::Written { ticket, version: version(text.as_bytes()) }
        }
        What::Changes { directory, since } => {
            let mut changes = changes(server, shared, &directory, since).await?;
            count_within(server, &directory, &mut changes).await;
            Update::Changes { ticket, changes }
        }
        What::Within { directory, path } => {
            let input = json!({ "path": path, "whole": true });
            let answer = display::ask(display::SETUPS, server, &directory, "within", &input).await;
            let answer = answer.map_err(|error| match display::refusal(&error, &directory) {
                types::agents::DisplayRefusal::NoPlugin => Refusal::Failed(
                    "The app can't look into it here. Start the app again, and if that doesn't help, install it anew."
                        .into(),
                ),
                types::agents::DisplayRefusal::Refused(why) => Refusal::Failed(why),
                types::agents::DisplayRefusal::Failed(_) => refusal(&error),
            })?;
            let rows = answer["files"].as_array();
            let rows = rows.ok_or_else(|| Refusal::Failed("What changed in it can't be read.".into()))?;
            let mut changes: Vec<Change> = rows.iter().filter_map(change).collect();
            count_within(server, &directory, &mut changes).await;
            Update::Changes { ticket, changes }
        }
        #[cfg(not(target_arch = "wasm32"))]
        What::Running { sessions } => {
            Update::Running { ticket, programs: crate::running::in_terminals(server, &sessions)? }
        }
        What::BackgroundOutput { session, id } => {
            let Some(directory) = shell_folder(server, shared, &session, &id, None).await.map_err(failed)? else {
                return Err(Refusal::Failed("The command has ended.".into()));
            };
            let (text, cut) = written(server, &directory, &id).await.map_err(failed)?;
            Update::BackgroundOutput { ticket, text, cut }
        }
        // The phone refuses the command itself.
        #[cfg(target_arch = "wasm32")]
        What::Running { .. } => return Err(Refusal::NotSupported("Terminals run on the computer.".into())),
        _ => unreachable!("answered before"),
    })
}

/// What changed in `directory`. The server gives an empty list too when it can't look, and right after it loaded the folder.
async fn changes(server: &Server, shared: &Shared, directory: &str, since: Since) -> Result<Vec<Change>, Refusal> {
    let mode = match since {
        Since::LastCommit => "working",
        Since::MainBranch => "branch",
    };
    let here = location_query(Some(directory));
    let get = async |path: String| {
        let answer = server.get(&path).await.map_err(|error| refusal(&error));
        answer.map(|mut answer| answer["data"].take())
    };
    let found = async || {
        let rows = get(format!("/api/vcs/diff{here}&mode={mode}&context={AROUND}")).await?;
        let rows = rows.as_array().ok_or_else(|| Refusal::Failed("The list of changes can't be read.".into()))?;
        Ok::<Vec<Change>, Refusal>(rows.iter().filter_map(change).collect())
    };
    let known = || shared.repositories.lock().expect("nobody panics while holding it");
    let rows = found().await?;
    if !rows.is_empty() {
        known().insert(directory.to_owned());
        return Ok(rows);
    }
    let mut patience = display::Patience::default();
    loop {
        let asked = display::ask(display::SETUPS, server, directory, "repository", &json!({})).await.ok();
        if let Some(why) = asked.as_ref().and_then(|answer| unseen(directory, answer)) {
            known().remove(directory);
            return Err(why);
        }
        if known().contains(directory) {
            return Ok(rows);
        }
        if !get(format!("/api/vcs{here}")).await?["provider"].is_null() {
            break;
        }
        if !patience.wait(server, directory).await {
            return Err(Refusal::Failed(if asked.is_some() { UNNOTICED.into() } else { unknown(directory) }));
        }
    }
    known().insert(directory.to_owned());
    found().await
}

/// Git can read the repository now, and the server looked before that.
const UNNOTICED: &str = "Changes can't be shown yet, because the agents were started before Git could read this folder. \
                         Close the app and open it again.";

/// The same without our plugin, which knows the reason.
fn unknown(directory: &str) -> String {
    format!(
        "Git finds no repository in {directory} that it can read, so it isn't known what changed. `git status` in a \
         terminal there says why."
    )
}

/// Why nobody could look, from the plugin's `answer` (`format/setups/repository.json`). `None`: Git can.
fn unseen(directory: &str, answer: &Value) -> Option<Refusal> {
    let says = answer["says"].as_str().unwrap_or_default();
    Some(Refusal::Failed(match answer["state"].as_str()? {
        "works" => return None,
        "none" => {
            let why = format!("The folder {directory} has no Git, so changes can't be shown.");
            return Some(Refusal::NoRepository(why));
        }
        "no_folder" => format!("The folder {directory} isn't there any more."),
        "no_git" => "Git isn't installed, and only Git knows what changed.".into(),
        "bare" => format!("{directory} is a repository without files of its own, so there is nothing to compare."),
        "not_yours" => {
            format!("{directory} belongs to another user of this computer, so Git doesn't read it. It says:\n{says}")
        }
        _ => format!("Git can't read the repository in {directory}. It says:\n{says}"),
    }))
}

/// In so many repositories of a project somebody looks. Each takes Git a moment.
const WITHIN: usize = 20;

/// Has the plugin count what changed in the repositories among `changes`. OpenCode isn't asked: it would load their folders, with
/// whatever plugins lie there.
async fn count_within(server: &Server, directory: &str, changes: &mut [Change]) {
    let repositories = changes.iter_mut().filter_map(|change| match &mut change.change {
        ChangeKind::Repository { changed } => Some((&change.path, changed)),
        _ => None,
    });
    for (path, changed) in repositories.take(WITHIN) {
        let input = json!({ "path": path, "whole": false });
        match display::ask(display::SETUPS, server, directory, "within", &input).await {
            Ok(answer) => *changed = answer["changed"].as_u64().and_then(|count| u32::try_from(count).ok()),
            // Nobody else knows.
            Err(error) if display::is_unavailable(&error) => return,
            // Git can't read this one. The click tells why.
            Err(_) => {}
        }
    }
}

/// Whether a row is about a repository inside of this one. Git names a new one like a folder, and one that it knows of has a mode
/// of its own. Of one that was taken away there is nothing to look into.
fn is_repository(path: &str, patch: &str) -> bool {
    let heading = patch.split("\n@@ ").next().unwrap_or_default();
    let mode = |line: &str| {
        ["new file mode ", "index "].iter().any(|word| line.starts_with(word)) && line.ends_with(" 160000")
    };
    path.ends_with('/') || !heading.contains("\ndeleted file mode ") && heading.lines().any(mode)
}

fn no_file(path: &str) -> Refusal {
    Refusal::NoFile { why: format!("There is no file {path}."), path: path.to_owned() }
}

fn entries(rows: &Value) -> Result<Vec<Entry>, Refusal> {
    let rows = rows.as_array().ok_or_else(|| Refusal::Failed("The list of files can't be read.".into()))?;
    let entry = |row: &Value| {
        let path = row["path"].as_str()?.trim_end_matches('/').to_owned();
        Some(Entry { path, folder: row["type"] == "directory" })
    };
    Ok(rows.iter().filter_map(entry).collect())
}

pub(crate) fn change(row: &Value) -> Option<Change> {
    let count = |key: &str| row[key].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let path = row["file"].as_str()?;
    Some(Change {
        path: path.to_owned(),
        change: match row["status"].as_str() {
            _ if is_repository(path, row["patch"].as_str().unwrap_or_default()) => {
                ChangeKind::Repository { changed: None }
            }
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
pub(crate) fn version(bytes: &[u8]) -> String {
    let hash = rune_core::blake3::hash(bytes);
    hash.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What is said when the server gives no reason.
pub(crate) const COULD_NOT: &str = "The app couldn't write it there";

/// Why the server didn't take a file, by the client's words for it.
fn not_taken(said: &str) -> String {
    let status = said.strip_prefix("Upload failed with status ").and_then(|status| status.parse().ok());
    let kind = match status {
        // It only says so when the file can't stand there, such as below another file.
        Some(500) => {
            note(said);
            return COULD_NOT.to_owned();
        }
        Some(status) => WireKind::Status { status, tag: None, message: None },
        None if said.contains("timed out") => WireKind::TimedOut,
        // A call before the upload has the usual form.
        None => match WireError::parse(said) {
            Some(error) => return plain(&error),
            None => {
                note(said);
                return "The app didn't take it".to_owned();
            }
        },
    };
    plain(&WireError::new("POST", "/api/fs/upload", kind))
}

/// OpenCode's client sends the bytes of a file only as an upload, to a name in the server's folder for those. The name may
/// lead out of it, which the server allows: it writes to any path. `place` is the whole path, and it is written over what
/// is there, so [`save`] is for the files of the person.
///
/// The inner error is why the server didn't say that it wrote the file.
pub(crate) async fn write(
    server: &Server,
    directory: &str,
    place: &str,
    bytes: &[u8],
) -> Result<Result<(), String>, Refusal> {
    let info = server.get("/api/info").await.map_err(|e| refusal(&e))?;
    let folder = info["paths"]["tmp"].as_str().unwrap_or_default();
    // The client puts it into `uploads` there, in a new folder.
    let deep = folder.split('/').filter(|part| !part.is_empty()).count() + 2;
    let name = format!("{}{}", "../".repeat(deep), place.trim_start_matches('/'));
    let mut body = bytes;
    let sent = server.upload(directory, &name, &mut body, bytes.len() as u64, &mut |_| true).await;
    let sent = match sent {
        Ok(sent) => sent,
        Err(error) => {
            // The client hands on the server's status, and nothing else it said.
            let why = match error {
                UploadError::Aborted => "the upload was stopped".to_owned(),
                UploadError::Unauthorized(status) => {
                    note(&format!("an upload was refused with {status}"));
                    "the sign-in was refused".to_owned()
                }
                UploadError::Redirected(status) => {
                    note(&format!("an upload was answered with {status}"));
                    "something on the way there answered in its place".to_owned()
                }
                UploadError::Failed(why) => not_taken(&why),
            };
            return Ok(Err(why));
        }
    };
    if sent != place {
        return Err(Refusal::Failed(format!("A file was written to {sent} instead of {place}.")));
    }
    Ok(Ok(()))
}

/// Refuses a new file whose path has a link in it: only the server's computer knows where that leads. OpenCode leaves
/// links out of its lists and has no other question for them than a command.
async fn no_links(server: &Server, directory: &str, path: &str) -> Result<(), Refusal> {
    let unclear = |why: &str| Refusal::Failed(format!("{path} wasn't written: {why}."));
    if path.contains('\\') {
        return Err(unclear("its name has a backslash"));
    }
    let ends = path.match_indices('/').map(|(at, _)| at).chain([path.len()]);
    let looks: Vec<Look> = ends.map(|end| ('L', &path[..end])).collect();
    match look(server, directory, &looks).await.map_err(|e| refusal(&e))? {
        Some(links) if links.contains(&true) => Err(Refusal::NotSupported(format!(
            "{path} can't be written: a link stands in its place or on the way to it, and may lead out of the project."
        ))),
        Some(_) => Ok(()),
        None => Err(unclear("the app couldn't find out whether a link stands in its place")),
    }
}

/// Whether there is anything at each of `paths`, also where the server shows nothing: outside of `directory`, or behind a
/// link that leads there. `None`: nobody can tell.
pub(crate) async fn exist(server: &Server, directory: &str, paths: &[&str]) -> Result<Vec<Option<bool>>, WireError> {
    let mut all = Vec::new();
    for paths in paths.chunks(50) {
        // A link that leads nowhere is something too: what is written there goes where it leads.
        let looks: Vec<Look> = paths.iter().flat_map(|path| [('e', *path), ('L', *path)]).collect();
        match look(server, directory, &looks).await? {
            Some(there) => all.extend(there.chunks(2).map(|there| Some(there.contains(&true)))),
            None => all.extend(paths.iter().map(|_| None)),
        }
    }
    Ok(all)
}

/// What the shell's `[` is asked about a path: `e` whether something is there, `L` whether it is a link.
type Look<'a> = (char, &'a str);

/// Has the server's shell answer `looks`. `None`: it isn't a shell that can, or it may not.
async fn look(server: &Server, directory: &str, looks: &[Look<'_>]) -> Result<Option<Vec<bool>>, WireError> {
    let Some(command) = command(looks) else { return Ok(None) };
    Ok(shell(server, directory, &command).await?.and_then(|said| answers(&said, looks.len())))
}

/// Whether the worktree `directory` certainly has no commit that would be lost with it, because it is on no branch.
pub(crate) async fn has_no_commit_of_its_own(server: &Server, directory: &str) -> bool {
    let count = "git rev-list --count --max-count=1 HEAD --not --branches --tags --remotes";
    let said = shell(server, directory, count).await;
    said.is_ok_and(|said| said.is_some_and(|said| said.trim() == "0"))
}

/// What `command` says in the server's shell. `None`: it didn't come to its end, or may not run.
pub(crate) async fn shell(server: &Server, directory: &str, command: &str) -> Result<Option<String>, WireError> {
    let query = location_query(Some(directory));
    let body = json!({"command": command, "timeout": 5000});
    let mut info = match server.write("POST", &format!("/api/shell{query}"), Some(body)).await {
        Ok(mut started) => started["data"].take(),
        Err(error) if error.status().is_some() => return Ok(None),
        Err(error) => return Err(error),
    };
    let address = format!("/api/shell/{}", info["id"].as_str().unwrap_or_default());
    while info["status"] == "running" {
        sleep_async(Duration::from_millis(10)).await;
        info = server.get(&format!("{address}{query}")).await?["data"].take();
    }
    let said = server.get(&format!("{address}/output{query}")).await;
    // It is only a record of the command by now.
    server.write("DELETE", &format!("{address}{query}"), None).await.ok();
    let is_done = info["status"] == "exited";
    Ok(said.ok().filter(|_| is_done).and_then(|said| said["data"]["output"].as_str().map(str::to_owned)))
}

/// The command that says 1 or 0 for each of `looks`, after a first 1. The names can be an agent's words, so nothing of
/// them stands in it: they are written as numbers, which no shell takes for anything else.
fn command(looks: &[Look]) -> Option<String> {
    let look = |(what, path): &Look| {
        // The shell drops it.
        if path.ends_with('\n') {
            return None;
        }
        let path = if path.starts_with('/') { (*path).to_owned() } else { format!("./{path}") };
        let numbers: String = path.bytes().map(|byte| format!("\\{byte:03o}")).collect();
        Some(format!("[ -{what} \"$(printf '{numbers}')\" ] && echo 1 || echo 0"))
    };
    // The folder itself is there. A shell that says otherwise doesn't know the question.
    let all: Option<Vec<String>> = [('e', ".")].iter().chain(looks).map(look).collect();
    Some(all?.join("\n"))
}

/// The answers to `count` looks in what the shell `said`.
fn answers(said: &str, count: usize) -> Option<Vec<bool>> {
    let lines: Vec<&str> = said.lines().map(str::trim).collect();
    let lines = &lines[lines.len().checked_sub(count + 1)?..];
    let all: Option<Vec<bool>> = lines.iter().map(|line| matches!(*line, "0" | "1").then_some(*line == "1")).collect();
    all.filter(|all| all[0]).map(|mut all| all.split_off(1))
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

/// What stands in a terminal's foreground when nothing runs in it.
const SHELLS: [&str; 13] =
    ["sh", "bash", "zsh", "fish", "dash", "ash", "ksh", "mksh", "csh", "tcsh", "nu", "xonsh", "elvish"];

/// The address of the list of a conversation's terminals.
pub(crate) fn list_of(session: &str) -> String {
    format!("/api/experimental/session/{}/terminal", encode(session))
}

/// Whether only a shell is in front, which waits. One that signs somebody in has a line before its name.
pub(crate) fn is_shell(info: &Value) -> bool {
    info["foregroundProcess"].as_str().is_some_and(|name| SHELLS.contains(&name.trim_start_matches('-')))
}

/// What somebody called the terminal, or else its shell.
pub(crate) fn name_of(info: &Value) -> String {
    info["userTitle"].as_str().or(info["title"].as_str()).unwrap_or_default().to_owned()
}

fn terminal(info: &Value) -> Terminal {
    let text = |key: &str| info[key].as_str().unwrap_or_default().to_owned();
    let runs = info["status"] == "running";
    let program = info["foregroundProcess"].as_str().filter(|_| runs && !is_shell(info)).map(str::to_owned);
    let named = info["userTitle"].is_string();
    Terminal { id: text("id"), name: name_of(info), named, folder: text("cwd"), program, runs }
}

async fn terminals(server: &Server, shared: &Shared, ticket: Option<Ticket>, session: String) -> Vec<Heard> {
    let look = shared.look();
    // OpenCode's own list leaves out what runs.
    match server.get(&list_of(&session)).await {
        Ok(list) => {
            let Some(list) = list["data"].as_array() else {
                return vec![refused(ticket, Refusal::Failed("The list of terminals can't be read.".into()))];
            };
            vec![Heard::Terminals { session, look, terminals: list.iter().map(terminal).collect() }]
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

// Commands in the background

/// Those that run, as OpenCode knows them. Those that ended with an earlier server stay in it for good.
const RUNNING: &str = "/api/experimental/job?kind=shell&status=running";
/// How much is read of what a command wrote, in bytes from its end.
const WRITTEN: u64 = 16 * 1024;

async fn listed(server: &Server) -> Result<Vec<Background>, WireError> {
    let answer = server.get(RUNNING).await?;
    let command = |info: &Value| {
        Some(Background {
            id: info["id"].as_str()?.to_owned(),
            session: info["sessionID"].as_str()?.to_owned(),
            command: info["command"].as_str()?.to_owned(),
            started: info["time"]["started"].as_f64()? as Time,
        })
    };
    let mut found: Vec<Background> = answer["data"].as_array().into_iter().flatten().filter_map(command).collect();
    found.sort_by(|a, b| (a.started, &a.id).cmp(&(b.started, &b.id)));
    Ok(found)
}

fn output(directory: &str, id: &str, cursor: u64, limit: u64) -> String {
    let place = location_query(Some(directory));
    format!("/api/shell/{}/output{place}&cursor={cursor}&limit={limit}", encode(id))
}

/// The folder in which the server runs the command `id`. `None`: it doesn't run it, whatever the list says. `since`: when it was
/// started, to look also where its conversation was before it moved.
async fn shell_folder(
    server: &Server,
    shared: &Shared,
    session: &str,
    id: &str,
    since: Option<Time>,
) -> Result<Option<String>, WireError> {
    let known = hold(&shared.shells).get(id).cloned();
    if let Some(folder) = known {
        return Ok(runs_in(server, &folder, id).await?.then_some(folder));
    }
    let info = match server.get(&format!("/api/session/{}", encode(session))).await {
        Ok(info) => info,
        Err(error) if error.status() == Some(404) => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut found = None;
    if let Some(folder) = info["data"]["location"]["directory"].as_str()
        && runs_in(server, folder, id).await?
    {
        found = Some(folder.to_owned());
    } else if let Some(since) = since {
        for folder in left(server, session, since).await? {
            if runs_in(server, &folder, id).await? {
                found = Some(folder);
                break;
            }
        }
    }
    if let Some(folder) = &found {
        hold(&shared.shells).insert(id.to_owned(), folder.clone());
    }
    Ok(found)
}

async fn runs_in(server: &Server, folder: &str, id: &str) -> Result<bool, WireError> {
    match server.get(&output(folder, id, 0, 1)).await {
        Ok(_) => Ok(true),
        Err(error) if error.status() == Some(404) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The folders that the conversation left `since` then, the newest first.
async fn left(server: &Server, session: &str, since: Time) -> Result<Vec<String>, WireError> {
    const PAGE: usize = 100;
    let of = format!("/api/session/{}/message?limit={PAGE}", encode(session));
    let mut folders = Vec::new();
    let mut path = format!("{of}&order=desc");
    loop {
        let page = server.get(&path).await?;
        let rows = page["data"].as_array().map(Vec::as_slice).unwrap_or_default();
        let moves = rows.iter().filter(|row| row["type"] == "location-switched");
        folders.extend(moves.filter_map(|row| row["previous"]["location"]["directory"].as_str().map(str::to_owned)));
        // A reply that takes long to begin has an earlier time than what comes before it, so one alone says nothing.
        let is_older = |row: &Value| row["time"]["created"].as_f64().is_some_and(|at| (at as Time) < since);
        match page["cursor"]["next"].as_str() {
            Some(next) if rows.len() >= PAGE && !rows.iter().all(is_older) => {
                path = format!("{of}&cursor={}", encode(next))
            }
            _ => return Ok(folders),
        }
    }
}

async fn running(server: &Server, shared: &Shared) -> Result<Vec<Background>, WireError> {
    let mut found = Vec::new();
    for command in listed(server).await? {
        if hold(&shared.ended).contains(&command.id) {
            continue;
        }
        match shell_folder(server, shared, &command.session, &command.id, Some(command.started)).await {
            // It never comes back, and the list has it for good.
            Ok(None) => _ = hold(&shared.ended).insert(command.id),
            // One that can't be looked up is said rather than left out.
            Ok(Some(_)) | Err(_) => found.push(command),
        }
    }
    Ok(found)
}

async fn background(server: &Server, shared: &Shared, ticket: Option<Ticket>) -> Vec<Heard> {
    let look = shared.look();
    match running(server, shared).await {
        Ok(commands) => vec![Heard::Background { look, commands }],
        Err(error) => {
            let why = format!("Commands that agents left running may be missing: {}", refusal(&error).words());
            vec![refused(ticket, Refusal::Failed(why))]
        }
    }
}

/// OpenCode tells the agent only that it was "Cancelled", and wakes it. It could start its server again at once, so it hears first
/// who did it.
async fn stop_background(server: &Server, shared: &Shared, session: &str, id: &str) -> Result<(), WireError> {
    let command = listed(server).await?.into_iter().find(|one| one.id == id && one.session == session);
    // Otherwise it has ended by itself, or with an earlier server.
    let Some(command) = command else { return Ok(()) };
    if shell_folder(server, shared, session, id, Some(command.started)).await?.is_none() {
        return Ok(());
    }
    let quoted: Vec<String> = command.command.lines().map(|line| format!("> {line}")).collect();
    let text = format!(
        "The user stops this command, which you left running in the background:\n{}\nDon't start it again unless they ask \
         for it. When something of your work needs it, say so.",
        quoted.join("\n")
    );
    let whole = types::unseen::name(command.command.trim());
    let mut line: String = whole.chars().take(80).collect();
    if line.len() < whole.len() {
        line.push('…');
    }
    let body = json!({
        "id": client::message_id(),
        "text": text,
        "description": format!("You stopped a command: {line}"),
        "resume": false,
    });
    server.write("POST", &format!("/api/session/{}/synthetic", encode(session)), Some(body)).await?;
    server.write("POST", &format!("/api/experimental/job/{}/cancel", encode(id)), None).await?;
    Ok(())
}

/// The end of what the command `id` wrote, and whether there is more before that.
async fn written(server: &Server, directory: &str, id: &str) -> Result<(String, bool), WireError> {
    let size = server.get(&output(directory, id, 0, 1)).await?["data"]["size"].as_u64().unwrap_or_default();
    let begins = size.saturating_sub(WRITTEN);
    let answer = server.get(&output(directory, id, begins, WRITTEN)).await?;
    let text = answer["data"]["output"].as_str().unwrap_or_default();
    // It begins in the middle of a line, or of a letter.
    let whole = if begins > 0 { text.split_once('\n').map_or(text, |(_, rest)| rest) } else { text };
    Ok((as_seen(whole), begins > 0))
}

/// What a terminal would show of `text`, without colors: the codes for it are left out, and of a line that was written again and
/// again, such as a bar that grows, the last state counts.
fn as_seen(text: &str) -> String {
    let mut seen = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\u{1b}' => match letters.next() {
                // Up to its last letter, such as "31m".
                Some('[') => _ = letters.by_ref().find(|letter| ('@'..='~').contains(letter)),
                // Such as the title of the window. It ends with a bell or with a code of its own.
                Some(']') => {
                    while let Some(letter) = letters.next() {
                        if letter == '\u{7}' || (letter == '\u{1b}' && letters.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if letters.peek() == Some(&'\n') => {}
            '\r' if letters.peek().is_some() => seen.truncate(seen.rfind('\n').map_or(0, |end| end + 1)),
            '\n' | '\t' => seen.push(letter),
            letter if letter.is_control() => {}
            letter => seen.push(letter),
        }
    }
    seen
}

fn terminal_refusal(error: &WireError) -> Refusal {
    match error.kind {
        // A server without them doesn't know the address.
        WireKind::Status { status: 501, .. } => {
            Refusal::NotSupported("There are no terminals on the computer where the agents work.".into())
        }
        _ => refusal(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_command_wrote_is_read_without_the_codes_for_a_terminal() {
        for (written, seen) in [
            ("plain\n\ttext\n", "plain\n\ttext\n"),
            ("\u{1b}[32mready\u{1b}[0m on \u{1b}[1;4mport 3000\u{1b}[22;24m\n", "ready on port 3000\n"),
            ("one\r\ntwo\r\n", "one\ntwo\n"),
            ("start\n10 %\r20 %\r100 %\nend", "start\n100 %\nend"),
            ("20 %\r", "20 %"),
            ("\u{1b}]0;title\u{7}a\u{1b}]8;;https://example.com\u{1b}\\b", "ab"),
            ("cut off \u{1b}[3", "cut off "),
            ("bell\u{7} and back\u{8}", "bell and back"),
        ] {
            assert_eq!(as_seen(written), seen, "{written:?}");
        }
    }

    #[test]
    fn a_repository_is_told_from_a_file_by_its_mode() {
        let heading = |lines: &str| format!("diff --git a/a b/a\n{lines}\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n");
        for (path, patch, wanted) in [
            ("a/", String::new(), true),
            ("a", heading("index 1a2b3c4..5d6e7f8 160000") + "-Subproject commit 1\n+Subproject commit 2\n", true),
            ("a", heading("new file mode 160000\nindex 0000000..5d6e7f8"), true),
            ("a", heading("deleted file mode 160000\nindex 5d6e7f8..0000000"), false),
            // The number of a content can end in the same way, and what a file says isn't its heading.
            ("a", heading("new file mode 100644\nindex 0000000..a160000"), false),
            ("a", heading("index 1a2b3c4..5d6e7f8 100644") + "+index 1 160000\n", false),
        ] {
            assert_eq!(is_repository(path, &patch), wanted, "{path} {patch}");
        }
    }

    #[test]
    fn a_terminal_says_what_runs_in_it_besides_its_shell() {
        let info = |status: &str, program: Value| {
            json!({"id": "pty_1", "title": "keeper@tower:/", "userTitle": "Terminal 1", "cwd": "/work", "status": status,
                "foregroundProcess": program})
        };
        for (status, program, wanted) in [
            ("running", json!("bun"), (Some("bun"), true)),
            ("running", json!("-zsh"), (None, true)),
            ("running", Value::Null, (None, true)),
            ("exited", json!("bun"), (None, false)),
            ("odd", json!("bun"), (None, false)),
        ] {
            let found = terminal(&info(status, program));
            assert_eq!((found.program.as_deref(), found.runs), wanted, "{status}");
            assert_eq!((&*found.id, &*found.name, &*found.folder), ("pty_1", "Terminal 1", "/work"));
            assert!(found.named);
        }
        let says_so = json!({"id": "pty_2", "title": "Terminal 1", "status": "running"});
        assert_eq!((&*terminal(&says_so).name, terminal(&says_so).named), ("Terminal 1", false));
    }

    #[test]
    fn a_file_that_was_not_taken_has_a_reason_without_the_clients_words() {
        for (said, why) in [
            ("Upload failed with status 500", "The app couldn't write it there"),
            ("Upload failed with status 413", "This is too large"),
            (
                "Upload timed out waiting for server response",
                "There was no answer in time from the part of the app that runs the agents",
            ),
            ("Upload failed", "The app didn't take it"),
            (
                "GET /api/info: connection failed: Connection refused (os error 111)",
                "The agents can't be reached right now, because the part of the app that runs them isn't running",
            ),
        ] {
            assert_eq!(not_taken(said), why);
        }
    }

    #[test]
    fn different_contents_have_different_versions() {
        assert_eq!(version(b"a"), version(b"a"));
        assert_ne!(version(b"a"), version(b"b"));
        assert_ne!(version(b""), version(b"\0"));
    }

    /// Whatever an agent calls a file, a shell of the server must not run it.
    #[test]
    fn nothing_of_a_name_stands_in_the_command_that_asks_for_it() {
        let names = ["a b/it's.md", "$(touch x)", "`x`", "\"; x; \"", "a & calc", "%s\\n", "-e", "ż\nx"];
        for name in names {
            let command = command(&[('e', name)]).unwrap();
            let line = command.lines().nth(1).unwrap();
            let numbers = line.strip_prefix("[ -e \"$(printf '").and_then(|line| line.split_once('\''));
            let (numbers, rest) = numbers.unwrap();
            assert!(numbers.chars().all(|c| c == '\\' || c.is_ascii_digit()), "{line}");
            assert_eq!((rest, command.lines().count()), (")\" ] && echo 1 || echo 0", 2));
        }
        assert_eq!(command(&[('e', "a\n")]), None);
    }

    #[test]
    fn only_a_shell_that_understands_the_question_is_believed() {
        assert_eq!(answers("hello\n1\n0\n1\n", 2), Some(vec![false, true]));
        assert_eq!(answers("0\n0\n0\n", 2), None, "it says that not even the folder is there");
        assert_eq!((answers("1\n0\n", 2), answers("", 0), answers("1\nno\n", 1)), (None, None, None));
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
