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
use tracker::http;
use types::tracker::{Access, Content, FORMAT, KINDS, Record, Save};

/// The file in the data folder that says where the tracker is.
pub const ACCESS: &str = "tracker.json";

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
        /// Names the row of changes that the revisions count. It is another one when an older file took the place of the
        /// records.
        history: String,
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
    /// A record of a kind that this program knows, and that it can't read.
    Unreadable {
        id: String,
        why: String,
    },
    Saved(String),
    NotSaved {
        id: String,
        why: String,
        /// The same may work later. Sending it again is safe, also when it was saved after all.
        again: bool,
    },
}

#[derive(Deserialize)]
struct Health {
    format: u32,
}

#[derive(Deserialize)]
struct List {
    /// A tracker from before it had this has only one.
    #[serde(default)]
    history: String,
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
    access(folder)?.ok_or_else(|| "The part of the app that keeps tasks isn't there yet.".to_owned())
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
    let get = |path: &str| {
        let (line, health) = http::open(&access).map_err(|broken| broken.to_string())?;
        let health: Health = serde_json::from_str(&health)
            .map_err(|problem| format!("The part of the app that keeps tasks can't be read: {problem}"))?;
        if health.format != FORMAT {
            let theirs = health.format;
            return Err(format!(
                "The part of the app that keeps tasks is of another version (format {theirs}, and here {FORMAT}). Close the app and open it again."
            ));
        }
        let answer = line.call(&access.tokens.delivery, "GET", path, "").map_err(|broken| broken.to_string())?;
        match answer.status {
            200 => Ok(answer),
            status => {
                let why = answer.text().unwrap_or_default();
                Err(format!("The part of the app that keeps tasks answered {status} to {path}: {why}"))
            }
        }
    };
    let text = get("/v1/records")?
        .text()
        .map_err(|problem| format!("The part of the app that keeps tasks went away: {problem}"))?;
    let list: List =
        serde_json::from_str(&text).map_err(|problem| format!("The saved tasks can't be read: {problem}"))?;
    let records = list.records.into_iter().filter_map(|record| read(record, tell)).collect();
    tell(News::All { history: list.history, revision: list.revision, records });

    for line in get(&format!("/v1/changes?after={}", list.revision))?.lines() {
        let line = line.map_err(|problem| format!("The part of the app that keeps tasks went away: {problem}"))?;
        // Each change is one line. The others are its number, its name and comments.
        let Some(change) = line.strip_prefix("data: ") else { continue };
        let changed: Changed =
            serde_json::from_str(change).map_err(|problem| format!("A change can't be read: {problem}"))?;
        let removed = changed.record.is_none();
        let record = changed.record.and_then(|record| read(record, tell)).map(Box::new);
        if removed || record.is_some() {
            tell(News::Changed { revision: changed.revision, id: changed.id, record });
        }
    }
    Err("The part of the app that keeps tasks went away.".into())
}

/// One record that can't be read doesn't hide the others. A kind that is newer than this program is none of its business.
fn read(record: Value, tell: &impl Fn(News)) -> Option<Record> {
    if !record["kind"].as_str().is_some_and(|kind| KINDS.contains(&kind)) {
        return None;
    }
    let id = record["id"].as_str().unwrap_or("without an id").to_owned();
    match serde_json::from_value(record) {
        Ok(record) => Some(record),
        Err(problem) => {
            tell(News::Unreadable {
                why: format!("One of the saved tasks or notes can't be read, {id}: {problem}"),
                id,
            });
            None
        }
    }
}

fn save_all(folder: &Path, to_save: &Receiver<(String, Save)>, tell: &impl Fn(News)) {
    for (id, save) in to_save {
        tell(match put(folder, &id, &save) {
            Ok(()) => News::Saved(id),
            Err((why, again)) => News::NotSaved { id, why, again },
        });
    }
}

/// When it fails, why, and whether the same may work later.
fn put(folder: &Path, id: &str, save: &Save) -> Result<(), (String, bool)> {
    let access = found(folder).map_err(|why| (why, true))?;
    let body = serde_json::to_string(save).expect("a record is JSON");
    let (line, _) = http::open(&access).map_err(|broken| (broken.to_string(), true))?;
    let answer = line.call(&access.tokens.delivery, "PUT", &format!("/v1/records/{id}"), &body);
    let answer = answer.map_err(|broken| (broken.to_string(), true))?;
    match answer.status {
        200 => Ok(()),
        // `failed` or `unsure`: not saved, or not known to be safe on the disk.
        status => Err((
            format!("The part of the app that keeps tasks answered {status}: {}", answer.text().unwrap_or_default()),
            status >= 500,
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::time::Instant;

    use types::tracker::{Author, Reminder};

    use super::*;
    use crate::files::tests::nowhere;

    fn example(name: &str) -> Value {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../format/tracker").join(name);
        serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
    }

    /// Answers as the examples in `format/tracker/` do. The list also has a record of a kind that nobody knows yet, and
    /// one that is broken. A change
    /// needs the right body. `asked` gets each call: its first line, its sign-in and its body.
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Answers a challenge as the tracker with the secret from `access.json` does.
    fn prove(reader: &mut impl std::io::BufRead, stream: &mut TcpStream, format: u32) {
        let head: Vec<String> = reader.lines().map(Result::unwrap).take_while(|line| !line.is_empty()).collect();
        let challenge = head[0].strip_prefix("GET /v1/health?challenge=").expect("a challenge first");
        let challenge = challenge.strip_suffix(" HTTP/1.1").unwrap();
        assert!(!head.iter().any(|line| line.starts_with("authorization")), "{head:?}");
        let access = example("access.json");
        let secret = access["file"]["proof"].as_str().unwrap();
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
        let port = stream.local_addr().unwrap().port();
        let proof = hex(ring::hmac::sign(&key, format!("{port}:{challenge}").as_bytes()).as_ref());
        let health = format!("{{\"format\": {format}, \"proof\": \"{proof}\"}}");
        write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{health}", health.len()).unwrap();
    }

    fn stand_in(listener: TcpListener, asked: mpsc::Sender<(String, String, String)>) {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            prove(&mut reader, &mut stream, FORMAT);
            let mut lines = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                match line.trim_end() {
                    "" => break,
                    line => lines.push(line.to_owned()),
                }
            }
            let header = |name: &str| lines.iter().find_map(|line| line.strip_prefix(name)).unwrap_or("").to_owned();
            let mut body = vec![0; header("content-length: ").parse().unwrap_or(0)];
            reader.read_exact(&mut body).unwrap();
            let call = lines[0].trim_end_matches(" HTTP/1.1").to_owned();
            asked.send((call.clone(), header("authorization: "), String::from_utf8(body).unwrap())).unwrap();
            let (status, answer) = match &*call {
                "GET /v1/records" => {
                    let mut list = example("list.json")["response"]["body"].take();
                    let mut unknown = list["records"][0].clone();
                    (unknown["id"], unknown["kind"]) = ("dance_1".into(), "dance".into());
                    let mut broken = list["records"][0].clone();
                    (broken["id"], broken["fields"]) = ("project_9".into(), Value::Null);
                    list["records"].as_array_mut().unwrap().splice(1..1, [unknown, broken]);
                    (200, list.to_string())
                }
                call if call.starts_with("GET /v1/changes") => {
                    (200, example("changes.json")["response"]["text"].as_str().unwrap().to_owned())
                }
                "PUT /v1/records/reminder_1" => (200, "{}".into()),
                "PUT /v1/records/reminder_3" => (500, "{\"error\": \"unsure\"}".into()),
                _ => (409, example("conflict.json")["response"]["body"].to_string()),
            };
            write!(stream, "HTTP/1.1 {status} X\r\n\r\n{answer}").unwrap();
        }
    }

    type Stranger = Box<dyn FnOnce(&mut TcpStream) + Send>;

    /// Whoever took the tracker's address after a crash hears a challenge, and nothing else.
    fn meet(answer: impl FnOnce(&mut TcpStream) + Send + 'static) -> (String, String, Duration) {
        let folder = nowhere();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut access = example("access.json")["file"].take();
        access["url"] = format!("http://{}", listener.local_addr().unwrap()).into();
        crate::files::write(&folder.join(ACCESS), &access).unwrap();
        let stranger = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            answer(&mut stream);
            let mut heard = Vec::new();
            // It ends when the other side hangs up, maybe not politely.
            stream.read_to_end(&mut heard).ok();
            String::from_utf8(heard).unwrap()
        });
        let start = Instant::now();
        let on = types::tracker::MessageRef { session: "ses_1".into(), message: "msg_1".into() };
        let content = Content::Reminder(Reminder { on, at: 1, note: "private words".into(), done: true });
        let (why, again) = put(&folder, "reminder_1", &Save { revision: 7, content }).unwrap_err();
        assert!(again, "the tracker may come back");
        let took = start.elapsed();
        fs::remove_dir_all(folder).unwrap();
        (stranger.join().unwrap(), why, took)
    }

    #[test]
    fn a_stranger_gets_no_token_and_can_neither_fill_the_memory_nor_keep_the_program_waiting() {
        let say = |answer: &str| {
            let answer = answer.to_owned();
            Box::new(move |stream: &mut TcpStream| drop(stream.write_all(answer.as_bytes())))
        };
        let wrong = format!("HTTP/1.1 200 OK\r\ncontent-length: 76\r\n\r\n{{\"proof\": \"{}\"}}", "0".repeat(64));
        let strangers: [Stranger; 6] = [
            say("HTTP/1.1 200 OK\r\ncontent-length: 99999999\r\n\r\n{}"),
            say("HTTP/1.1 200 OK\r\n\r\n{}"),
            say(&wrong),
            say("HTTP/1.1 404 No\r\ncontent-length: 0\r\n\r\n"),
            // A head that never ends.
            Box::new(|stream| while stream.write_all(&[b'x'; 4096]).is_ok() {}),
            // A byte now and then: each comes in time, and all of them don't.
            Box::new(|stream| {
                while stream.write_all(b"x").is_ok() {
                    thread::sleep(Duration::from_millis(200));
                }
            }),
        ];
        for (at, stranger) in strangers.into_iter().enumerate() {
            let (heard, why, took) = meet(stranger);
            assert!(!["token", "PUT", "private", "proof-of"].iter().any(|word| heard.contains(word)), "{at}: {heard}");
            assert!(!why.is_empty() && took < Duration::from_secs(15), "{at}: {why} after {took:?}");
        }
    }

    #[test]
    fn a_tracker_with_another_format_is_said_and_left_alone() {
        let folder = nowhere();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut access = example("access.json")["file"].take();
        access["url"] = format!("http://{}", listener.local_addr().unwrap()).into();
        crate::files::write(&folder.join(ACCESS), &access).unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                prove(&mut reader, &mut stream, 2);
                assert_eq!(reader.read(&mut [0]).unwrap(), 0, "it isn't asked for anything");
            }
        });
        let Err(why) = listen(&folder, &|news| panic!("{news:?}"));
        assert!(why.contains("(format 2, and here 1)"), "{why}");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_records_and_every_change_after_them_come_and_changes_go_out() {
        const LONG: Duration = Duration::from_secs(10);
        let folder = nowhere();
        let (tell, told) = mpsc::channel();
        let mut tracker = connect(folder.clone(), move |news| drop(tell.send(news)));
        assert_eq!(
            told.recv_timeout(LONG),
            Ok(News::Offline("The part of the app that keeps tasks isn't there yet.".into()))
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut access = example("access.json")["file"].take();
        access["url"] = format!("http://{}", listener.local_addr().unwrap()).into();
        let (ask, asked) = mpsc::channel();
        thread::spawn(move || stand_in(listener, ask));
        crate::files::write(&folder.join(ACCESS), &access).unwrap();

        let next = || told.recv_timeout(LONG).unwrap();
        let mut news = next();
        while matches!(news, News::Offline(_)) {
            news = next();
        }
        assert!(matches!(&news, News::Unreadable { id, .. } if id == "project_9"), "{news:?}");
        let list = example("list.json")["response"]["body"].take();
        let revision = list["revision"].as_u64().unwrap();
        let News::All { revision: at, records, .. } = next() else { panic!("not the list") };
        assert_eq!((at, records.len()), (revision, list["records"].as_array().unwrap().len()));
        let News::Changed { id, record: Some(record), .. } = next() else { panic!("not a change") };
        assert_eq!((&*id, record.changed.by), ("reaction_2", Author::User));
        assert!(matches!(next(), News::Changed { id, record: None, .. } if id == "reaction_2"));
        assert!(matches!(next(), News::Offline(_)), "the end is said");
        let bearer = "Bearer delivery-token".to_owned();
        assert_eq!(asked.recv().unwrap(), ("GET /v1/records".into(), bearer.clone(), String::new()));
        let changes = format!("GET /v1/changes?after={revision}");
        assert_eq!(asked.recv().unwrap(), (changes, bearer.clone(), String::new()));

        let on = types::tracker::MessageRef { session: "ses_1".into(), message: "msg_1".into() };
        let done = Content::Reminder(Reminder { on, at: 1, note: "Look".into(), done: true });
        tracker.save("reminder_1", 7, done.clone());
        tracker.save("reminder_2", 7, done.clone());
        tracker.save("reminder_3", 7, done.clone());
        let mut saves = std::iter::from_fn(|| told.recv_timeout(LONG).ok())
            .filter(|news| matches!(news, News::Saved(_) | News::NotSaved { .. }));
        assert_eq!(saves.next(), Some(News::Saved("reminder_1".into())));
        let mut refused = || match saves.next() {
            Some(News::NotSaved { id, why, again }) => (id, why.contains("409"), again),
            other => panic!("{other:?}"),
        };
        assert_eq!(refused(), ("reminder_2".into(), true, false));
        assert_eq!(refused(), ("reminder_3".into(), false, true), "it may be saved, so it is sent again");
        let (_, sign_in, body) = asked.iter().find(|(call, ..)| call.starts_with("PUT")).unwrap();
        assert_eq!(sign_in, bearer);
        assert_eq!(serde_json::from_str::<Save>(&body).unwrap(), Save { revision: 7, content: done });
        fs::remove_dir_all(folder).unwrap();
    }
}
