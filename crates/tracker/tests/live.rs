//! The window's connection against the real tracker, which has to be built first (tracker/README.md). The backup needs the
//! command `sqlite3`, the original one.

use std::collections::BTreeSet;
use std::fs::Permissions;
use std::net::TcpListener;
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
    let access = Access { url: format!("http://127.0.0.1:{port}"), tokens };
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
        let ticket = window.connection.send(Change::Remove { id: record.id.clone() });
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
    let lost = Change::Save { id: "reaction_1".into(), content: issue("Lost"), revision: 0 };
    assert!(matches!(window.refused(lost), Refusal::Failed(why) if why.contains("issue_")));
    assert_eq!(window.records.get("issue_1").unwrap().content, issue("Second"));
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

/// Runs the original SQLite's own command.
fn sqlite(file: &Path, command: &str) -> String {
    let ran = Command::new("sqlite3").args(["-cmd", ".timeout 10000"]).arg(file).arg(command).output();
    let ran = ran.unwrap_or_else(|e| panic!("sqlite3: {e}"));
    assert!(ran.status.success(), "{command}: {}", String::from_utf8_lossy(&ran.stderr));
    String::from_utf8(ran.stdout).unwrap().trim().to_owned()
}
