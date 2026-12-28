//! The connection to the tracker: all records and every change after them, and changes of our own. How they talk is in
//! `format/README.md`.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use types::tracker::{Access, Content, Record, Save};

use crate::http::{self, Broken, Call};

/// The file in the data folder that says where the tracker is.
pub const ACCESS: &str = "tracker.json";

/// The tracker sends a comment every 15 seconds.
const SILENCE: Duration = Duration::from_secs(30);
/// How long to wait before looking for the tracker again.
const AGAIN: Duration = Duration::from_secs(1);

/// What this program changes in the tracker.
pub trait Tracker {
    /// Changes the record. [`News::Saved`] or [`News::NotSaved`] says how it went.
    fn save(&mut self, id: &str, revision: u64, content: Content);
}

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// Every record, at the start and after a break, and the number of the last change.
    All {
        revision: u64,
        records: Vec<Record>,
    },
    /// `None`: it was removed.
    Changed {
        revision: u64,
        id: String,
        record: Option<Box<Record>>,
    },
    Offline(String),
    /// A record that this program can't read, such as one of a kind that is newer than it.
    Unreadable(String),
    Saved(String),
    NotSaved {
        id: String,
        why: String,
    },
}

#[derive(Deserialize)]
struct List {
    revision: u64,
    records: Vec<Value>,
}

#[derive(Deserialize)]
struct Changed {
    revision: u64,
    id: String,
    record: Option<Value>,
}

/// Where the tracker is. `Ok(None)` while there is no file.
pub fn access(folder: &Path) -> Result<Option<Access>, String> {
    let file = folder.join(ACCESS);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(problem) if problem.kind() == ErrorKind::NotFound => return Ok(None),
        Err(problem) => return Err(format!("{} can't be read: {problem}", file.display())),
    };
    let access = serde_json::from_str(&text);
    access.map(Some).map_err(|problem| format!("{} has a mistake in it: {problem}", file.display()))
}

fn found(folder: &Path) -> Result<Access, String> {
    access(folder)?.ok_or_else(|| "The tracker isn't there yet.".to_owned())
}

/// The real one.
pub struct Connection {
    saves: Sender<(String, Save)>,
}

impl Tracker for Connection {
    fn save(&mut self, id: &str, revision: u64, content: Content) {
        self.saves.send((id.to_owned(), Save { revision, content })).expect("the thread that saves runs for good");
    }
}

/// Connects to the tracker that `folder` tells of, again and again. `tell` gets what it says, from other threads.
pub fn connect(folder: PathBuf, tell: impl Fn(News) + Clone + Send + 'static) -> Connection {
    let (saves, to_save) = channel();
    let (listener, teller) = (folder.clone(), tell.clone());
    thread::spawn(move || {
        loop {
            // It ends only when something went wrong.
            let Err(why) = listen(&listener, &teller);
            teller(News::Offline(why));
            thread::sleep(AGAIN);
        }
    });
    thread::spawn(move || save_all(&folder, &to_save, &tell));
    Connection { saves }
}

fn listen(folder: &Path, tell: &impl Fn(News)) -> Result<std::convert::Infallible, String> {
    let access = found(folder)?;
    let broken = |problem: Broken| format!("The tracker isn't there: {}", problem.words());
    let sign_in = format!("Bearer {}", access.tokens.delivery);
    let get = |path: &str| {
        let call = Call { method: "GET", base: &access.url, path, sign_in: &sign_in, body: None, silence: SILENCE };
        let answer = http::send(&call).map_err(broken)?;
        match answer.status {
            200 => Ok(answer),
            status => {
                let why = answer.text().unwrap_or_default();
                Err(format!("The tracker answered {status} to {path}: {why}"))
            }
        }
    };
    let text = get("/v1/records")?.text().map_err(broken)?;
    let list: List =
        serde_json::from_str(&text).map_err(|problem| format!("The tracker's list can't be read: {problem}"))?;
    let records = list.records.into_iter().filter_map(|record| read(record, tell)).collect();
    tell(News::All { revision: list.revision, records });

    let mut changes = get(&format!("/v1/changes?after={}", list.revision))?.body;
    loop {
        let event = http::event(&mut changes).map_err(|problem| format!("The tracker went away: {problem}"))?;
        let event = event.ok_or("The tracker went away.")?;
        let changed: Changed =
            serde_json::from_str(&event).map_err(|problem| format!("A change can't be read: {problem}"))?;
        let removed = changed.record.is_none();
        let record = changed.record.and_then(|record| read(record, tell)).map(Box::new);
        if removed || record.is_some() {
            tell(News::Changed { revision: changed.revision, id: changed.id, record });
        }
    }
}

/// One record that can't be read doesn't hide the others.
fn read(record: Value, tell: &impl Fn(News)) -> Option<Record> {
    let id = record["id"].as_str().unwrap_or("without an id").to_owned();
    match serde_json::from_value(record) {
        Ok(record) => Some(record),
        Err(problem) => {
            tell(News::Unreadable(format!("The tracker's record {id} can't be read: {problem}")));
            None
        }
    }
}

fn save_all(folder: &Path, to_save: &Receiver<(String, Save)>, tell: &impl Fn(News)) {
    for (id, save) in to_save {
        tell(match put(folder, &id, &save) {
            Ok(()) => News::Saved(id),
            Err(why) => News::NotSaved { id, why },
        });
    }
}

fn put(folder: &Path, id: &str, save: &Save) -> Result<(), String> {
    let access = found(folder)?;
    let body = serde_json::to_string(save).expect("a record is JSON");
    let path = format!("/v1/records/{id}");
    let sign_in = format!("Bearer {}", access.tokens.delivery);
    let call =
        Call { method: "PUT", base: &access.url, path: &path, sign_in: &sign_in, body: Some(&body), silence: SILENCE };
    let answer = http::send(&call).map_err(|problem| problem.words().to_owned())?;
    match answer.status {
        200 => Ok(()),
        status => Err(format!("The tracker answered {status}: {}", answer.text().unwrap_or_default())),
    }
}
