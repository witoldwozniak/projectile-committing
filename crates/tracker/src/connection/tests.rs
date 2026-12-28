use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::time::Instant;

use serde_json::json;
use types::tracker::Tokens;

use super::*;

/// A tracker that gives each caller the next answer, and then stops.
fn answering(answers: Vec<String>) -> (tempfile::Folder, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let tokens = Tokens { window: "w".into(), agents: "a".into(), delivery: "d".into() };
    let folder = tempfile::Folder::new();
    std::fs::write(folder.access(), serde_json::to_string(&Access { url, tokens }).unwrap()).unwrap();
    let asked = thread::spawn(move || {
        let answer = |answer: String| {
            let (mut caller, _) = listener.accept().unwrap();
            let mut asked = [0; 4096];
            let read = caller.read(&mut asked).unwrap();
            caller.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&asked[..read]).lines().next().unwrap_or_default().to_owned()
        };
        answers.into_iter().map(answer).collect()
    });
    (folder, asked)
}

mod tempfile {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    pub struct Folder(PathBuf);

    impl Folder {
        pub fn new() -> Folder {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!("connection-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir(&folder).unwrap();
            Folder(folder)
        }

        pub fn access(&self) -> PathBuf {
            self.0.join("tracker.json")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }
}

fn whole(status: u16, body: &Value) -> String {
    let body = body.to_string();
    format!("HTTP/1.1 {status} -\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

fn record(id: &str, revision: u64, kind: &str) -> Value {
    let mark = json!({"by": "user", "at": 1});
    let on = json!({"session": "ses_1", "message": "msg_1"});
    json!({"id": id, "revision": revision, "made": mark, "changed": mark, "kind": kind,
        "fields": {"on": on, "emoji": "👍"}})
}

fn health(format: u32) -> String {
    whole(200, &json!({"program": "projectile-committing-tracker", "format": format}))
}

/// What a connection hears until `enough`.
fn heard(connection: &mut Connection, enough: impl Fn(&[Update]) -> bool) -> Vec<Update> {
    let (start, mut heard) = (Instant::now(), Vec::new());
    while !enough(&heard) {
        assert!(start.elapsed() < Duration::from_secs(10), "{heard:?}");
        heard.extend(connection.poll());
        thread::sleep(Duration::from_millis(2));
    }
    heard
}

fn connected(folder: &tempfile::Folder) -> Connection {
    let mut connection = Connection::new(folder.access());
    connection.connect(Arc::new(|| {}));
    connection
}

#[test]
fn a_kind_from_a_newer_tracker_is_left_out_and_the_rest_arrives() {
    let list = json!({"revision": 2, "records": [record("lamp_1", 1, "lamp"), record("reaction_1", 2, "reaction")]});
    let change = |revision: u64, record: Value| {
        let id = record["id"].clone();
        format!(
            "id: {revision}\nevent: change\ndata: {}\n\n",
            json!({"revision": revision, "id": id, "record": record})
        )
    };
    let news =
        change(3, record("lamp_2", 3, "lamp")) + ": still here\n\n" + &change(4, record("reaction_2", 4, "reaction"));
    // In two chunks that end in the middle of a line, as a network may cut them.
    let (one, two) = news.split_at(40);
    let chunk = |part: &str| format!("{:x}\r\n{part}\r\n", part.len());
    let changes = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{}{}0\r\n\r\n", chunk(one), chunk(two));
    let (folder, asked) = answering(vec![health(FORMAT), whole(200, &list), changes]);
    let heard = heard(&mut connected(&folder), |heard| matches!(heard.last(), Some(Update::Offline(_))));
    let [Update::All(all), Update::Record(new), Update::Offline(_)] = &heard[..] else { panic!("{heard:?}") };
    assert_eq!((all.len(), &*all[0].id, &*new.id), (1, "reaction_1", "reaction_2"));
    assert_eq!(asked.join().unwrap()[2], "GET /v1/changes?after=2 HTTP/1.1");
}

#[test]
fn a_known_kind_that_cannot_be_read_is_said() {
    let list = json!({"revision": 1, "records": [record("issue_1", 1, "issue")]});
    let (folder, _asked) = answering(vec![health(FORMAT), whole(200, &list)]);
    let heard = heard(&mut connected(&folder), |heard| !heard.is_empty());
    assert!(matches!(&heard[0], Update::Offline(why) if why.contains("issue_1")), "{heard:?}");
}

#[test]
fn a_tracker_with_another_format_is_not_listened_to() {
    let (folder, _asked) = answering(vec![health(FORMAT + 1)]);
    let heard = heard(&mut connected(&folder), |heard| !heard.is_empty());
    assert!(matches!(&heard[0], Update::Offline(why) if why.contains("Update the older one")), "{heard:?}");
}

#[test]
fn without_a_tracker_a_change_is_refused_at_once() {
    let folder = tempfile::Folder::new();
    let mut connection = connected(&folder);
    let ticket = connection.send(Change::Remove { id: "issue_1".into() });
    let heard = heard(&mut connection, |heard| heard.len() == 2);
    let refused = heard.iter().find_map(|update| match update {
        Update::Refused { ticket: about, why } if *about == ticket => Some(why),
        _ => None,
    });
    assert!(matches!(refused, Some(Refusal::Failed(why)) if why.contains("isn't running")), "{heard:?}");
}

#[test]
fn a_change_whose_answer_got_lost_is_sent_again() {
    let folder = tempfile::Folder::new();
    let (other, asked) = answering(vec![String::new(), whole(200, &record("reaction_1", 7, "reaction"))]);
    std::fs::rename(other.access(), folder.access()).unwrap();
    let content = serde_json::from_value(json!({"kind": "reaction", "fields": record("", 0, "")["fields"]})).unwrap();
    let made = make(&folder.access(), Change::Save { id: "reaction_1".into(), content, revision: 0 });
    assert!(matches!(made, Ok(Until::Revision(7))));
    assert_eq!(asked.join().unwrap(), ["PUT /v1/records/reaction_1 HTTP/1.1"; 2]);
}

#[test]
fn a_change_is_done_when_the_window_has_seen_it() {
    let mut connection = Connection::new("nowhere".into());
    let (shared, _to_send) = connection.start.take().unwrap();
    let read = |id: &str, revision| Box::new(serde_json::from_value(record(id, revision, "reaction")).unwrap());
    shared.pass_on(4, Update::All(vec![*read("reaction_1", 4)]));
    shared.wait(Ticket(1), Until::Revision(6));
    shared.wait(Ticket(2), Until::Gone("reaction_1".into()));
    shared.wait(Ticket(3), Until::Revision(4));
    shared.pass_on(5, Update::Removed("reaction_1".into()));
    shared.pass_on(6, Update::Record(read("reaction_2", 6)));
    let done: Vec<usize> =
        connection.poll().iter().map(|u| if let Update::Done(t) = u { t.0 as usize } else { 0 }).collect();
    assert_eq!(done, [0, 3, 0, 2, 0, 1]);
}
