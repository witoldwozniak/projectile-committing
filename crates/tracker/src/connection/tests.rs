use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::time::Instant;

use serde_json::json;
use types::tracker::Tokens;

use super::*;

const PROOF: &str = "proof-0123456789abcdef";

fn tokens() -> Tokens {
    Tokens { window: "w".into(), agents: "a".into(), delivery: "d".into() }
}

/// How the fake tracker proves itself.
#[derive(Clone, Copy)]
enum Proves {
    /// As the format says, and speaks this version of it.
    Well(u32),
    /// As a program would that only knows the challenge.
    Badly,
    /// As the tracker at another port would, whose answer a program passes on.
    ForAnother,
}

/// A tracker that proves itself to each caller, gives it the next answer, and then stops. With `None` it expects no
/// second call. It tells the first line of each call, and that nobody showed a token before the proof.
fn proving(proves: Proves, answers: Vec<Option<String>>) -> (tempfile::Folder, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let folder = tempfile::Folder::new();
    let access = Access { url: format!("http://127.0.0.1:{port}"), tokens: tokens(), proof: PROOF.into() };
    std::fs::write(folder.access(), serde_json::to_string(&access).unwrap()).unwrap();
    let asked = thread::spawn(move || {
        let mut calls = Vec::new();
        for answer in answers {
            let (mut caller, _) = listener.accept().unwrap();
            let hear = |caller: &mut std::net::TcpStream| {
                let mut asked = [0; 4096];
                let read = caller.read(&mut asked).unwrap();
                String::from_utf8_lossy(&asked[..read]).into_owned()
            };
            let first = hear(&mut caller);
            assert!(!first.to_lowercase().contains("authorization"), "{first}");
            let challenge = first.split("challenge=").nth(1).unwrap().split(' ').next().unwrap();
            let (key, port, format) = match proves {
                Proves::Well(format) => (PROOF, port, format),
                Proves::Badly => ("another", port, FORMAT),
                Proves::ForAnother => (PROOF, port ^ 1, FORMAT),
            };
            let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes());
            let proof = ring::hmac::sign(&key, format!("{port}:{challenge}").as_bytes());
            let proof: String = proof.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
            let health = json!({"program": "projectile-committing-tracker", "format": format, "proof": proof});
            caller.write_all(whole(200, &health).as_bytes()).unwrap();
            let second = hear(&mut caller);
            let Some(answer) = answer else {
                assert_eq!(second, "", "nothing should have come");
                continue;
            };
            calls.push(second.lines().next().unwrap_or_default().to_owned());
            caller.write_all(answer.as_bytes()).unwrap();
        }
        calls
    });
    (folder, asked)
}

fn answering(answers: Vec<String>) -> (tempfile::Folder, thread::JoinHandle<Vec<String>>) {
    proving(Proves::Well(FORMAT), answers.into_iter().map(Some).collect())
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
    let list = json!({"history": "h", "revision": 2, "records": [record("lamp_1", 1, "lamp"), record("reaction_1", 2, "reaction")]});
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
    let (folder, asked) = answering(vec![whole(200, &list), changes]);
    let heard = heard(&mut connected(&folder), |heard| matches!(heard.last(), Some(Update::Offline(_))));
    let [Update::All(all), Update::Record(new), Update::Offline(_)] = &heard[..] else { panic!("{heard:?}") };
    assert_eq!((all.len(), &*all[0].id, &*new.id), (1, "reaction_1", "reaction_2"));
    assert_eq!(asked.join().unwrap()[1], "GET /v1/changes?after=2 HTTP/1.1");
}

/// What a connection hears that can't read its tracker, and makes sure that a change is refused and never sent.
fn refused_at_once(folder: &tempfile::Folder) -> Vec<Update> {
    let mut connection = connected(folder);
    let mut all = heard(&mut connection, |heard| !heard.is_empty());
    let (start, ticket) = (Instant::now(), connection.send(Change::Remove { id: "issue_1".into(), revision: 1 }));
    all.extend(heard(&mut connection, |heard| heard.iter().any(|update| matches!(update, Update::Refused { .. }))));
    assert!(start.elapsed() < PATIENCE, "nobody waits for what doesn't end by itself");
    assert!(
        all.iter().any(|u| matches!(u, Update::Refused { ticket: about, why: Refusal::Failed(_) } if *about == ticket))
    );
    all
}

#[test]
fn a_known_kind_that_cannot_be_read_is_said() {
    let list = json!({"history": "h", "revision": 1, "records": [record("issue_1", 1, "issue")]});
    let (folder, asked) = answering(vec![whole(200, &list)]);
    let heard = refused_at_once(&folder);
    assert_eq!(asked.join().unwrap().len(), 1, "and no change");
    assert!(matches!(&heard[0], Update::Offline(why) if why.contains("issue_1")), "{heard:?}");
}

#[test]
fn a_tracker_with_another_format_is_not_listened_to() {
    let (folder, _asked) = proving(Proves::Well(FORMAT + 1), vec![None]);
    let heard = refused_at_once(&folder);
    assert!(matches!(&heard[0], Update::Offline(why) if why.contains("Update the older one")), "{heard:?}");
}

#[test]
fn without_a_tracker_a_change_is_refused_at_once() {
    let folder = tempfile::Folder::new();
    let mut connection = connected(&folder);
    let ticket = connection.send(Change::Remove { id: "issue_1".into(), revision: 1 });
    let heard = heard(&mut connection, |heard| heard.len() == 2);
    let refused = heard.iter().find_map(|update| match update {
        Update::Refused { ticket: about, why } if *about == ticket => Some(why),
        _ => None,
    });
    assert!(matches!(refused, Some(Refusal::Failed(why)) if why.contains("isn't running")), "{heard:?}");
}

/// Makes a change at a tracker that the window can read, and gives the answers one after the other.
fn made(answers: Vec<String>) -> (Result<Until, Refusal>, Vec<String>) {
    let nobody = answers.is_empty();
    let (folder, asked) = answering(answers);
    while nobody && !asked.is_finished() {
        thread::yield_now();
    }
    let mut connection = Connection::new(folder.access());
    let (shared, _to_send) = connection.start.take().unwrap();
    shared.seen().reach = Reach::There(read(&folder.access()).unwrap());
    let content = serde_json::from_value(json!({"kind": "reaction", "fields": record("", 0, "")["fields"]})).unwrap();
    let made = make(&shared, Change::Save { id: "reaction_1".into(), content, revision: 0 });
    (made, asked.join().unwrap())
}

#[test]
fn a_program_that_took_the_port_gets_neither_a_token_nor_a_change() {
    for proves in [Proves::Badly, Proves::ForAnother] {
        // It would wait for a second call, and fail if one came.
        let (folder, asked) = proving(proves, vec![None]);
        let access = read(&folder.access()).unwrap();
        assert!(matches!(http::open(&access), Err(Broken::Stranger { older: false })));
        asked.join().unwrap();
    }
}

/// What comes of the proof when `answer` writes to whoever asks, and how long that takes.
fn asked_of(answer: impl FnOnce(&mut std::net::TcpStream) + Send + 'static) -> (Broken, Duration) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut caller, _) = listener.accept().unwrap();
        let mut asked = [0; 4096];
        assert!(caller.read(&mut asked).unwrap() > 0);
        answer(&mut caller);
    });
    let (start, access) = (Instant::now(), Access { url, tokens: tokens(), proof: PROOF.into() });
    (http::open(&access).err().expect("nobody proved anything"), start.elapsed())
}

#[test]
fn a_stranger_cannot_send_without_an_end() {
    // In the first line, in a header, in ever more headers and in the body.
    let body = "HTTP/1.1 200 OK\r\nContent-Length: 9000000000\r\n\r\n";
    for (begins, goes_on) in
        [("", "a"), ("HTTP/1.1 200 OK\r\nA: ", "a"), ("HTTP/1.1 200 OK\r\n", "A: a\r\n"), (body, "a")]
    {
        let (sent, count) = (Arc::new(Mutex::new(0)), 100_000 / goes_on.len());
        let counted = sent.clone();
        let (broken, took) = asked_of(move |caller| {
            caller.write_all(begins.as_bytes()).ok();
            // Until the window ends the connection.
            while caller.write_all(goes_on.repeat(count).as_bytes()).is_ok() {
                *counted.lock().unwrap() += 1;
            }
        });
        assert!(matches!(broken, Broken::Stranger { older: false }), "{begins:?}: {broken:?}");
        assert!(took < Duration::from_secs(2), "{begins:?}: {took:?}");
        // What the system holds for a connection is a few megabytes at most.
        assert!(*sent.lock().unwrap() < 200, "{begins:?}: it was read on");
    }
}

#[test]
fn a_stranger_cannot_take_for_ever() {
    // Each byte comes soon after the one before, so that no single read waits for long.
    let (broken, took) = asked_of(|caller| {
        while caller.write_all(b"a").is_ok() {
            thread::sleep(Duration::from_millis(200));
        }
    });
    assert!(matches!(broken, Broken::Nobody(_)), "{broken:?}");
    assert!(took > Duration::from_secs(4) && took < Duration::from_secs(7), "{took:?}");
}

#[test]
fn a_proof_that_anybody_could_work_out_is_not_asked_for() {
    for proof in ["", "0123456789abcdef01234"] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let refused = http::open(&Access { url, tokens: tokens(), proof: proof.into() }).err().unwrap();
        assert!(refused.to_string().contains("too short"), "{refused}");
        assert!(listener.accept().is_err(), "nobody called");
    }
}

#[test]
fn nothing_but_one_call_can_be_put_into_a_call() {
    let bad = ["", "a b", "a\r\nx-forged: 1", "a\n", "a\0", "a\u{7f}", "ä"];
    let calls =
        bad.iter().flat_map(|bad| [("w", "GET", *bad), ("w", *bad, "/v1/records"), (*bad, "GET", "/v1/records")]);
    for (token, method, path) in calls {
        // It would fail if a second call came.
        let (folder, asked) = proving(Proves::Well(FORMAT), vec![None]);
        let access = read(&folder.access()).unwrap();
        let (line, _) = http::open(&access).unwrap();
        let refused = line.call(token, method, path, "").err();
        assert!(matches!(refused, Some(Broken::Nobody(_))), "{token:?} {method:?} {path:?}");
        asked.join().unwrap();
    }
}

#[test]
fn a_tracker_from_before_the_proof_is_said_to_be_one() {
    let health = whole(200, &json!({"program": "projectile-committing-tracker", "format": 1}));
    let (broken, _) = asked_of(move |caller| caller.write_all(health.as_bytes()).unwrap());
    assert!(broken.to_string().contains("older version"), "{broken:?}");
    let other = whole(200, &json!({"program": "another"}));
    let (broken, _) = asked_of(move |caller| caller.write_all(other.as_bytes()).unwrap());
    assert!(!broken.to_string().contains("older version"), "{broken:?}");
}

#[test]
fn a_tracker_whose_health_fails_is_said_to_be_not_working_not_a_stranger() {
    // The tracker can't read its records (the disk is full), so health answers with its own server error.
    let why = "The records couldn't be read. The disk may be full or broken.";
    for status in [500, 503] {
        let health = whole(status, &json!({"error": "failed", "message": why}));
        let (broken, _) = asked_of(move |caller| caller.write_all(health.as_bytes()).unwrap());
        assert!(matches!(&broken, Broken::NotWorking(words) if words == why), "{status}: {broken:?}");
        let said = broken.to_string();
        assert!(said.contains("isn't working right now") && said.contains("disk may be full"), "{said}");
        assert!(!said.contains("Another program"), "{said}");
    }
    // A stranger that answers 500 in another shape is still a stranger.
    let stranger = whole(500, &json!({"oops": 1}));
    let (broken, _) = asked_of(move |caller| caller.write_all(stranger.as_bytes()).unwrap());
    assert!(matches!(broken, Broken::Stranger { .. }), "{broken:?}");
}

#[test]
fn a_change_whose_answer_got_lost_is_sent_again() {
    let unsure = whole(500, &json!({"error": "unsure", "message": "the disk"}));
    let (made, asked) = made(vec![String::new(), unsure, whole(200, &record("reaction_1", 7, "reaction"))]);
    assert!(matches!(made, Ok(Until::Revision(7))));
    assert_eq!(asked, ["PUT /v1/records/reaction_1 HTTP/1.1"; 3]);
}

#[test]
fn what_may_have_been_saved_is_never_said_to_have_failed() {
    // The first call arrived, and after that nobody is there any more.
    let (lost, _) = made(vec![String::new()]);
    assert!(matches!(&lost, Err(Refusal::Unsure(_))), "{:?}", lost.err());
    let (refused, _) = made(vec![whole(400, &json!({"error": "invalid", "message": "no"}))]);
    assert_eq!(refused.err(), Some(Refusal::Failed("no".into())));
    let (nobody, _) = made(Vec::new());
    assert!(matches!(&nobody, Err(Refusal::Failed(_))), "{:?}", nobody.err());
}

#[test]
fn what_was_confirmed_is_done_also_when_the_connection_breaks_before_the_window_hears_of_it() {
    let mut connection = Connection::new("nowhere".into());
    let (shared, _to_send) = connection.start.take().unwrap();
    shared.pass_on(1, Update::All(Vec::new()));
    shared.seen().reach = Reach::There(Access { url: String::new(), tokens: tokens(), proof: String::new() });
    shared.wait(Ticket(1), Until::Revision(2));
    assert_eq!(connection.poll().len(), 1);
    shared.lost(for_now("gone".into()), true);
    shared.wait(Ticket(2), Until::Revision(3));
    let done = [Update::Offline("gone".into()), Update::Done(Ticket(1)), Update::Done(Ticket(2))];
    assert_eq!(connection.poll(), done);
}

#[test]
fn a_change_is_done_when_the_window_has_seen_it() {
    let mut connection = Connection::new("nowhere".into());
    let (shared, _to_send) = connection.start.take().unwrap();
    let read = |id: &str, revision| Box::new(serde_json::from_value(record(id, revision, "reaction")).unwrap());
    shared.pass_on(4, Update::All(vec![*read("reaction_1", 4)]));
    shared.seen().reach = Reach::There(Access { url: String::new(), tokens: tokens(), proof: String::new() });
    shared.wait(Ticket(1), Until::Revision(6));
    shared.wait(Ticket(2), Until::Gone("reaction_1".into()));
    shared.wait(Ticket(3), Until::Revision(4));
    shared.pass_on(5, Update::Removed { id: "reaction_1".into(), revision: 5 });
    shared.pass_on(6, Update::Record(read("reaction_2", 6)));
    let done: Vec<usize> =
        connection.poll().iter().map(|u| if let Update::Done(t) = u { t.0 as usize } else { 0 }).collect();
    assert_eq!(done, [0, 3, 0, 2, 0, 1]);
}

#[test]
fn a_refusal_tells_first_that_the_record_is_gone() {
    let refused = |body: Value| {
        let (folder, asked) = answering(vec![whole(409, &body)]);
        let mut connection = Connection::new(folder.access());
        let (shared, _to_send) = connection.start.take().unwrap();
        shared.seen().reach = Reach::There(read(&folder.access()).unwrap());
        let made = make(&shared, Change::Remove { id: "issue_1".into(), revision: 1 });
        assert_eq!(made.err(), Some(Refusal::Changed("no".into())));
        asked.join().unwrap();
        connection.poll()
    };
    let gone = json!({"error": "conflict", "message": "no", "record": null, "removed": 7});
    assert_eq!(refused(gone), [Update::Removed { id: "issue_1".into(), revision: 7 }]);
    let older = json!({"error": "conflict", "message": "no", "record": null});
    assert_eq!(refused(older), [], "an older tracker doesn't say the number");
}

#[test]
fn a_removal_from_another_tracker_is_not_passed_on() {
    let mut connection = Connection::new("nowhere".into());
    let (shared, _to_send) = connection.start.take().unwrap();
    let access = |url: &str| Access { url: url.into(), tokens: tokens(), proof: String::new() };
    shared.gone(&access("before"), "issue_1".into(), 7);
    shared.seen().reach = Reach::There(access("now"));
    shared.gone(&access("before"), "issue_1".into(), 7);
    assert_eq!(connection.poll(), []);
    shared.gone(&access("now"), "issue_1".into(), 7);
    assert_eq!(connection.poll().len(), 1);
}
