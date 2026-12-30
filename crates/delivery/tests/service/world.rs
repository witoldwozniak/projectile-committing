//! Everything around the service, played by the test, and its clock.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use delivery::awake::Awake;
use delivery::desktop::{self, Desktop};
use delivery::notices::Choice;
use delivery::phones::{Asked, Phones};
use delivery::service::{Heard, Now, Outside, Service};
use delivery::sounds::Speaker;
use delivery::tracker::{self, Tracker};
use delivery::windows::{self, Said, Told, Who, Windows};
use types::tracker::{Author, Content, MessageRef, Record, sample};
use types::{
    Agents, Command, Message, Outcome, Part, Project, Refusal, Reply, Request, Session, Settings, Sound, Ticket, Time,
    Update, UserMessage, Waker,
};

/// A Monday in the year that the examples are from.
pub const START: Time = 1_798_468_545_000;
pub const HISTORY: &str = "history_1";
pub const HOME: &str = "/work/lighthouse";

/// What the service did.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    Sent(Ticket, Command),
    Shown {
        key: String,
        title: String,
        text: String,
        choices: Vec<String>,
    },
    Closed(String),
    Played(Sound),
    Awake(bool),
    Saved(String, Content),
    Told(Who, Told),
    Started,
    /// The team was asked to start the server again, or to show `why` it doesn't.
    Server {
        why: bool,
    },
    Phones(Asked),
}

#[derive(Default)]
struct Shared {
    did: Vec<Did>,
    updates: VecDeque<Update>,
    tickets: u64,
    /// How many signs of life the windows got.
    signs: usize,
    /// Whether the test answers itself when the service looks a conversation up. Otherwise the harness has none.
    looks_up: bool,
    answered: bool,
    /// Where the service keeps what it knows, and what was in it when the program for phones was asked the last time.
    file: PathBuf,
    written: String,
}

#[derive(Clone, Default)]
struct Outer(Rc<RefCell<Shared>>);

impl Outer {
    fn did(&self, what: Did) {
        self.0.borrow_mut().did.push(what);
    }
}

impl Agents for Outer {
    fn connect(&mut self, _: Waker) {}

    fn send(&mut self, command: Command) -> Ticket {
        let mut shared = self.0.borrow_mut();
        shared.tickets += 1;
        let ticket = Ticket(shared.tickets);
        match command {
            Command::LookUp { session } if !shared.looks_up => {
                shared.updates.push_back(Update::Gone(session));
                shared.answered = true;
            }
            command => shared.did.push(Did::Sent(ticket, command)),
        }
        ticket
    }

    fn poll(&mut self) -> Vec<Update> {
        self.0.borrow_mut().updates.drain(..).collect()
    }

    fn session_id(&self) -> String {
        unreachable!("the service starts no session")
    }

    fn message_id(&self) -> String {
        unreachable!("the service writes no message")
    }
}

impl Tracker for Outer {
    fn save(&mut self, id: &str, _: u64, content: Content) {
        self.did(Did::Saved(id.into(), content));
    }
}

impl Desktop for Outer {
    fn show(&mut self, key: &str, title: &str, text: &str, choices: &[Choice]) {
        let choices = choices.iter().map(|choice| choice.id.clone()).collect();
        self.did(Did::Shown { key: key.into(), title: title.into(), text: text.into(), choices });
    }

    fn close(&mut self, key: &str) {
        self.did(Did::Closed(key.into()));
    }
}

impl Windows for Outer {
    fn tell(&mut self, who: Who, what: &Told) {
        self.did(Did::Told(who, what.clone()));
    }

    /// Not among what it did, because it does it all the time.
    fn alive(&mut self) {
        self.0.borrow_mut().signs += 1;
    }

    fn start(&mut self, _: Option<&str>) -> Result<(), String> {
        self.did(Did::Started);
        Ok(())
    }

    fn server(&mut self, why: bool) -> Result<(), String> {
        self.did(Did::Server { why });
        Ok(())
    }
}

impl Phones for Outer {
    fn ask(&mut self, what: Asked) {
        let written = std::fs::read_to_string(&self.0.borrow().file).unwrap_or_default();
        self.0.borrow_mut().written = written;
        self.did(Did::Phones(what));
    }
}

impl Speaker for Outer {
    fn play(&mut self, sound: Sound) {
        self.did(Did::Played(sound));
    }
}

impl Awake for Outer {
    fn stay(&mut self, awake: bool) {
        self.did(Did::Awake(awake));
    }
}

pub struct World {
    outer: Outer,
    pub service: Service,
    pub now: Time,
    /// How much the time of day is wrong.
    pub off: Time,
    pub folder: PathBuf,
    settings: Settings,
}

impl World {
    /// Nobody was heard of yet.
    pub fn silent(settings: Settings) -> World {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("delivery-service-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(&folder).unwrap();
        let outer = Outer::default();
        let service = start(&outer, folder.join("delivery.json"), &settings, clocks(START, 0));
        World { outer, service, now: START, off: 0, folder, settings }
    }

    /// The harness and an empty tracker are there, and the conversation `ses_a` of the project in [`HOME`].
    pub fn new(settings: Settings) -> World {
        let mut world = World::silent(settings);
        world.arrive(vec![session("ses_a")]);
        world.tracker(tracker::News::All { history: HISTORY.into(), revision: 0, records: Vec::new() });
        world.done();
        world
    }

    /// The harness connects and tells of these sessions.
    pub fn arrive(&mut self, sessions: Vec<Session>) {
        let project =
            Project { id: "p".into(), name: "lighthouse".into(), directory: HOME.into(), ..Project::default() };
        let mut updates = vec![Update::Connected, Update::Projects(vec![project])];
        updates.extend(sessions.into_iter().map(|session| Update::Session(Box::new(session))));
        updates.push(Update::AllSessions);
        self.agents(updates);
    }

    /// Kills the program and starts it again. Nothing is known then but its file.
    pub fn kill(&mut self) {
        self.outer.0.borrow_mut().updates.clear();
        self.service = start(&self.outer, self.folder.join("delivery.json"), &self.settings, self.clocks());
    }

    fn clocks(&self) -> Now {
        clocks(self.now, self.off)
    }

    pub fn hear(&mut self, heard: Heard) {
        self.service.hear(heard, self.clocks());
        self.hear_answers();
    }

    /// What was in the file of the service when the program for phones was asked the last time.
    pub fn written_when_asked(&self) -> String {
        self.outer.0.borrow().written.clone()
    }

    /// How many signs of life the windows got since the last call.
    pub fn signs(&mut self) -> usize {
        std::mem::take(&mut self.outer.0.borrow_mut().signs)
    }

    /// From now on the test sees what is looked up, and answers it.
    pub fn looks_up(&mut self) {
        self.outer.0.borrow_mut().looks_up = true;
    }

    fn hear_answers(&mut self) {
        while std::mem::take(&mut self.outer.0.borrow_mut().answered) {
            self.service.hear(Heard::Agents, self.clocks());
        }
    }

    pub fn agents(&mut self, updates: Vec<Update>) {
        self.outer.0.borrow_mut().updates.extend(updates);
        self.hear(Heard::Agents);
    }

    pub fn tracker(&mut self, news: tracker::News) {
        self.hear(Heard::Tracker(news));
    }

    /// The tracker tells of a new or changed record.
    pub fn record(&mut self, record: Record) {
        let record = Some(Box::new(record));
        let (revision, id) = record.as_ref().map(|record| (record.revision, record.id.clone())).unwrap();
        self.tracker(tracker::News::Changed { revision, id, record });
    }

    pub fn desktop(&mut self, news: desktop::News) {
        self.hear(Heard::Desktop(news));
    }

    pub fn set(&mut self, settings: Settings) {
        self.settings = settings.clone();
        self.hear(Heard::Settings(Ok(settings)));
    }

    /// A window opens, with the number `who`.
    pub fn window(&mut self, who: Who, focused: bool, shows: &[&str]) {
        self.hear(Heard::Windows(windows::News::Came(who)));
        self.looks(who, focused, shows);
    }

    /// It says where the user is.
    pub fn looks(&mut self, who: Who, focused: bool, shows: &[&str]) {
        let shows = shows.iter().map(ToString::to_string).collect();
        self.hear(Heard::Windows(windows::News::Said(who, Said::Window { focused, shows })));
    }

    /// Lets the time pass, and wakes the service whenever it asked for that.
    pub fn pass(&mut self, time: Time) {
        let end = self.now + time;
        // The two clocks have nothing to do with each other.
        let next = |world: &World| world.service.next(world.clocks()).map(|due| due - SINCE_BOOT + START);
        while let Some(due) = next(self).filter(|due| *due <= end) {
            let before = self.now;
            self.now = self.now.max(due);
            self.service.tick(self.clocks());
            self.hear_answers();
            assert!(self.now > before || next(self).is_none_or(|after| after > self.now), "it never sleeps");
        }
        self.now = end;
        self.service.tick(self.clocks());
        self.hear_answers();
    }

    /// What it did since the last call.
    pub fn done(&mut self) -> Vec<Did> {
        std::mem::take(&mut self.outer.0.borrow_mut().did)
    }

    /// The commands of [`Self::done`].
    pub fn sent(&mut self) -> Vec<(Ticket, Command)> {
        let sent = self.done().into_iter().filter_map(|did| match did {
            Did::Sent(ticket, command) => Some((ticket, command)),
            _ => None,
        });
        sent.collect()
    }

    /// The titles of the notifications since the last call.
    pub fn shown(&mut self) -> Vec<String> {
        let shown = self.done().into_iter().filter_map(|did| match did {
            Did::Shown { title, .. } => Some(title),
            _ => None,
        });
        shown.collect()
    }

    /// `session` ended a run, and its messages are read if that is asked for.
    pub fn run_ends(&mut self, session: Session, messages: Vec<Message>) {
        let id = session.id.clone();
        self.agents(vec![Update::Works { session: id.clone(), works: false }, Update::Session(Box::new(session))]);
        self.pass(2000);
        self.messages(&id, messages);
    }

    pub fn messages(&mut self, session: &str, messages: Vec<Message>) {
        self.agents(vec![Update::Messages { session: session.into(), messages, older: false }]);
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

const SINCE_BOOT: Time = 5_000_000;

fn clocks(now: Time, off: Time) -> Now {
    Now { steady: now - START + SINCE_BOOT, wall: now + off }
}

fn start(outer: &Outer, file: PathBuf, settings: &Settings, now: Now) -> Service {
    outer.0.borrow_mut().file.clone_from(&file);
    let outside = Outside {
        agents: Box::new(outer.clone()),
        tracker: Box::new(outer.clone()),
        desktop: Box::new(outer.clone()),
        windows: Box::new(outer.clone()),
        speaker: Box::new(outer.clone()),
        awake: Box::new(outer.clone()),
        phones: Box::new(outer.clone()),
    };
    Service::new(outside, file, settings.clone(), now).unwrap()
}

pub fn session(id: &str) -> Session {
    let (project, directory) = (Some("p".to_owned()), HOME.to_owned());
    Session { id: id.into(), title: format!("Title of {id}"), project, directory, created: START, ..Session::default() }
}

/// `session` after a run that ended at `idle`.
pub fn ended(id: &str, idle: Time, outcome: Outcome) -> Session {
    Session { idle: Some(idle), outcome: Some(outcome), ..session(id) }
}

pub fn said(id: &str, text: &str) -> Message {
    Message::User(UserMessage { id: id.into(), created: Some(START), text: text.into(), ..UserMessage::default() })
}

pub fn answered(id: &str, text: &str) -> Message {
    let parts = vec![Part::Text { text: text.into() }];
    Message::Reply(Box::new(Reply { id: id.into(), created: START, completed: Some(START), parts, ..Reply::default() }))
}

pub fn asks(id: &str, session: Option<&str>) -> Request {
    let approval = types::Approval { action: "shell".into(), resources: vec!["ls".into()], ..Default::default() };
    Request {
        id: id.into(),
        session: session.map(str::to_owned),
        directory: session.is_none().then(|| HOME.to_owned()),
        ask: types::Ask::Approval(approval),
    }
}

pub fn on(session: &str, message: &str) -> MessageRef {
    MessageRef { session: session.into(), message: message.into() }
}

pub fn record(revision: u64, id: &str, by: Author, content: Content) -> Record {
    Record { revision, ..sample(id, by, START + revision.cast_signed(), content) }
}

pub fn unsure() -> Refusal {
    Refusal::Unsure("the connection broke".into())
}

/// The list of a tracker that is there again.
pub fn all(revision: u64, records: Vec<Record>) -> tracker::News {
    tracker::News::All { history: HISTORY.into(), revision, records }
}
