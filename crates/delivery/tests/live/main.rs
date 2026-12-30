//! The whole program against a real OpenCode server with the stand-in model, and a stand-in for the tracker
//! (`tests/tracker.ts`), or the tracker that `PROJECTILE_COMMITTING_TRACKER` names. They need `bun` and `bun install` in `team/`:
//! `cargo test -p delivery --features live --test live`.

#[path = "../stand_in/desktop.rs"]
mod desktop;
mod http;
mod proxy;

use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Stdio};
use std::time::{Duration, Instant};

use delivery::letters;
use delivery::windows::{Connection, Said, Told};
use http::Call;
use opencode::testing::live::Live;
use proxy::Moment;
use serde_json::{Value, json};
use tracker::http as proven;
use types::agents::{Place, Start};
use types::tracker::{
    Access, Address, Content, Edit, Forward, MessageRef, Post, Reaction, Record, Reply, Save, new_id,
};
use types::{Agents as _, Command, Prompt};

const PATIENCE: Duration = Duration::from_secs(60);
/// `basic("test")` of the server's password.
const SIGN_IN: &str = "Basic b3BlbmNvZGU6dGVzdA==";

/// Each program that is started writes its name down when it got the server's password.
const LEAKS: &str = "[ -z \"$OPENCODE_SERVER_PASSWORD\" ] || echo \"$0\" >> \"$HOME/leaks\"";

/// The program that delivers, as a process of its own.
struct Delivery(Child);

impl Drop for Delivery {
    /// As a crash does it.
    fn drop(&mut self) {
        // It may have ended by itself.
        self.0.kill().ok();
        self.0.wait().expect("it is our own process");
    }
}

struct Team {
    live: Live,
    home: PathBuf,
    server: String,
    /// Where the program finds the server.
    address: String,
    /// The address of the desktop's bus, when the test has one.
    bus: String,
}

impl Drop for Team {
    /// A test that fails says how far everything was. The folder is gone afterward.
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let leaks = fs::read_to_string(self.home.join("leaks")).unwrap_or_default();
            assert_eq!(leaks, "", "these got the server's password");
            return;
        }
        for file in [self.home.join("delivery.log"), self.data().join("delivery.json"), self.data().join("tracker.log")]
        {
            eprintln!("--- {}\n{}", file.display(), fs::read_to_string(&file).unwrap_or_else(|e| e.to_string()));
        }
        let get = |path: &str| {
            let call =
                Call { method: "GET", base: &self.server, path, sign_in: SIGN_IN, body: None, silence: PATIENCE };
            http::send(&call).and_then(|answer| answer.text()).unwrap_or_else(|_| "no answer".into())
        };
        let sessions = get("/api/session");
        eprintln!("--- sessions\n{sessions}\n--- active\n{}", get("/api/session/active"));
        let sessions = serde_json::from_str::<Value>(&sessions).unwrap_or_default();
        for id in sessions["data"].as_array().into_iter().flatten().filter_map(|session| session["id"].as_str()) {
            for what in ["message?limit=200&order=asc", "inbox"] {
                eprintln!("--- {id} {what}\n{}", get(&format!("/api/session/{id}/{what}")));
            }
        }
        eprintln!("--- records\n{}", json!(self.records()));
    }
}

impl Team {
    fn start(rules: Value) -> Team {
        let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("plugin");
        let settings = json!({ "plugins": [{ "package": plugin }] }).to_string();
        let script = json!({ "title": "A chat", "rules": rules });
        let live = Live::start(&script, "project", &[("opencode.json", &settings)]);
        let home = live.project.parent().expect("it is in the home").to_owned();
        let log = fs::read_to_string(home.join("server.log")).expect("the server's log");
        let at = log.find("http://127.0.0.1:").expect("the server says where it listens");
        let server = log[at..].split(|c: char| c.is_whitespace() || c == '"').next().expect("an address").to_owned();
        let stand_in = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tracker.ts");
        let program = home.join("tracker");
        fs::write(&program, format!("#!/bin/sh\n{LEAKS}\nexec bun '{}' \"$1\"\n", stand_in.display())).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        // The programs of the system: what plays a sound, and what keeps the computer awake.
        for (name, does) in [
            ("pw-play", "echo \"$1\" >> \"$HOME/played\""),
            ("systemd-inhibit", "echo held >> \"$HOME/held\"; cat; echo let go >> \"$HOME/held\""),
        ] {
            let program = home.join("bin").join(name);
            fs::create_dir_all(home.join("bin")).unwrap();
            fs::write(&program, format!("#!/bin/sh\n{LEAKS}\n{does}\n")).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Team { live, home, address: server.clone(), server, bus: String::new() }
    }

    fn deliver(&self) -> Delivery {
        let log = fs::OpenOptions::new().create(true).append(true).open(self.home.join("delivery.log")).unwrap();
        let real = std::env::var_os("PROJECTILE_COMMITTING_TRACKER");
        let tracker = real.unwrap_or_else(|| self.home.join("tracker").into());
        let program = Program::new(env!("CARGO_BIN_EXE_projectile-committing-delivery"))
            .env_clear()
            .env("PATH", format!("{}:{}", self.home.join("bin").display(), std::env::var("PATH").unwrap()))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus)
            .env("HOME", &self.home)
            .env("OPENCODE_SERVER_URL", &self.address)
            .env("OPENCODE_SERVER_PASSWORD", "test")
            .env("PROJECTILE_COMMITTING_TRACKER", tracker)
            .stdin(Stdio::null())
            .stderr(log)
            .spawn();
        Delivery(program.expect("the program starts"))
    }

    fn data(&self) -> PathBuf {
        self.home.join(".local/share/projectile-committing")
    }

    fn access(&self) -> Option<Access> {
        delivery::tracker::access(&self.data()).unwrap()
    }

    /// Starts a conversation with a message of the given id.
    fn say(&mut self, message: &str, text: &str) -> String {
        self.say_in(self.live.folder(), message, text)
    }

    fn say_in(&mut self, directory: String, message: &str, text: &str) -> String {
        let session = self.live.opencode.session_id();
        self.live.send(Command::Open { session: session.clone(), directory: directory.clone() });
        let prompt = Prompt { id: message.into(), text: text.into(), ..Prompt::default() };
        let (place, parent, permissions) = (Place::Folder(directory), None, None);
        self.live.send(Command::Start(Box::new(Start {
            session: session.clone(),
            place,
            parent,
            title: None,
            permissions,
            prompt,
        })));
        self.live.until_quiet(&session);
        session
    }

    fn ask(&self, path: &str) -> Value {
        let silence = PATIENCE;
        let call = Call { method: "GET", base: &self.server, path, sign_in: SIGN_IN, body: None, silence };
        let answer = http::send(&call).unwrap();
        let (status, text) = (answer.status, answer.text().unwrap());
        assert_eq!(status, 200, "{path}: {text}");
        serde_json::from_str::<Value>(&text).unwrap()["data"].take()
    }

    /// The session's messages, the first one first, and those that wait for its next run.
    fn messages(&self, session: &str) -> Vec<Value> {
        let read = self.ask(&format!("/api/session/{session}/message?limit=200&order=asc"));
        let waiting = self.ask(&format!("/api/session/{session}/inbox"));
        [read, waiting].iter().flat_map(|list| list.as_array().unwrap().clone()).collect()
    }

    /// The ids of the letters that the session has.
    fn letters(&self, session: &str) -> Vec<String> {
        let letters = self.messages(session).into_iter().filter(|message| message["type"] == "synthetic");
        letters.map(|letter| letter["id"].as_str().unwrap().to_owned()).collect()
    }

    /// What the agent said last.
    fn last_answer(&self, session: &str) -> String {
        let messages = self.messages(session);
        let last = messages.iter().rfind(|message| message["type"] == "assistant").expect("an answer");
        let parts = last["content"].as_array().unwrap().iter().filter_map(|part| part["text"].as_str());
        parts.collect()
    }

    /// Calls the tracker as the window does. `None` while it isn't there.
    fn track(&self, method: &str, path: &str, body: Option<&str>) -> Option<Value> {
        let access = self.access()?;
        let (line, _) = proven::open(&access).ok()?;
        let answer = line.call(&access.tokens.window, method, path, body.unwrap_or("")).ok();
        let answer = answer.filter(|answer| answer.status == 200)?;
        serde_json::from_str(&answer.text().ok()?).ok()
    }

    /// The user does something. It is tried until the tracker has it.
    fn save(&self, content: Content) -> Record {
        let path = format!("/v1/records/{}", new_id(&content));
        let body = serde_json::to_string(&Save { revision: 0, content }).unwrap();
        let mut saved = None;
        until("the tracker", || {
            // One that was cut off may have been saved.
            saved = self
                .track("PUT", &path, Some(&body))
                .or_else(|| self.records().into_iter().find(|record| path.ends_with(record["id"].as_str().unwrap())));
            saved.is_some()
        });
        serde_json::from_value(saved.unwrap()).unwrap()
    }

    /// Makes a record or changes it, and returns its revision.
    fn put(&self, id: &str, revision: u64, kind: &str, fields: &Value) -> u64 {
        let body = json!({ "revision": revision, "kind": kind, "fields": fields }).to_string();
        let path = format!("/v1/records/{id}");
        let mut saved = None;
        until(&format!("the tracker to take {id}"), || {
            saved = self.track("PUT", &path, Some(&body));
            saved.is_some()
        });
        saved.unwrap()["revision"].as_u64().unwrap()
    }

    fn records(&self) -> Vec<Value> {
        let list = self.track("GET", "/v1/records", None);
        list.map(|mut list| serde_json::from_value(list["records"].take()).unwrap()).unwrap_or_default()
    }

    /// The id of the letter about it.
    fn id(&self, record: &Record) -> String {
        let mut history = None;
        until("the tracker's history", || {
            history = self.track("GET", "/v1/records", None).map(|list| list["history"].as_str().unwrap().to_owned());
            history.is_some()
        });
        letters::id(record, &history.unwrap())
    }

    fn quiet(&self, session: &str) -> bool {
        self.ask("/api/session/active").get(session).is_none()
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn on(session: &str, message: &str) -> MessageRef {
    MessageRef { session: session.into(), message: message.into() }
}

#[test]
fn each_thing_that_is_done_with_a_message_reaches_the_right_agent_once_without_a_window() {
    let answers = |said: &str, text: &str| json!({ "said": said, "turns": [{ "text": text }] });
    let mut team = Team::start(json!([
        answers("First words", "The lamp is lit."),
        answers("Other words", "The harbor is open."),
        answers("reacted with 👍 to the user's message msg_first, which says:\n> First words", "Thanks for the thumb."),
        answers("corrected the user's message msg_first", "Then both."),
        answers("passed on the message", "I look at the lamp."),
        answers("writes to you:\n> Hello there", "Hello."),
    ]));
    let (a, b) = (team.say("msg_first", "First words"), team.say("msg_other", "Other words"));
    let _delivery = team.deliver();
    let user = |content| team.id(&team.save(content));

    let reaction = user(Content::Reaction(Reaction { on: on(&a, "msg_first"), emoji: "👍".into() }));
    until("the answer to a reaction", || team.last_answer(&a) == "Thanks for the thumb.");
    let edit = user(Content::Edit(Edit { on: on(&a, "msg_first"), text: Some("Both words".into()) }));
    until("the answer to a correction", || team.last_answer(&a) == "Then both.");
    // One that works reads whatever comes, before it stops.
    until("the end of the run", || team.quiet(&a));
    let reply = user(Content::Reply(Reply { on: on(&a, "msg_first"), message: "msg_later".into() }));
    let deleted = user(Content::Edit(Edit { on: on(&a, "msg_first"), text: None }));
    until("what doesn't start the agent", || team.letters(&a).len() == 4);
    let forward = Forward { on: on(&a, "msg_first"), text: "The lamp".into(), to: b.clone(), note: "Look".into() };
    let forward = user(Content::Forward(forward));
    until("the answer to a forwarded message", || team.last_answer(&b) == "I look at the lamp.");
    let post = user(Content::Post(Post { to: Address::Session(b.clone()), text: "Hello there".into() }));
    until("the answer to a post", || team.last_answer(&b) == "Hello.");

    until("the end of all runs", || team.quiet(&a) && team.quiet(&b));
    assert_eq!(team.letters(&a), [reaction, edit, reply, deleted]);
    assert_eq!(team.letters(&b), [forward, post]);
    assert_eq!(team.last_answer(&a), "Then both.", "the last two didn't start it");
}

/// It isn't on OpenCode's list of conversations, so it is looked up.
#[test]
fn a_letter_to_an_archived_conversation_says_what_it_is_about() {
    let mut team = Team::start(json!([
        { "said": "First words", "turns": [{ "text": "Yes." }] },
        { "said": "reacted with 👍 to the user's message msg_first, which says:\n> First words", "turns": [{ "text": "Seen." }] },
    ]));
    let session = team.say("msg_first", "First words");
    team.live.send(Command::Archive { session: session.clone(), archived: true });
    let archived = |team: &Team| team.ask(&format!("/api/session/{session}"))["time"]["archived"].is_number();
    until("the archive", || archived(&team));
    let _delivery = team.deliver();
    let reaction = Content::Reaction(Reaction { on: on(&session, "msg_first"), emoji: "👍".into() });
    let letter = team.id(&team.save(reaction));
    until("the answer", || team.last_answer(&session) == "Seen.");
    assert_eq!(team.letters(&session), [letter]);
}

/// The program is killed again and again, at moments that nobody chose, while the user reacts. The tracker goes down with
/// it each time.
#[test]
fn killing_the_program_never_makes_anything_arrive_twice_or_not_at_all() {
    let mut team = Team::start(json!([
        { "said": "First words", "turns": [{ "text": "Yes." }] },
        { "said": "reacted with", "turns": [{ "text": "Seen." }], "again": true },
    ]));
    let session = team.say("msg_first", "First words");
    let mut wanted = Vec::new();
    // From a start that doesn't get anywhere to one that gets everything done.
    for (round, life) in [30, 900, 350, 1500, 600, 80, 1100, 450, 1300, 750].into_iter().enumerate() {
        let delivery = team.deliver();
        let end = Instant::now() + Duration::from_millis(life);
        if round % 2 == 1 {
            let emoji = ["👍", "👀", "🎉"][round % 3].into();
            wanted.push(team.id(&team.save(Content::Reaction(Reaction { on: on(&session, "msg_first"), emoji }))));
        }
        std::thread::sleep(end.saturating_duration_since(Instant::now()));
        drop(delivery);
    }
    let _delivery = team.deliver();
    until("every reaction", || team.letters(&session).len() >= wanted.len());
    until("nothing left to tell", || {
        let kept = fs::read_to_string(team.data().join("delivery.json")).unwrap();
        serde_json::from_str::<Value>(&kept).unwrap()["waiting"] == json!([])
    });
    until("the end of the run", || team.quiet(&session));
    assert_eq!(team.letters(&session), wanted);
}

/// The two moments at which it matters the most: a letter that was written down and didn't go, and one that arrived
/// without the program knowing it.
#[test]
fn a_kill_right_before_and_right_after_a_letter_arrives_changes_nothing() {
    let mut team = Team::start(json!([
        { "said": "First words", "turns": [{ "text": "Yes." }] },
        { "said": "reacted with", "turns": [{ "text": "Seen." }], "again": true },
    ]));
    let session = team.say("msg_first", "First words");
    let proxy = proxy::Proxy::start(&team.server);
    team.address.clone_from(&proxy.address);
    let mut wanted = Vec::new();
    for moment in [Moment::BeforeItArrives, Moment::BeforeTheAnswer] {
        let mut delivery = team.deliver();
        until("the tracker", || team.track("GET", "/v1/records", None).is_some());
        let pid = delivery.0.id();
        let kept = team.data().join("delivery.json");
        let reaction = Content::Reaction(Reaction { on: on(&session, "msg_first"), emoji: "👍".into() });
        proxy.kill_at(
            moment,
            Box::new(move || {
                // It is written down by then, as something that still has to arrive.
                until("the file", || fs::read_to_string(&kept).is_ok_and(|kept| kept.contains("👍")));
                assert!(Program::new("kill").args(["-9", &pid.to_string()]).status().unwrap().success());
            }),
        );
        wanted.push(team.id(&team.save(reaction)));
        until("the kill", || proxy.killed() && delivery.0.try_wait().unwrap().is_some());
        // Nobody is left to end it, and the next one would find its address taken.
        let address = team.access().expect("a crash leaves the file").url;
        until("the end of the tracker", || {
            std::net::TcpStream::connect(address.trim_start_matches("http://")).is_err()
        });
        let has = team.letters(&session);
        let arrived = if moment == Moment::BeforeItArrives { wanted.len() - 1 } else { wanted.len() };
        assert_eq!(has, wanted[..arrived], "{moment:?}: the kill came at another moment");
        assert!(fs::read_to_string(team.data().join("delivery.json")).unwrap().contains("👍"));

        let _delivery = team.deliver();
        until("nothing left to tell", || {
            !fs::read_to_string(team.data().join("delivery.json")).unwrap().contains("👍")
        });
        until("the end of the run", || team.quiet(&session));
        assert_eq!(team.letters(&session), wanted, "{moment:?}");
    }
}

#[test]
fn an_accepted_rule_is_told_to_the_agents_that_it_is_for_from_their_next_message_on() {
    let answers = |system: &str, text: &str| json!({ "system": system, "turns": [{ "text": text }], "again": true });
    let mut team = Team::start(json!([
        answers("Only elsewhere", "Another project's rule."),
        answers("Only an idea", "A suggestion."),
        answers("Keep to them:\n- Say it short\n- Light it first\n  and then look", "Both."),
        answers("", "None."),
    ]));
    let _delivery = team.deliver();
    let session = team.say("msg_1", "Which rules?");
    assert_eq!(team.last_answer(&session), "None.");
    let project = |directory: &str| json!({ "name": "A project", "directory": directory, "state": "active" });
    let (here, elsewhere) = ("project_00000000000000a1", "project_00000000000000a2");
    team.put(here, 0, "project", &project(&team.live.folder()));
    team.put(elsewhere, 0, "project", &project("/elsewhere"));
    let rule = |project: Option<&str>, text: &str, state: &str| json!({ "project": project, "text": text, "state": state, "from": on(&session, "msg_1") });
    let ids = ["rule_00000000000000b1", "rule_00000000000000b2", "rule_00000000000000b3", "rule_00000000000000b4"];
    let short = team.put(ids[0], 0, "rule", &rule(None, "Say it short", "on"));
    let light = team.put(ids[1], 0, "rule", &rule(Some(here), "Light it first\nand then look", "on"));
    team.put(ids[2], 0, "rule", &rule(Some(elsewhere), "Only elsewhere", "on"));
    team.put(ids[3], 0, "rule", &rule(None, "Only an idea", "suggested"));
    let kept = || fs::read_to_string(team.data().join("rules.json")).unwrap_or_default();
    until("the rules", || kept().contains("Light it first") && kept().contains("Only elsewhere"));
    let ask = |live: &mut Live, message: &str| {
        let prompt = Prompt { id: message.into(), text: "Which rules now?".into(), ..Prompt::default() };
        live.send(Command::Send { session: session.clone(), prompt, when: types::agents::When::Now });
    };
    ask(&mut team.live, "msg_2");
    until("an answer by the rules", || {
        team.live.listen();
        team.last_answer(&session) == "Both."
    });
    let kept = || fs::read_to_string(team.home.join(".local/share/projectile-committing/rules.json")).unwrap();
    team.put(ids[0], short, "rule", &rule(None, "Say it short", "off"));
    team.put(ids[1], light, "rule", &rule(Some(here), "Light it first", "off"));
    until("no rules", || !kept().contains("Say it short") && !kept().contains("Light it first"));
    ask(&mut team.live, "msg_3");
    until("an answer without them", || {
        team.live.listen();
        team.last_answer(&session) == "None."
    });
}

/// Letters by which agents start each other, against what the server really keeps of them and of the user's own messages.
#[test]
fn agents_that_only_start_each_other_are_held_until_the_user_writes_there() {
    let answer = |said: &str| json!({ "said": said, "turns": [{ "text": "Seen." }], "again": true });
    let mut team = Team::start(json!([answer("words"), answer("writes to you")]));
    let (a, b) = (team.say("msg_first", "First words"), team.say("msg_other", "Other words"));
    // What the user wrote before doesn't count for what comes.
    std::thread::sleep(Duration::from_millis(1100));
    let _delivery = team.deliver();
    until("the tracker", || team.track("GET", "/v1/records", None).is_some());
    let access = team.access().unwrap();
    let post = |from: &str, to: &str| {
        let fields = json!({ "to": { "session": to }, "text": "Hi" });
        let meta = json!({ "ai.opencode/sessionID": from });
        let params = json!({ "name": "save", "arguments": { "kind": "post", "fields": fields }, "_meta": meta });
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params }).to_string();
        let (line, _) = proven::open(&access).unwrap();
        let text = line.call(&access.tokens.agents, "POST", "/mcp", &body).unwrap().text().unwrap();
        assert!(!text.contains("isError\":true"), "{text}");
    };
    for _ in 0..11 {
        post(&a, &b);
        post(&b, &a);
    }
    let count = || team.letters(&a).len() + team.letters(&b).len();
    let kept = team.data().join("delivery.json");
    let asked = || fs::read_to_string(&kept).is_ok_and(|kept| kept.contains("without a word from you"));
    until("the question", asked);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(count(), 20);
    let prompt = Prompt { id: "msg_more".into(), text: "More words".into(), ..Prompt::default() };
    team.live.send(Command::Send { session: b.clone(), prompt, when: types::agents::When::Now });
    until("the rest", || {
        team.live.listen();
        team.letters(&a).len() + team.letters(&b).len() == 22
    });
}

/// The plugin tells OpenCode of the tracker, so an agent has the tracker's own tools.
#[test]
fn an_agent_saves_a_record_with_the_tools_of_the_tracker() {
    let fields = json!({ "on": { "session": "ses_other", "message": "msg_other" }, "emoji": "👀" });
    let save = json!({ "name": "tracker_save", "input": { "kind": "reaction", "fields": fields } });
    let mut team = Team::start(json!([
        { "said": "First words", "turns": [{ "tools": [save] }, { "text": "Saved." }] },
    ]));
    let _delivery = team.deliver();
    until("the tracker", || team.track("GET", "/v1/records", None).is_some());
    // OpenCode loads the plugins for each folder, so this one is told of a tracker that is there, as in `team/start.ts`.
    let folder = team.home.join("second");
    fs::create_dir(&folder).unwrap();
    fs::copy(team.live.project.join("opencode.json"), folder.join("opencode.json")).unwrap();
    let session = team.say_in(folder.to_str().unwrap().to_owned(), "msg_first", "First words");
    assert_eq!(team.last_answer(&session), "Saved.");
    let records = team.records();
    assert_eq!((records.len(), &records[0]["fields"]["emoji"]), (1, &json!("👀")), "{records:?}");
    assert_eq!(records[0]["made"]["by"], json!({ "agent": session }));
}

#[test]
fn an_agent_can_stay_quiet_react_and_name_the_message_it_means() {
    let react = json!({ "name": "message_react", "input": { "message": "msg_first", "emoji": "👀" } });
    let reply = json!({ "name": "message_reply", "input": { "message": "msg_first" } });
    let mut team = Team::start(json!([
        // Only with the plugin does the agent read the id of what the user typed.
        { "said": "First words\n\n<message-id>msg_first</message-id>", "turns": [{ "text": "Yes." }] },
        { "said": "reacted with 👍", "turns": [{ "text": "(quiet)" }] },
        { "said": "reacted with ❓", "turns": [{ "tools": [react] }, { "text": "(quiet)" }] },
        { "said": "reacted with 🎉", "turns": [{ "text": "This is about the first one.", "tools": [reply] }, { "text": "(quiet)" }] },
    ]));
    let _delivery = team.deliver();
    let session = team.say("msg_first", "First words");
    assert_eq!(team.last_answer(&session), "Yes.");
    let done = |emoji: &str| {
        let content = Content::Reaction(Reaction { on: on(&session, "msg_first"), emoji: emoji.into() });
        let id = team.id(&team.save(content));
        until("the end of the run", || {
            let messages = team.messages(&session);
            let at = messages.iter().position(|message| message["id"] == *id);
            at.is_some_and(|at| messages[at..].iter().any(|message| message["type"] == "assistant"))
                && team.quiet(&session)
        });
    };
    let by_agent = |kind: &str| -> Vec<Value> {
        let records = team.records().into_iter().filter(|record| record["made"]["by"] == json!({ "agent": session }));
        records.filter(|record| record["kind"] == kind).map(|mut record| record["fields"].take()).collect()
    };
    done("👍");
    assert_eq!(team.last_answer(&session), letters::QUIET);
    assert!(by_agent("reaction").is_empty());
    done("❓");
    assert_eq!(team.last_answer(&session), letters::QUIET);
    let target = json!({ "session": session, "message": "msg_first" });
    assert_eq!(by_agent("reaction"), [json!({ "on": target, "emoji": "👀" })]);
    done("🎉");
    let messages = team.messages(&session);
    let answer = messages.iter().find(|message| message["content"][0]["text"] == "This is about the first one.");
    let answer = answer.expect("the answer")["id"].clone();
    assert_eq!(by_agent("reply"), [json!({ "on": target, "message": answer })]);
    // What an agent does itself isn't told to it.
    assert_eq!(team.letters(&session).len(), 3);
}

/// An agent asks for an approval: with the window closed, in the background, in front, and with the thread on screen.
#[test]
fn the_user_is_told_once_by_the_desktop_or_the_window_and_it_is_taken_back() {
    let shell = json!([{ "tools": [{ "name": "shell", "input": { "command": "echo lit", "description": "Light" } }] }, { "text": "Lit." }]);
    let mut team = Team::start(
        json!([{ "said": "Light", "turns": [shell[0], shell[1], shell[0], shell[1], shell[0], shell[1], shell[0], shell[1]] }]),
    );
    let daemon = desktop::Daemon::start();
    team.bus.clone_from(&daemon.1);
    let (_server, shown) = desktop::serve_on(&daemon.1, false);
    let _delivery = team.deliver();
    until("the socket", || team.data().join("delivery.sock").exists());

    let mut window = None;
    for (at, place) in ["closed", "background", "front", "on screen"].into_iter().enumerate() {
        let session = team.live.opencode.session_id();
        let (tell, told) = std::sync::mpsc::channel();
        let mut opened = Connection::open(&team.data(), move |what| drop(tell.send(what))).unwrap();
        let shows = if place == "on screen" { vec![session.clone()] } else { vec!["ses_other".into()] };
        let focused = ["front", "on screen"].contains(&place);
        opened.say(&Said::Window { focused, shows }).unwrap();
        window = (place != "closed").then_some(opened);
        // Until the program has heard of it.
        std::thread::sleep(Duration::from_millis(200));

        let directory = team.live.folder();
        team.live.send(Command::Open { session: session.clone(), directory: directory.clone() });
        let prompt = Prompt { id: format!("msg_{at}"), text: "Light".into(), ..Prompt::default() };
        let (place_of_work, parent, permissions) = (Place::Folder(directory), None, None);
        let start = Start { session: session.clone(), place: place_of_work, parent, title: None, permissions, prompt };
        team.live.send(Command::Start(Box::new(start)));
        team.live.until("the approval", |live| !live.store.requests().is_empty());
        let request = team.live.store.requests()[0].id.clone();
        // Long enough for a second one to come.
        std::thread::sleep(Duration::from_secs(2));
        let by_desktop: Vec<_> = shown.try_iter().collect();
        let mut notes: Vec<_> = told.try_iter().flatten().filter(|what| matches!(what, Told::Note(_))).collect();
        match place {
            "closed" | "background" => {
                let [desktop::Got::Shown { title, text, .. }] = &by_desktop[..] else {
                    panic!("{place}: {by_desktop:?}")
                };
                assert_eq!(title, "Needs you in project");
                assert!(text.contains("Wants to run: echo lit"), "{text}");
                assert_eq!(notes, [], "{place}");
            }
            "front" => {
                assert_eq!(by_desktop, [], "{place}");
                let Some(Told::Note(note)) = notes.pop() else { panic!("no note") };
                assert_eq!((note.session, notes.len()), (Some(session.clone()), 0));
            }
            _ => assert_eq!((by_desktop.len(), notes.len()), (0, 0), "{place}"),
        }
        let answer = types::Answer::Once;
        team.live.send(Command::Answer { request, answer });
        team.live.until_quiet(&session);
        if ["closed", "background"].contains(&place) {
            assert!(matches!(shown.recv_timeout(PATIENCE), Ok(desktop::Got::Closed(_))), "{place}");
        }
    }
    drop(window);
    let played = fs::read_to_string(team.home.join("played")).unwrap();
    assert_eq!(played.lines().filter(|file| file.ends_with("question.wav")).count(), 3, "{played}");
    assert_eq!(played.lines().count(), 3, "{played}");
    assert!(fs::read_to_string(team.home.join("held")).unwrap().starts_with("held\n"));
}

/// It sits at another address and passes on all that it hears to the real tracker, whose answers are right.
#[test]
fn an_impostor_that_asks_the_real_tracker_gets_no_sign_in() {
    let team = Team::start(json!([]));
    let _delivery = team.deliver();
    until("the tracker", || team.track("GET", "/v1/records", None).is_some());
    let access = team.access().unwrap();
    let tracker = access.url.trim_start_matches("http://").to_owned();
    let impostor = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", impostor.local_addr().unwrap());
    let heard = std::thread::spawn(move || {
        let (mut ours, _) = impostor.accept().unwrap();
        let mut theirs = std::net::TcpStream::connect(tracker).unwrap();
        let (mut back, mut answers) = (ours.try_clone().unwrap(), theirs.try_clone().unwrap());
        std::thread::spawn(move || std::io::copy(&mut answers, &mut back));
        let mut heard = Vec::new();
        let mut some = [0; 4096];
        while let Ok(read @ 1..) = ours.read(&mut some) {
            heard.extend(&some[..read]);
            theirs.write_all(&some[..read]).unwrap();
        }
        String::from_utf8(heard).unwrap()
    });
    let stranger = Access { url: address, ..access.clone() };
    let open = proven::open(&stranger).map(|(_, health)| health);
    assert!(matches!(open, Err(proven::Broken::Stranger { older: false })), "{open:?}");
    let heard = heard.join().unwrap();
    assert!(heard.starts_with("GET /v1/health?challenge=") && !heard.contains(&access.tokens.window), "{heard}");
}

#[test]
fn it_ends_in_order_and_takes_the_tracker_along() {
    let team = Team::start(json!([]));
    let mut delivery = team.deliver();
    until("the tracker", || team.track("GET", "/v1/records", None).is_some());
    let mut second = team.deliver();
    until("the end of a second one", || second.0.try_wait().unwrap().is_some());
    assert!(!second.0.wait().unwrap().success(), "one is enough");
    let ended = Program::new("kill").arg(delivery.0.id().to_string()).status().unwrap();
    assert!(ended.success());
    until("the end", || delivery.0.try_wait().unwrap().is_some());
    assert!(delivery.0.wait().unwrap().success());
    assert_eq!(team.access(), None);
}
