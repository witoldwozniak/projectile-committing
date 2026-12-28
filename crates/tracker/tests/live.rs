//! The window's connection against the real tracker, which has to be built first (tracker/README.md). The backup needs the
//! command `sqlite3`, the original one.

use std::collections::BTreeSet;
use std::fs::Permissions;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use tracker::Connection;
use types::tracker::{
    Access, Author, Change, Content, Issue, List, Priority, Project, ProjectState, Records, Size, Status, Tokens,
    Tracker, Update, new_id,
};
use types::{Refusal, Ticket};

/// A tracker with a folder of its own, both gone at the end.
struct Running {
    program: Child,
    folder: PathBuf,
}

impl Running {
    fn start() -> Running {
        static FOLDERS: AtomicU32 = AtomicU32::new(0);
        let number = FOLDERS.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("tracker-{}-{number}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        write_access(&folder, free_port());
        Running { program: run(&folder), folder }
    }

    fn access(&self) -> PathBuf {
        self.folder.join("tracker.json")
    }

    fn records(&self) -> PathBuf {
        self.folder.join("tracker.sqlite")
    }

    /// Ends the program in the middle of whatever it does, as a crash would.
    fn kill(&mut self) {
        self.program.kill().unwrap();
        self.program.wait().unwrap();
    }

    fn start_again(&mut self) {
        self.program = run(&self.folder);
    }

    fn window(&self) -> Window {
        let mut connection = Connection::new(self.access());
        connection.connect(Arc::new(|| {}));
        Window { connection, records: Records::default(), heard: Vec::new() }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.program.kill().ok();
        self.program.wait().ok();
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// What starts the tracker writes down first how to reach it, for the user's eyes only.
fn write_access(folder: &Path, port: u16) {
    let token = |of: &str| format!("{of}-0123456789abcdef0123456789abcdef");
    let tokens = Tokens { window: token("window"), agents: token("agents"), delivery: token("delivery") };
    let access = Access { url: format!("http://127.0.0.1:{port}"), tokens, proof: token("proof") };
    let file = folder.join("tracker.json");
    std::fs::write(&file, serde_json::to_string(&access).unwrap()).unwrap();
    std::fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
}

/// After a crash the tracker is started again with the same file, so at the same port with the same tokens.
fn run(folder: &Path) -> Child {
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tracker/build/projectile-committing-tracker");
    Command::new(&built)
        .arg(folder)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{}: {e}. Build it first, as tracker/README.md says.", built.display()))
}

/// How a program that ends by itself ended: whether well, and what it said.
fn ended(mut program: Child) -> (bool, String) {
    let start = Instant::now();
    while program.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            program.kill().unwrap();
            panic!("it didn't end");
        }
        sleep(Duration::from_millis(10));
    }
    let out = program.wait_with_output().unwrap();
    (out.status.success(), String::from_utf8(out.stderr).unwrap())
}

/// The window's end of it.
struct Window {
    connection: Connection,
    records: Records,
    heard: Vec<Update>,
}

impl Window {
    fn listen(&mut self) {
        for update in self.connection.poll() {
            self.records.apply(update.clone());
            self.heard.push(update);
        }
    }

    fn until(&mut self, what: &str, mut there: impl FnMut(&Window) -> bool) {
        let start = Instant::now();
        while !there(self) {
            assert!(start.elapsed() < Duration::from_secs(20), "{what} didn't come: {:?}", self.heard.last());
            sleep(Duration::from_millis(2));
            self.listen();
        }
    }

    fn done(&self, ticket: Ticket) -> bool {
        self.heard.contains(&Update::Done(ticket))
    }

    fn save(&mut self, id: &str, content: Content, revision: u64) {
        let ticket = self.connection.send(Change::Save { id: id.into(), content, revision });
        self.until(id, |window| window.done(ticket));
    }

    fn refused(&mut self, change: Change) -> Refusal {
        let ticket = self.connection.send(change);
        let mut why = None;
        self.until("the refusal", |window| {
            why = window.heard.iter().find_map(|update| match update {
                Update::Refused { ticket: about, why } if *about == ticket => Some(why.clone()),
                _ => None,
            });
            why.is_some()
        });
        why.unwrap()
    }
}

fn project() -> Content {
    Content::Project(Project { name: "Lighthouse".into(), directory: "/work".into(), state: ProjectState::Active })
}

fn issue(title: &str) -> Content {
    Content::Issue(Issue {
        project: "project_1".into(),
        title: title.into(),
        // Long enough that a write takes several pages of the file.
        description: "It has no lamp yet. ".repeat(500),
        size: Size::Small,
        priority: Priority::High,
        status: Status::Open,
        position: 1.5,
    })
}

#[test]
fn every_kind_of_record_goes_there_and_back() {
    let example = include_str!("../../../format/tracker/list.json");
    let example: serde_json::Value = serde_json::from_str(example).unwrap();
    let list: List = serde_json::from_value(example["response"]["body"].clone()).unwrap();
    let tracker = Running::start();
    let (mut window, mut other) = (tracker.window(), tracker.window());
    for record in &list.records {
        window.save(&record.id, record.content.clone(), 0);
        let kept = window.records.get(&record.id).expect("it is there when it is said to be done");
        assert_eq!((&kept.content, &kept.made.by), (&record.content, &Author::User));
        // Another window hears of it by itself.
        other.until(&record.id, |other| other.records.get(&record.id).is_some_and(|there| there == kept));
    }
    // One that comes later gets all at once.
    let mut late = tracker.window();
    late.until("the list", |late| late.records.iter().count() == list.records.len());

    for record in list.records.iter().rev() {
        let revision = window.records.get(&record.id).unwrap().revision;
        let ticket = window.connection.send(Change::Remove { id: record.id.clone(), revision });
        window.until("the removal", |window| window.done(ticket));
        assert!(window.records.get(&record.id).is_none());
        other.until("the removal", |other| other.records.get(&record.id).is_none());
    }
}

#[test]
fn a_change_from_an_old_revision_is_refused() {
    let tracker = Running::start();
    let mut window = tracker.window();
    window.save("project_1", project(), 0);
    window.save("issue_1", issue("First"), 0);
    window.save("issue_1", issue("Second"), 2);
    let late = Change::Save { id: "issue_1".into(), content: issue("Late"), revision: 2 };
    assert!(matches!(window.refused(late), Refusal::Changed(_)));
    let late = Change::Remove { id: "issue_1".into(), revision: 2 };
    assert!(matches!(window.refused(late), Refusal::Changed(_)));
    let lost = Change::Save { id: "reaction_1".into(), content: issue("Lost"), revision: 0 };
    assert!(matches!(window.refused(lost), Refusal::Failed(why) if why.contains("issue_")));
    assert_eq!(window.records.get("issue_1").unwrap().content, issue("Second"));
}

#[test]
fn a_record_that_somebody_removed_can_be_made_again() {
    let tracker = Running::start();
    let (mut window, mut other) = (tracker.window(), tracker.window());
    window.save("project_1", project(), 0);
    other.until("the project", |other| other.records.get("project_1").is_some());
    let ticket = window.connection.send(Change::Remove { id: "project_1".into(), revision: 1 });
    window.until("the removal", |window| window.done(ticket));
    // One that was there hears the number with the removal.
    other.until("the removal", |other| other.records.removed("project_1") == Some(2));
    // One that comes later hears it when its change is refused.
    let mut late = tracker.window();
    late.until("the list", |late| !late.heard.is_empty());
    assert_eq!(late.records.removed("project_1"), None);
    let save = Change::Save { id: "project_1".into(), content: project(), revision: 1 };
    assert!(matches!(late.refused(save), Refusal::Changed(_)));
    let removal = late.records.removed("project_1").expect("it comes before the refusal");
    late.save("project_1", project(), removal);
    let made = late.records.get("project_1").unwrap();
    assert_eq!((made.revision, made.changed_from), (3, Some(2)));
    other.until("the new one", |other| other.records.get("project_1").is_some());
    assert_eq!(other.records.removed("project_1"), None);
}

#[test]
fn nothing_that_was_confirmed_is_missing_after_the_program_was_killed_during_a_write() {
    let mut tracker = Running::start();
    let mut confirmed = BTreeSet::new();
    let mut first = tracker.window();
    first.save("project_1", project(), 0);
    for round in 0..8 {
        let mut window = tracker.window();
        let sent: Vec<(String, Ticket)> = (0..500)
            .map(|_| {
                let (content, id) = (issue("Light a room"), new_id(&issue("")));
                (id.clone(), window.connection.send(Change::Save { id, content, revision: 0 }))
            })
            .collect();
        window.until("the first writes", |window| window.done(sent[10 + round * 7].1));
        tracker.kill();
        window.listen();
        let done = sent.iter().filter(|(_, ticket)| window.done(*ticket));
        let before = confirmed.len();
        confirmed.extend(done.map(|(id, _)| id.clone()));
        assert!(confirmed.len() - before < sent.len(), "it was killed too late to be in the middle");
        // Gone before the tracker is back, so that what was not confirmed is not sent again.
        let found = sqlite(&tracker.records(), "PRAGMA integrity_check");
        assert_eq!(found, "ok");
        tracker.start_again();
        let mut after = tracker.window();
        after.until("the list", |after| after.records.get("project_1").is_some());
        let missing: Vec<_> = confirmed.iter().filter(|id| after.records.get(id).is_none()).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
    // The window that was open all the time found the tracker again.
    first.until("the reconnection", |first| confirmed.iter().all(|id| first.records.get(id).is_some()));
}

#[test]
fn a_backup_during_a_write_is_whole() {
    let tracker = Running::start();
    let mut window = tracker.window();
    window.save("project_1", project(), 0);
    let tickets: Vec<Ticket> = (0..1500)
        .map(|_| {
            window.connection.send(Change::Save { id: new_id(&issue("")), content: issue("Light a room"), revision: 0 })
        })
        .collect();
    for round in 0..5 {
        window.until("some writes", |window| window.done(tickets[20 + round * 40]));
        let before = window.records.iter().count();
        let copy = tracker.folder.join(format!("copy-{round}.sqlite"));
        sqlite(&tracker.records(), &format!(".backup '{}'", copy.display()));
        window.listen();
        assert!(!window.done(tickets[1499]), "the writes were over too early");
        assert_eq!(sqlite(&copy, "PRAGMA integrity_check"), "ok");
        let kept: usize = sqlite(&copy, "SELECT count(*) FROM records").parse().unwrap();
        assert!(kept >= before, "{kept} of {before}");
    }
}

#[test]
fn it_stops_cleanly_when_asked_to() {
    let mut tracker = Running::start();
    let mut window = tracker.window();
    window.save("project_1", project(), 0);
    // Asked in the middle of writes, and with a window that listens.
    let tickets: Vec<Ticket> = (0..200)
        .map(|_| {
            window.connection.send(Change::Save { id: new_id(&issue("")), content: issue("Light a room"), revision: 0 })
        })
        .collect();
    window.until("the first writes", |window| window.done(tickets[3]));
    let id = tracker.program.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &id]).status().unwrap().success());
    let stopped = ended(std::mem::replace(&mut tracker.program, Command::new("true").spawn().unwrap()));
    assert_eq!(stopped, (true, String::new()));
    assert!(!tracker.folder.join("tracker.sqlite-wal").exists(), "all is in the one file");
    tracker.start_again();
    window.until("the rest", |window| tickets.iter().all(|ticket| window.done(*ticket)));
    assert_eq!(window.records.iter().count(), 201);
}

#[test]
fn it_says_why_it_cannot_start() {
    let tracker = Running::start();
    tracker.window().save("project_1", project(), 0);
    let refused = |folder: &Path, why: &str| {
        let (well, said) = ended(run(folder));
        assert!(!well && said.contains(why), "{said}");
        assert!(!said.contains("0123456789abcdef"), "a token was written down: {said}");
    };
    // Another one with the same records, even at another port.
    let port = std::fs::read_to_string(tracker.access()).unwrap();
    write_access(&tracker.folder, free_port());
    refused(&tracker.folder, "Another tracker already uses");
    std::fs::write(tracker.access(), port).unwrap();

    let other = tracker.folder.join("other");
    std::fs::create_dir(&other).unwrap();
    refused(&other, "tracker.json");
    std::fs::copy(tracker.access(), other.join("tracker.json")).unwrap();
    refused(&other, "can't listen at port");
    std::fs::set_permissions(other.join("tracker.json"), Permissions::from_mode(0o640)).unwrap();
    refused(&other, "rights have to be 0600");
    write_access(&other, free_port());
    let whole = std::fs::read_to_string(other.join("tracker.json")).unwrap();
    std::fs::write(other.join("tracker.json"), &whole[..whole.len() - 2]).unwrap();
    refused(&other, "isn't in the format");
}

/// Sends bytes to the tracker, and gives back what it answers until it ends the connection.
fn raw(tracker: &Running, bytes: &str) -> String {
    let access: Access = serde_json::from_str(&std::fs::read_to_string(tracker.access()).unwrap()).unwrap();
    let start = Instant::now();
    // It may just be starting.
    let mut stream = loop {
        match TcpStream::connect(access.url.strip_prefix("http://").unwrap()) {
            Ok(stream) => break stream,
            Err(e) => assert!(start.elapsed() < Duration::from_secs(10), "{e}"),
        }
        sleep(Duration::from_millis(20));
    };
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let bytes = bytes.replace("TOKEN", &access.tokens.window).replace("AGENTS", &access.tokens.agents);
    stream.write_all(bytes.as_bytes()).unwrap();
    let mut answer = Vec::new();
    // It may close while bytes are still under way, which ends in an error after the answer.
    stream.read_to_end(&mut answer).ok();
    String::from_utf8(answer).unwrap()
}

/// Its status, and the name of the problem.
fn refusal(answer: &str) -> (u16, String) {
    let status = answer.split(' ').nth(1).unwrap_or_else(|| panic!("{answer:?}")).parse().unwrap();
    let body = answer.split_once("\r\n\r\n").unwrap().1;
    let body: serde_json::Value = serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {answer}"));
    (status, body["error"].as_str().unwrap().to_owned())
}

#[test]
fn nobody_without_a_token_gets_it_to_wait_for_a_body() {
    let tracker = Running::start();
    let host = "Host: 127.0.0.1\r\n";
    let long = "Content-Length: 4000000\r\n\r\n{";
    // Each of them promises a body that never comes, and gets its answer all the same.
    let start = Instant::now();
    for (head, wanted) in [
        ("PUT /v1/records/issue_1", (401, "signed_out")),
        ("PUT /v1/nothing", (401, "signed_out")),
        ("POST /v1/records", (401, "signed_out")),
        ("POST /mcp", (401, "signed_out")),
    ] {
        let (status, error) = refusal(&raw(&tracker, &format!("{head} HTTP/1.1\r\n{host}{long}")));
        assert_eq!((status, &*error), wanted, "{head}");
    }
    let signed_in = format!("PUT /v1/records/issue_1 HTTP/1.1\r\n{host}Authorization: Bearer TOKEN\r\n");
    let too_long = raw(&tracker, &format!("{signed_in}Content-Length: 5000000\r\n\r\n"));
    assert_eq!(refusal(&too_long), (413, "invalid".into()));
    let no_length = raw(&tracker, &format!("{signed_in}Transfer-Encoding: chunked\r\n\r\n"));
    assert_eq!(refusal(&no_length), (411, "invalid".into()));
    let elsewhere = raw(
        &tracker,
        "GET /v1/records HTTP/1.1\r\nHost: tracker.example\r\nAuthorization: Bearer TOKEN\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(refusal(&elsewhere), (403, "not_allowed".into()));
    assert!(start.elapsed() < Duration::from_secs(9), "it waited for a body");
}

#[test]
fn a_program_that_asks_the_real_tracker_for_the_proof_gets_no_token() {
    let tracker = Running::start();
    history(&tracker);
    let mut access: Access = serde_json::from_str(&std::fs::read_to_string(tracker.access()).unwrap()).unwrap();
    let real = access.url.strip_prefix("http://").unwrap().to_owned();
    // The one in between passes on everything, both ways, and writes down what it hears.
    let between = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = between.local_addr().unwrap().port();
    let passes_on = std::thread::spawn(move || {
        let (mut ours, _) = between.accept().unwrap();
        let mut theirs = TcpStream::connect(real).unwrap();
        let (mut back, mut to_ours) = (theirs.try_clone().unwrap(), ours.try_clone().unwrap());
        std::thread::spawn(move || std::io::copy(&mut back, &mut to_ours));
        let mut heard = Vec::new();
        let mut some = [0; 4096];
        while let Ok(read @ 1..) = ours.read(&mut some) {
            heard.extend(&some[..read]);
            theirs.write_all(&some[..read]).unwrap();
        }
        String::from_utf8(heard).unwrap()
    });
    // The user's file still names the port that the tracker had before it crashed.
    access.url = format!("http://127.0.0.1:{port}");
    assert!(matches!(tracker::http::open(&access), Err(tracker::http::Broken::Stranger { older: false })));
    let heard = passes_on.join().unwrap();
    assert!(heard.starts_with("GET /v1/health?challenge=") && !heard.contains("authorization"), "{heard}");
}

/// The other programs use the same code with their own token.
#[test]
fn whoever_calls_chooses_the_token() {
    let tracker = Running::start();
    history(&tracker);
    let access: Access = serde_json::from_str(&std::fs::read_to_string(tracker.access()).unwrap()).unwrap();
    let project = serde_json::to_string(&types::tracker::Save { revision: 0, content: project() }).unwrap();
    for (token, status) in [(&access.tokens.agents, 403), (&access.tokens.delivery, 200)] {
        let (line, _) = tracker::http::open(&access).unwrap();
        let answer = line.call(token, "PUT", "/v1/records/project_1", &project).unwrap();
        assert_eq!(answer.status, status);
        assert_eq!(answer.text().unwrap().contains(r#"{"program":"delivery"}"#), status == 200);
    }
}

#[test]
fn idle_connections_do_not_keep_others_out_for_long() {
    let tracker = Running::start();
    let access: Access = serde_json::from_str(&std::fs::read_to_string(tracker.access()).unwrap()).unwrap();
    let mut window = tracker.window();
    window.save("project_1", project(), 0);
    // It may have looked for the tracker before that one listened.
    window.heard.clear();
    let address = access.url.strip_prefix("http://").unwrap();
    let idle: Vec<_> = (0..600).filter_map(|_| TcpStream::connect(address).ok()).collect();
    assert!(idle.len() > 256);
    // A window that hears nothing new for longer than a connection may be idle keeps its stream of changes.
    sleep(Duration::from_secs(17));
    window.listen();
    window.save("issue_1", issue("Light a room"), 0);
    assert!(!window.heard.iter().any(|update| matches!(update, Update::Offline(_))), "{:?}", window.heard);
    drop(idle);
}

#[test]
fn it_starts_again_at_once_at_the_same_port_after_a_crash() {
    let mut tracker = Running::start();
    let mut window = tracker.window();
    window.save("project_1", project(), 0);
    for round in 0..15 {
        tracker.kill();
        tracker.start_again();
        window.save(&format!("issue_{round}"), issue("Light a room"), 0);
        assert!(tracker.program.try_wait().unwrap().is_none(), "it gave up");
    }
}

/// What `GET /v1/health` says about the history of the records.
fn history(tracker: &Running) -> String {
    let start = Instant::now();
    let mut answer = String::new();
    // For a moment after a crash, the system still takes calls for the program that is gone.
    while answer.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(10), "no answer");
        answer = raw(tracker, "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    }
    let body = answer.split_once("\r\n\r\n").unwrap().1;
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    body["history"].as_str().unwrap().to_owned()
}

#[test]
fn readers_can_tell_that_an_older_file_took_the_place_of_the_records() {
    let mut tracker = Running::start();
    let mut window = tracker.window();
    window.save("project_1", project(), 0);
    let backup = tracker.folder.join("backup.sqlite");
    sqlite(&tracker.records(), &format!(".backup '{}'", backup.display()));
    window.save("issue_1", issue("Later"), 0);
    let first = history(&tracker);
    tracker.kill();
    tracker.start_again();
    assert_eq!(history(&tracker), first, "a crash changes nothing");

    tracker.kill();
    for end in ["-wal", "-shm"] {
        std::fs::remove_file(tracker.folder.join(format!("tracker.sqlite{end}"))).ok();
    }
    std::fs::copy(&backup, tracker.records()).unwrap();
    tracker.start_again();
    assert_ne!(history(&tracker), first);
}

#[test]
fn records_that_cannot_be_its_own_are_left_alone_and_said() {
    let mut tracker = Running::start();
    tracker.window().save("project_1", project(), 0);
    // Rights that somebody widened are narrowed again.
    let rights = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(rights(&tracker.records()), 0o600);
    tracker.kill();
    std::fs::set_permissions(tracker.records(), Permissions::from_mode(0o644)).unwrap();
    tracker.start_again();
    history(&tracker);
    assert_eq!(rights(&tracker.records()), 0o600);
    tracker.kill();

    let refused = |what: &str, why: &str| {
        let (well, said) = ended(run(&tracker.folder));
        assert!(!well && said.contains(why) && said.contains("backup"), "{what}: {said}");
    };
    let whole = std::fs::read(tracker.records()).unwrap();
    std::fs::remove_file(tracker.records()).unwrap();
    refused("gone, but not its last changes", "is gone");
    for end in ["-wal", "-shm"] {
        std::fs::remove_file(tracker.folder.join(format!("tracker.sqlite{end}"))).ok();
    }
    for (what, bytes, why) in [
        ("empty", Vec::new(), "is empty"),
        ("another file", b"Not a database. ".repeat(500), "damaged"),
        ("cut off", whole[..whole.len().min(3000)].to_vec(), "damaged"),
    ] {
        std::fs::write(tracker.records(), &bytes).unwrap();
        refused(what, why);
        assert_eq!(std::fs::read(tracker.records()).unwrap(), bytes, "{what}: it was left alone");
    }
}

/// Runs the original SQLite's own command.
fn sqlite(file: &Path, command: &str) -> String {
    let ran = Command::new("sqlite3").args(["-cmd", ".timeout 10000"]).arg(file).arg(command).output();
    let ran = ran.unwrap_or_else(|e| panic!("sqlite3: {e}"));
    assert!(ran.status.success(), "{command}: {}", String::from_utf8_lossy(&ran.stderr));
    String::from_utf8(ran.stdout).unwrap().trim().to_owned()
}
