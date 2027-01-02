//! Keeps up with an OpenCode server: what it asks, what arrives in any order, what has to be asked again, and what of it
//! is news for whoever listens.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use opencode_kit::async_task::block_on_fast;
use opencode_kit::async_task::{AsyncQueue, spawn_boxed_after};
use opencode_kit::client::{self, Incoming, Request as Read, SESSION_INDEX_LIMIT, Server};
use opencode_kit::model::{self as theirs, Delivery, Pending, SessionInfo, StepError, parse_form, parse_permission};
use opencode_kit::wire_error::WireError;
use rune_core::time::{Instant, UNIX_EPOCH, system_now};
use serde_json::{Value, json};
use types::agents::{
    Agents, Command, PermissionMode, Place, Prompt, Refusal, Start, Ticket, Unanswered, Update, Waiting, Waker, When,
};
use types::{
    Answer, Ask, Author, Checkout, Context, Ended, Family, Message, Overdue, Part, ThreadsNote, Time, UserMessage,
    Waits,
};

use self::halts::Halts;
use crate::approvals::{self, Rest};
use crate::calls::{self, Begun, Call, Calls, Heard, Messages, New, Requeue, What};
use crate::catalog::Reader;
use crate::checkouts::Found;
use crate::computer::Computer;
use crate::display::{self, Question};
use crate::files;
use crate::flights::Flights;
use crate::guard::{Answers, Looked, Stopped};
use crate::permissions;
use crate::reasons::{self, plain};
use crate::requests::{GLOBAL, Requests};
use crate::runs::Runs;
use crate::server::address;
#[cfg(not(target_arch = "wasm32"))]
use crate::server::encode;
use crate::sessions::Sessions;
use crate::talk::Talk;
use crate::translate;
use crate::work;

/// How long to wait before asking the server again for something it didn't answer.
const ASK_AGAIN: Duration = Duration::from_secs(3);
/// How often to ask what runs while something does. The server doesn't say that a run ended when its disk is full.
const STILL_RUNS: Duration = Duration::from_secs(20);
/// How often the server is asked whether it is known by now who answers in a folder. Longer than one such question takes.
const NAMELESS_AGAIN: Duration = Duration::from_secs(5);
/// How long a question about a session can be on its way. The client gives up on one sooner, but doesn't say so.
pub(crate) const LOOKUP: Duration = Duration::from_secs(20);
/// How many messages are read at once.
pub(crate) const PAGE: usize = 80;
/// The server forgets a file that it watches after a day.
const WATCH_AGAIN: Duration = Duration::from_secs(12 * 60 * 60);

pub(crate) fn now() -> Time {
    let since = system_now().duration_since(UNIX_EPOCH);
    since.expect("the clock is before 1970").as_millis() as Time
}

/// What the person reads in the conversations in `directory` that have no agent.
fn unanswered(directory: &str, why: &Answers) -> Vec<String> {
    let unreadable = |file: &String| {
        format!(
            "{file} can't be read, so it isn't known who answers in {directory}. Mend it and begin a new conversation, or \
             pick an agent."
        )
    };
    match why {
        Answers::Unreadable(files) => files.iter().map(unreadable).collect(),
        Answers::Unfit => vec![format!(
            "The settings name an agent for {directory} that isn't there, is switched off or only helps others, so another \
             one answers. Pick an agent, or mend the settings and begin a new conversation."
        )],
        Answers::Nobody(files) => {
            let files = if files.is_empty() { String::new() } else { format!(" ({})", files.join(" and ")) };
            vec![format!(
                "No agent can answer in {directory}: all of them are switched off in the settings{files}. Switch one on and \
                 begin a new conversation."
            )]
        }
        Answers::Unknown => vec![
            "It isn't known who answers in this conversation, because that couldn't be read in time. Pick an agent, or begin a new \
             one."
            .into(),
        ],
        Answers::Agent(_) | Answers::NoFolder => Vec::new(),
    }
}

/// The queues of OpenCode's client: reads go out, everything else comes back through `inbox`.
pub(crate) struct Link {
    pub reads: AsyncQueue<Read>,
    pub inbox: Receiver<Incoming>,
    /// What is asked of the display's plugin, and its answers.
    pub display: AsyncQueue<Question>,
    pub display_inbox: Receiver<display::Answer>,
    /// The same for the plugin for tools and project setups.
    pub setups: AsyncQueue<Question>,
    pub setups_inbox: Receiver<display::Answer>,
    /// What this adapter asks by itself, and its answers.
    pub calls: Calls,
    pub calls_inbox: Receiver<Heard>,
    pub waker: Waker,
}

/// A list that the server has. Each is asked for again until it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum List {
    Projects,
    Conversations,
    Running,
}

/// The messages of a session that may have changed since they were last told.
enum Touched {
    Some(HashSet<String>),
    All,
}

/// What was told last, to tell only what is new.
#[derive(Default)]
struct Told {
    trouble: Vec<String>,
    unanswered: HashMap<String, Unanswered>,
    waits: Waits,
    works: HashSet<String>,
    requests: Vec<String>,
    /// What was said about each approval beside what OpenCode's client knows.
    rests: HashMap<String, Rest>,
    threads: HashMap<String, ThreadsNote>,
    overdue: Overdue,
    overdue_problem: Option<String>,
    /// The messages of the open sessions.
    talks: HashMap<String, Vec<Message>>,
    /// The sessions whose messages were said not to load.
    failed: HashSet<String>,
    /// The messages that wait, and how full it is, of the open sessions.
    queues: HashMap<String, Vec<Waiting>>,
    contexts: HashMap<String, Context>,
}

/// The sessions whose rules are looked at.
#[derive(Default)]
struct Guards {
    waiting: VecDeque<String>,
    flying: HashSet<String>,
    /// What was read of the settings before this doesn't count: since the connection was made, and since they changed, by
    /// folder.
    connected: Option<Instant>,
    since: HashMap<String, Instant>,
    /// Sessions without a mode that an agent may have made while nobody listened.
    unheard: HashSet<String>,
    /// Those of them that are looked at for the last time, unless that fails: by now their first message is there.
    last: HashSet<String>,
    /// Those of them where a look failed, which was said.
    failed: HashSet<String>,
}

/// How often the plugin for tasks is asked what becomes of requests that nobody answers. It also says so when that changes.
const ATTENDS: Duration = Duration::from_secs(10);
/// The time at which a request is denied is told anew when it moved by this much, in milliseconds.
const MOVED: Time = 20_000;

/// An answer to an approval that can end others too.
struct Decided {
    request: String,
    session: String,
    decision: &'static str,
    /// When it was given, and then when the server told it.
    at: Instant,
    /// What waited when the server told it. Only that can have been ended by it.
    others: HashSet<String>,
    /// Those that were, while nobody knows yet whether this answer was the first.
    followed: Vec<String>,
    how: Option<Ended>,
}

/// Said while a session has full access on a server without the plugin that holds what is forbidden.
const OPEN: &str = "With full access, a thread's agent that may only read can also write, because the part of \
                    the app that limits it is missing.";

/// A session that nobody used for so long (a week) gets its new rules when it's used again.
const USED: Time = 7 * 24 * 60 * 60 * 1000;

/// How long after an answer the server still ends what the answer decides too.
const DECIDES: Duration = Duration::from_secs(3);

/// How long an approval waits for the call that asks. The person must hear of it.
const WHOLE: Duration = Duration::from_secs(2);

/// How many of those that rest are looked at at once.
const GUARDS: usize = 4;

/// An OpenCode server, as [`Agents`].
pub struct Opencode {
    pub(crate) server: Server,
    /// The computer that the window runs on, when the server runs there too.
    computer: Option<Arc<dyn Computer>>,
    pub(crate) link: Option<Link>,
    /// Every open session.
    pub(crate) talks: HashMap<String, Talk>,
    pub(crate) requests: Requests,
    pub(crate) family: Family,
    pub(crate) sessions: Sessions,
    pub(crate) runs: Runs,
    /// Why nothing arrives from the server right now.
    pub(crate) offline: bool,
    /// What was last said about that. Each try to connect again fails in the same words, several times a second.
    offline_said: Option<String>,
    /// Why an approval or a question may be missing. It's asked for again until the server answers.
    read_problem: Option<String>,
    /// The lists that were read at least once.
    read: HashSet<List>,
    /// Why a list may be out of date.
    unlisted: HashMap<List, String>,
    /// Sessions the server was asked about and hasn't answered for, and when.
    pub(crate) looked_up: HashMap<String, Instant>,
    /// Those that changed since they were asked about.
    changed_since: HashSet<String>,
    /// Sessions whose run ended, and the server still has to say how.
    ending: HashSet<String>,
    /// Conversations whose threads were asked for and haven't arrived, and when.
    pub(crate) threads_asked: HashMap<String, Instant>,
    /// Those whose threads the server didn't answer for in time.
    threads_late: HashSet<String>,
    /// Lists on their way.
    lists: Flights<List>,
    /// Sessions whose messages are on their way.
    pages: Flights<String>,
    /// Sessions whose fullness is on its way.
    contexts: Flights<String>,
    /// The files that are watched, by folder and path, and since when.
    watched: HashMap<(String, String), Instant>,
    pub(crate) halts: Halts,
    guards: Guards,
    /// The folders that the server is still loading, and how many messages wait for each.
    loading: HashMap<String, usize>,
    /// Files of the settings that can't be read, by the folder where they count.
    unreadable: HashMap<String, Vec<String>>,
    /// Why the last new conversation got no agent, by folder.
    nameless: HashMap<String, Answers>,
    /// Messages that came back because their conversation was deleted. What else is said about them comes too late.
    returned: HashSet<String>,
    /// Conversations where the person picked an agent for a message that went out.
    picked: BTreeSet<String>,
    /// Conversations that were just opened. When one has no agent, the reason may be known in another window only.
    opened: HashSet<String>,
    /// Folders where the server is asked for such a reason.
    looked_into: HashSet<String>,
    /// When the server was asked last whether that is over.
    nameless_asked: HashMap<String, Instant>,
    /// The folders where the server doesn't hold what is forbidden, and those that it was asked about.
    open: HashSet<String>,
    holds_asked: HashSet<String>,
    /// The folder that the server has for each project.
    projects: HashMap<String, String>,
    /// The checkouts that other folders of a project are in, by the project and the folder.
    checkouts: HashMap<(String, String), Checkout>,
    /// Those that the server was asked about since it was reached, whether there are new ones, and why it didn't answer.
    checkouts_asked: HashSet<(String, String)>,
    checkouts_stale: bool,
    /// Those for which it gave no answer.
    checkouts_failed: HashSet<(String, String)>,
    checkouts_unknown: Option<String>,
    /// What OpenCode's client leaves out of each approval, and the sessions that were asked about theirs.
    rests: HashMap<String, Rest>,
    /// How requests ended that weren't told yet, those that waited when the connection was lost, and the person's last
    /// decisions that can count for others too.
    ended: HashMap<String, Ended>,
    missed: HashSet<String>,
    decided: Vec<Decided>,
    pub(crate) rests_asked: HashMap<String, Instant>,
    /// The terminals of each session, as they were last told.
    terminals: HashMap<String, Vec<String>>,
    /// The number of the look that brought the commands in the background.
    background_look: u64,
    /// The number of the look that brought the terminals of each session.
    terminals_looks: HashMap<String, u64>,
    /// Sessions, each with its directory, whose requests couldn't be read.
    pub(crate) unread: HashSet<(String, String)>,
    /// Those that were asked for and haven't arrived.
    pub(crate) asking: HashSet<(String, String)>,
    /// The directories whose requests without a session were read since the connection was made. Events keep them
    /// current after that.
    asked_in: HashSet<String>,
    /// What ran and waited at the start was read.
    waits_known: bool,
    /// Up to when a person has read each conversation, as far as the server was told.
    viewed: HashMap<String, Time>,
    /// Rings when it's time to ask again. One is set at a time.
    alarm: (Sender<()>, Receiver<()>),
    alarm_set: bool,
    /// When the server was asked last what runs.
    pub(crate) runs_asked: Instant,
    /// By directory.
    readers: HashMap<String, Reader>,
    /// What the window was told last about each folder whose lists loaded.
    catalogs: HashMap<String, types::Catalog>,
    /// The conversation that moved the server's default model last, as far as its events say.
    used_last: Option<String>,
    tickets: u64,
    /// What to say at the next [`Agents::poll`].
    news: Vec<Update>,
    told: Told,
    touched: HashMap<String, Touched>,
}

/// The session and directory whose list `request` is on. Only the list of requests that no session made has a
/// directory.
fn place(request: &Pending) -> (String, String) {
    let directory = if request.session() == GLOBAL { request.directory() } else { None };
    (request.session().to_owned(), directory.unwrap_or("").to_owned())
}

/// The session that `message` says was deleted.
fn deleted(message: &Incoming) -> Option<&str> {
    let Incoming::Event { ty, data } = message else { return None };
    if *ty == *"session.deleted" { data["sessionID"].as_str() } else { None }
}

/// Whether `heard` says why a message to `session` didn't go.
fn gives_back(heard: &Heard, session: &str) -> bool {
    match heard {
        Heard::Incoming(Incoming::SendFailed { session: to, .. })
        | Heard::NotSent { session: to, .. }
        | Heard::TakenBack { session: to, .. } => **to == *session,
        _ => false,
    }
}

impl Agents for Opencode {
    fn connect(&mut self, waker: Waker) {
        // What this adapter changes goes out through its own calls, which say who asked.
        let (reads, _, inbox) = client::connect(self.server.clone(), waker.clone());
        let (display, display_inbox) = display::connect(display::RPC, self.server.clone(), waker.clone());
        let (setups, setups_inbox) = display::connect(display::SETUPS, self.server.clone(), waker.clone());
        let (calls, calls_inbox) = calls::connect(self.server.clone(), self.computer.clone(), waker.clone());
        self.attach(Link { reads, inbox, display, display_inbox, setups, setups_inbox, calls, calls_inbox, waker });
    }

    fn send(&mut self, command: Command) -> Ticket {
        self.tickets += 1;
        let ticket = Ticket(self.tickets);
        self.carry_out(ticket, command);
        ticket
    }

    fn poll(&mut self) -> Vec<Update> {
        if let Some(link) = &self.link {
            let arrived: Vec<Incoming> = link.inbox.try_iter().collect();
            let answers: Vec<display::Answer> = link.display_inbox.try_iter().collect();
            let setups: Vec<display::Answer> = link.setups_inbox.try_iter().collect();
            let mut heard: Vec<Heard> = link.calls_inbox.try_iter().collect();
            for message in arrived {
                // Why a message didn't go says more than that its conversation is gone, which can be what came of it.
                if let Some(session) = deleted(&message) {
                    let first: Vec<Heard>;
                    (first, heard) = heard.into_iter().partition(|heard| gives_back(heard, session));
                    first.into_iter().for_each(|heard| self.hear_call(heard));
                }
                self.take(message);
            }
            heard.into_iter().for_each(|heard| self.hear_call(heard));
            self.news.extend(answers.into_iter().map(|display::Answer { ticket, about, answer }| Update::Display {
                ticket: Some(ticket),
                session: about,
                answer,
            }));
            self.news.extend(setups.into_iter().map(|display::Answer { ticket, about, answer }| Update::Setups {
                ticket: Some(ticket),
                directory: about,
                answer,
            }));
            self.take_catalogs();
            if self.alarm.1.try_iter().count() > 0 {
                self.alarm_set = false;
                self.ask_again();
            }
            if self.outstanding() || self.runs.iter().next().is_some() {
                self.set_alarm();
            }
            self.look_at_clock();
        }
        self.tell();
        std::mem::take(&mut self.news)
    }

    fn session_id(&self) -> String {
        client::session_id()
    }

    fn message_id(&self) -> String {
        client::message_id()
    }
}

impl Opencode {
    pub fn new(server: Server) -> Opencode {
        #[cfg(not(target_arch = "wasm32"))]
        let computer = server.is_local().then(|| Arc::new(crate::computer::ThisComputer) as Arc<dyn Computer>);
        #[cfg(target_arch = "wasm32")]
        let computer = None;
        Opencode {
            server,
            computer,
            link: None,
            talks: HashMap::new(),
            requests: Requests::default(),
            family: Family::default(),
            sessions: Sessions::default(),
            runs: Runs::default(),
            offline: false,
            offline_said: None,
            read_problem: None,
            read: HashSet::new(),
            unlisted: HashMap::new(),
            looked_up: HashMap::new(),
            changed_since: HashSet::new(),
            ending: HashSet::new(),
            threads_asked: HashMap::new(),
            threads_late: HashSet::new(),
            lists: Flights::default(),
            pages: Flights::default(),
            contexts: Flights::default(),
            watched: HashMap::new(),
            halts: Halts::default(),
            loading: HashMap::new(),
            guards: Guards::default(),
            unreadable: HashMap::new(),
            nameless: HashMap::new(),
            returned: HashSet::new(),
            picked: BTreeSet::new(),
            opened: HashSet::new(),
            looked_into: HashSet::new(),
            nameless_asked: HashMap::new(),
            open: HashSet::new(),
            holds_asked: HashSet::new(),
            projects: HashMap::new(),
            checkouts: HashMap::new(),
            checkouts_asked: HashSet::new(),
            checkouts_stale: false,
            checkouts_failed: HashSet::new(),
            checkouts_unknown: None,
            rests: HashMap::new(),
            ended: HashMap::new(),
            missed: HashSet::new(),
            decided: Vec::new(),
            rests_asked: HashMap::new(),
            terminals: HashMap::new(),
            background_look: 0,
            terminals_looks: HashMap::new(),
            unread: HashSet::new(),
            asking: HashSet::new(),
            asked_in: HashSet::new(),
            waits_known: false,
            viewed: HashMap::new(),
            alarm: channel(),
            alarm_set: false,
            runs_asked: Instant::now(),
            readers: HashMap::new(),
            catalogs: HashMap::new(),
            used_last: None,
            tickets: 0,
            news: Vec::new(),
            told: Told::default(),
            touched: HashMap::new(),
        }
    }

    /// Whether the server runs on the computer of the window, so that both see the same folders.
    pub fn is_here(&self) -> bool {
        self.computer.is_some()
    }

    /// Asks `computer` for what only a computer can tell.
    pub fn on_computer(mut self, computer: Arc<dyn Computer>) -> Opencode {
        self.computer = Some(computer);
        self
    }

    /// The latest conversation in `directory`, before the connection is made. Waits for the server's answer, which a
    /// browser can't do.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn latest_session(&mut self, directory: &str) -> Result<Option<String>, String> {
        let path =
            format!("/api/session?parentID=null&archived=false&limit=1&order=desc&directory={}", encode(directory));
        let sessions = block_on_fast(self.server.fetch_sessions(&path)).map_err(|e| match e.status() {
            Some(401) => {
                let place = address(&self.server);
                format!("{place} refused the password. Set OPENCODE_SERVER_PASSWORD to the one it runs with.")
            }
            _ => format!("{} didn't list its conversations: {}", address(&self.server), plain(&e)),
        })?;
        let Some(latest) = sessions.into_iter().find(|info| !info.id.is_empty()) else { return Ok(None) };
        let id = latest.id.to_string();
        self.take_info(latest);
        Ok(Some(id))
    }

    /// Nothing is read yet: that waits until the server's events come in (`Incoming::Opened`), so that nothing falls
    /// in between.
    pub(crate) fn attach(&mut self, link: Link) {
        self.readers.values().for_each(|reader| reader.set_waker(link.waker.clone()));
        self.link = Some(link);
    }

    pub(crate) fn link(&self) -> &Link {
        self.link.as_ref().expect("connected before anything is asked")
    }

    pub(crate) fn read(&self, request: Read) {
        self.link().reads.send(request).expect("the client stopped");
    }

    fn call(&mut self, ticket: Option<Ticket>, what: What) {
        (self.link.as_mut().expect("connected before anything is asked").calls)(Call { ticket, what });
    }

    // What is asked for

    fn carry_out(&mut self, ticket: Ticket, command: Command) {
        match command {
            Command::Open { session, directory } => self.open(session, directory),
            Command::Close { session } => {
                self.forget_talk(&session);
            }
            Command::Reload { session } => self.reload(&session, true),
            Command::LookUp { session } => {
                if self.sessions.get(&session).is_none() {
                    if self.link.is_some() && !self.offline {
                        self.refresh(&session);
                    } else {
                        // It's asked as soon as there is a connection.
                        self.looked_up.insert(session, Instant::now());
                    }
                }
                self.news.push(Update::Done(ticket));
            }
            Command::Older { session } => self.read_older(ticket, session),
            Command::Catalog { directory } => self.read_catalog(directory),
            Command::Start(start) => self.start(*start),
            Command::Send { session, prompt, when } => match self.talks.get(&session) {
                Some(talk) => {
                    let directory = talk.directory.clone();
                    self.post(session, directory, prompt, when, None);
                }
                None => self.refuse(ticket, Refusal::Failed("Open the conversation before writing to it.".into())),
            },
            Command::Move { session, message, when } => {
                let delivery = if when == When::Queued { Delivery::Queue } else { Delivery::Steer };
                self.call(Some(ticket), What::Move { session, message, delivery });
            }
            Command::Order { session, messages } => self.requeue(ticket, session, Requeue::Order(messages)),
            Command::Rewrite { session, message, text } => {
                self.requeue(ticket, session, Requeue::Text { message, text });
            }
            Command::Withdraw { session, message } => {
                self.is_out(&session, &message);
                self.call(Some(ticket), What::Withdraw { session, message })
            }
            Command::Stop { session } => {
                let is_known = self.halts.details.contains_key(&session);
                self.forget_later(&session);
                let on_way = self.talks.get(&session).map(Talk::on_way).unwrap_or_default();
                let going = self.halts.going(&session);
                let runs = self.runs.on(&session);
                // Whoever stops an agent that rests means what is about to begin, maybe in another window.
                let halted = self.sessions.get(&session).is_some_and(|info| self.halted(info).is_some());
                let mark = !runs || !is_known || halted || !going.is_empty();
                if runs && (mark || !on_way.is_empty()) {
                    // What takes back a message waits for it. What runs ends now.
                    let (session, on_way, going) = (session.clone(), Vec::new(), Vec::new());
                    self.call(None, What::Stop { session, on_way, going, mark: None });
                }
                let mark = mark.then(|| self.halts.mark(&session));
                self.call(Some(ticket), What::Stop { session, on_way, going, mark });
            }
            Command::GoOn { session, model, at } => self.go_on(ticket, session, model, at),
            Command::GoOnAfterRestart(go_on) => {
                self.go_on_after_restart(go_on);
                self.news.push(Update::Done(ticket));
            }
            Command::Tell { session, id, text, label, wake } => {
                self.call(Some(ticket), What::Tell { session, id, text, label, wake });
            }
            Command::Answer { request, answer } => self.answer(ticket, &request, answer),
            Command::Attend => self.call(None, What::Attend { after: Duration::ZERO }),
            Command::AnswerLate { request, allow } => {
                self.news.push(Update::Answering { request: request.clone(), sent: true });
                self.call(Some(ticket), What::AnswerLate { request, allow });
            }
            Command::Fork { session, before, agent } => self.call(Some(ticket), What::Fork { session, before, agent }),
            Command::Rewind { session, to, files, overwrite } => {
                if let Some(talk) = self.talks.get_mut(&session) {
                    talk.goes_back();
                }
                self.call(Some(ticket), What::Rewind { session, to, files, overwrite });
            }
            Command::UndoRewind { session, overwrite } => {
                self.call(Some(ticket), What::UndoRewind { session, overwrite });
            }
            Command::Compact { session } => {
                self.call(Some(ticket), What::Compact { session, id: client::message_id() });
            }
            Command::Rename { session, title } => self.update(ticket, session, json!({"title": title})),
            Command::Archive { session, archived } => self.update(ticket, session, json!({"archived": archived})),
            Command::Delete { session } => self.call(Some(ticket), What::Delete { session }),
            Command::WorkIn { session, directory } => self.call(Some(ticket), What::WorkIn { session, directory }),
            Command::Viewed { session, until } => {
                self.viewed.insert(session.clone(), until);
                self.tell_session(&session);
                self.call(Some(ticket), What::Viewed { session, until });
            }
            Command::Display { session, directory, method, input } => {
                let question = Question { ticket, about: session, directory, method, input };
                self.link().display.send(question).expect("the display's client stopped");
            }
            Command::Setups { directory, method, input } => {
                let question = Question { ticket, about: directory.clone(), directory, method, input };
                self.link().setups.send(question).expect("the client for setups stopped");
            }
            Command::Usage { of, from, to } => self.call(Some(ticket), What::Usage { of, from, to }),
            Command::Compose { prompt, model } => self.call(Some(ticket), What::Compose { prompt, model }),
            Command::RanWith { session, at } => self.call(Some(ticket), What::RanWith { session, at }),
            Command::Limits => self.call(Some(ticket), What::Limits),
            Command::Versions => self.call(Some(ticket), What::Versions),
            Command::Accounts(ask) => self.call(Some(ticket), What::Accounts(ask)),
            Command::Find { directory, words } => self.file(ticket, files::What::Find { directory, words }),
            Command::List { directory, path } => self.file(ticket, files::What::List { directory, path }),
            Command::AskedChange { request, path } => match self.requests.get(&request) {
                Some(asks) => {
                    let session = asks.session().to_owned();
                    self.call(Some(ticket), What::AskedChange { session, request, path });
                }
                None => self.refuse(ticket, Refusal::Failed(approvals::GONE.into())),
            },
            Command::Read { directory, path } => self.file(ticket, files::What::Read { directory, path }),
            Command::Write { directory, path, text, from } => {
                self.file(ticket, files::What::Write { directory, path, text, from });
            }
            Command::Watch { directory, path } => {
                self.watched.insert((directory.clone(), path.clone()), Instant::now());
                self.file(ticket, files::What::Watch { directory, path });
            }
            Command::Changes { directory, since } => self.file(ticket, files::What::Changes { directory, since }),
            Command::Within { directory, path } => self.file(ticket, files::What::Within { directory, path }),
            Command::StartGit { directory } => {
                // OpenCode loads the folder anew then, and drops what waits there.
                let there =
                    |session: &str| self.sessions.get(session).is_some_and(|info| *info.directory == *directory);
                if self.requests.iter().any(|request| there(request.session())) {
                    let why =
                        "An agent in this folder waits for an answer, and its question would be lost. Answer it first.";
                    return self.refuse(ticket, Refusal::Failed(why.into()));
                }
                self.file(ticket, files::What::StartGit { directory });
            }
            Command::Terminals { session } => self.file(ticket, files::What::Terminals { session }),
            Command::StartTerminal { session, name, command } => {
                let talk = self.talks.get(&session).filter(|_| self.sessions.get(&session).is_none());
                let folder = talk.map(|talk| talk.directory.clone());
                self.file(ticket, files::What::StartTerminal { session, folder, name, command });
            }
            Command::Running => {
                // Also conversations that nothing was sent in yet. The server doesn't list the terminals of all of them.
                let listed = self.sessions.iter().map(|session| session.id.to_string());
                let sessions: BTreeSet<String> = listed.chain(self.talks.keys().cloned()).collect();
                self.file(ticket, files::What::Running { sessions: sessions.into_iter().collect() });
            }
            Command::StopBackground { session, id } => self.file(ticket, files::What::StopBackground { session, id }),
            Command::BackgroundOutput { session, id } => {
                self.file(ticket, files::What::BackgroundOutput { session, id })
            }
            Command::EndTerminal { terminal } => {
                let runs_in = self.terminals.iter().find(|(_, terminals)| terminals.contains(&terminal));
                let session = runs_in.map(|(session, _)| session.clone());
                self.file(ticket, files::What::EndTerminal { terminal, session });
            }
        }
    }

    fn file(&mut self, ticket: Ticket, what: files::What) {
        self.call(Some(ticket), What::File(what));
    }

    fn update(&mut self, ticket: Ticket, session: String, change: Value) {
        self.call(Some(ticket), What::Update { session, change });
    }

    fn requeue(&mut self, ticket: Ticket, session: String, change: Requeue) {
        if let Some(talk) = self.talks.get_mut(&session) {
            talk.change(&change, &self.runs);
            self.touch(&session);
        }
        let runs = self.runs.on(&session);
        self.call(Some(ticket), What::Requeue { session, change, runs });
    }

    fn read_older(&mut self, ticket: Ticket, session: String) {
        let Some(talk) = self.talks.get(&session) else {
            return self.refuse(ticket, Refusal::Failed("Open the conversation before reading on.".into()));
        };
        match talk.older.clone() {
            Some(cursor) => self.call(Some(ticket), What::Older { session, cursor }),
            None => self.news.push(Update::Older { session, messages: Vec::new(), older: false }),
        }
    }

    fn refuse(&mut self, ticket: Ticket, why: Refusal) {
        self.news.push(Update::Refused { ticket, why });
    }

    fn open(&mut self, session: String, directory: String) {
        self.opened.insert(session.clone());
        let exists = self.sessions.get(&session).is_some();
        let connected = self.link.is_some();
        if !self.talks.contains_key(&session) {
            let mut talk = Talk::new(session.clone(), directory.clone(), exists);
            talk.listen(exists);
            talk.unsure = !exists;
            self.talks.insert(session.clone(), talk);
            self.touch(&session);
            if exists && connected {
                self.reload(&session, true);
            }
        }
        if !connected {
            return;
        }
        self.read_requests(GLOBAL.to_owned(), directory);
        if exists {
            self.read_around(session);
        }
    }

    /// Reads what belongs to an open session: what waits for the person in it, and its threads.
    fn read_around(&mut self, session: String) {
        self.read_requests(session.clone(), String::new());
        let root = self.family.root(&session).unwrap_or(&session).to_owned();
        HashSet::from([root, session]).into_iter().for_each(|session| self.read_threads(session));
    }

    /// The server named `session`. When it was opened before that, its messages are read now.
    fn found(&mut self, session: &str) {
        if let Some(talk) = self.talks.get_mut(session).filter(|talk| talk.unsure)
            && self.link.is_some()
        {
            talk.found();
            self.reload(session, true);
            self.read_around(session.to_owned());
        }
    }

    fn start(&mut self, start: Start) {
        let Start { session, place, parent, title, permissions, prompt } = start;
        let directory = match &place {
            Place::Folder(directory) => directory.clone(),
            // Until the server has made it.
            Place::NewWorktree { of, .. } => of.clone(),
        };
        if !self.talks.contains_key(&session) {
            self.talks.insert(session.clone(), Talk::new(session.clone(), directory.clone(), false));
        }
        let prompt = Prompt { permissions: permissions.or(prompt.permissions), ..prompt };
        self.post(session, directory, prompt, When::Now, Some((place, parent, title)));
    }

    /// `starts` is where a new session works, who started it, and what it is called.
    fn post(
        &mut self,
        session: String,
        directory: String,
        prompt: Prompt,
        when: When,
        starts: Option<(Place, Option<String>, Option<String>)>,
    ) {
        let info = self.sessions.get(&session);
        let talk = self.talks.get(&session).expect("whoever calls this opened it");
        let permissions = prompt.permissions;
        if when == When::Queued && talk.busy(&self.runs) {
            let model = info.and_then(|info| info.model.as_deref()).and_then(translate::choice);
            let agent = info.map(|info| info.agent.as_str());
            let mode = self.halts.details.get(&session).and_then(|details| details.permissions);
            let same = prompt.model.is_none() || prompt.model == model;
            let same = same && (prompt.agent.is_none() || prompt.agent.as_deref() == agent);
            if !same || (permissions.is_some() && permissions != mode) {
                // The server changes them at once, in the middle of the work before this message.
                let why = "A queued message can't have another model, agent or permissions here. Send it now, or \
                           when the agent is done.";
                let (message, text, files) = (prompt.id, prompt.text, prompt.files);
                let why = Refusal::NotSupported(why.into());
                return self.news.push(Update::NotSent { session, message, text, files, why });
            }
        }
        let (id, text, files) = (prompt.id.clone(), prompt.text.clone(), prompt.files.clone());
        let command = prompt.shortcut.is_some();
        let theirs = match translate::prompt(prompt, when, &directory) {
            Ok(prompt) => prompt,
            Err(why) => {
                let (message, why) = (id, Refusal::Failed(why));
                return self.news.push(Update::NotSent { session, message, text, files, why });
            }
        };
        let first = starts.filter(|_| info.is_none());
        let talk = self.talks.get_mut(&session).expect("found above");
        // The server will have it because of this.
        talk.unsure = false;
        let message = UserMessage { id, created: None, text, files, by: Author::User };
        let waits = if command && theirs.command.is_some() {
            talk.post_shortcut(message, &mut self.runs)
        } else {
            talk.post(message, when, &mut self.runs)
        };
        self.touch(&session);
        let what = match first.filter(|_| !waits) {
            // The first message creates the conversation. One typed right after it waits its turn behind it.
            Some((place, parent, title)) => {
                What::Start(Box::new(New { session, place, parent, title, permissions, prompt: theirs }))
            }
            None => {
                let unnamed = self.is_unnamed(&session);
                What::Send { session, permissions, prompt: Box::new(theirs), unnamed }
            }
        };
        self.call(None, what);
    }

    /// Whether `session` may be a conversation of the person without an agent, that rests.
    fn is_unnamed(&self, session: &str) -> bool {
        let info = self.sessions.get(session);
        info.is_none_or(|info| info.agent.is_empty() && info.parent.is_none()) && !self.runs.on(session)
    }

    fn answer(&mut self, ticket: Ticket, id: &str, answer: Answer) {
        let gone = "This request was answered already, or an answer is on its way.";
        let Some(request) = self.requests.get(id) else { return self.refuse(ticket, Refusal::Failed(gone.into())) };
        let fits = match translate::request(request, &Rest::default()).ask {
            Ask::Approval(_) => translate::decision(&answer).is_some(),
            Ask::Questions(_) => translate::decision(&answer).is_none(),
        };
        if !fits {
            return self.refuse(ticket, Refusal::Failed("The answer isn't one to this request.".into()));
        }
        let Some(request) = self.requests.send(id) else { return self.refuse(ticket, Refusal::Failed(gone.into())) };
        let (session, directory) = (request.session().to_owned(), request.directory().map(str::to_owned));
        self.news.push(Update::Answering { request: id.to_owned(), sent: true });
        // "This one time" decides nothing else.
        if let Some(decision) = translate::decision(&answer).filter(|decision| *decision != "once") {
            self.decided.retain(|decided| decided.how.is_none() || decided.at.elapsed() < DECIDES);
            let (request, session) = (id.to_owned(), session.clone());
            let (others, followed) = (HashSet::new(), Vec::new());
            self.decided.push(Decided { request, session, decision, at: Instant::now(), others, followed, how: None });
        }
        let edits = matches!(&request, Pending::Permission { action, .. } if action == "edit");
        let changes = edits && matches!(answer, Answer::Once | Answer::Always | Answer::Anyway);
        self.call(Some(ticket), What::Answer { session, request: id.to_owned(), directory, answer, changes });
    }

    fn read_catalog(&mut self, directory: String) {
        let waker = self.link.as_ref().map(|link| link.waker.clone());
        let reader = self.readers.entry(directory.clone()).or_default();
        waker.into_iter().for_each(|waker| reader.set_waker(waker));
        reader.request(&self.server, &directory);
    }

    fn take_catalogs(&mut self) {
        let taken = self.readers.iter().filter_map(|(directory, reader)| Some((directory.clone(), reader.take()?)));
        for (directory, answers) in taken.collect::<Vec<_>>() {
            let catalog = answers.as_ref().map(translate::catalog).map_err(Clone::clone);
            self.catalogs.remove(&directory);
            self.catalogs.extend(catalog.clone().ok().map(|catalog| (directory.clone(), catalog)));
            self.news.push(Update::Catalog { directory, catalog });
        }
        let taken =
            self.readers.iter().filter_map(|(directory, reader)| Some((directory, reader, reader.take_default()?)));
        for (directory, reader, model) in taken {
            // Before the lists are here, or after they failed, they bring it themselves.
            let Some(catalog) = self.catalogs.get_mut(directory) else { continue };
            match model.as_ref().map(translate::default_model) {
                Ok(model) if model == catalog.default_model => {}
                Ok(model) => {
                    catalog.default_model = model;
                    self.news.push(Update::Catalog { directory: directory.clone(), catalog: Ok(catalog.clone()) });
                }
                // The lists say what is wrong, where the person sees it.
                Err(_) => reader.request(&self.server, directory),
            }
        }
    }

    /// Reads the server's default model again when `ty` may have changed it. Without one in the settings, it is that of
    /// the conversation that was used last: of the one that the server wrote something about last, which is no thread, is
    /// not archived and has a model.
    fn moves_default(&mut self, session: &str, ty: &str, data: &Value) {
        let Some(what) = ty.strip_prefix("session.") else { return };
        // After these the conversation is another one for that rule.
        let changes = ["created", "model.selected", "archived", "unarchived", "deleted"].contains(&what);
        // These only make it the last one. The begin and the end of a run are not among them.
        let touches = ["inbox.enqueued", "step.started", "step.ended", "step.failed", "agent.selected", "renamed"];
        let touches = touches.iter().chain(&["moved", "revert.staged", "revert.cleared", "revert.committed"]);
        let touches = touches.clone().any(|one| *one == what) && self.used_last.as_deref() != Some(session);
        let thread =
            data["parentID"].is_string() || self.sessions.get(session).is_some_and(|known| known.parent.is_some());
        if thread || !(changes || touches) {
            return;
        }
        self.used_last = Some(session.to_owned());
        self.readers.iter().for_each(|(directory, reader)| reader.request_default(&self.server, directory));
    }

    // What is asked of the server

    /// Reads everything again that may have changed while no events came in.
    fn catch_up(&mut self) {
        self.readers.iter().for_each(|(directory, reader)| reader.request(&self.server, directory));
        [List::Projects, List::Conversations, List::Running].into_iter().for_each(|list| self.read_list(list));
        // Whatever was asked while the connection was gone may never be answered.
        self.changed_since.clear();
        self.asked_in.clear();
        // What the server didn't hear about may still be unread.
        std::mem::take(&mut self.viewed).into_keys().for_each(|session| self.tell_session(&session));
        std::mem::take(&mut self.looked_up).into_keys().for_each(|session| self.refresh(&session));
        // Whatever waited may be gone, and what couldn't be read before can be read now.
        let waiting = self.requests.iter().map(place);
        let mut places: HashSet<(String, String)> = waiting.chain(self.unread.iter().cloned()).collect();
        let mut roots = HashSet::new();
        for talk in self.talks.values_mut() {
            places.insert((GLOBAL.to_owned(), talk.directory.clone()));
            let exists = self.sessions.get(&talk.id).is_some();
            talk.listen(exists);
            talk.unsure &= !exists;
            if exists {
                places.insert((talk.id.clone(), String::new()));
                roots.insert(self.family.root(&talk.id).unwrap_or(&talk.id).to_owned());
            }
        }
        let existing: Vec<String> = self.talks.keys().filter(|id| self.sessions.get(id).is_some()).cloned().collect();
        existing.iter().for_each(|id| self.reload(id, true));
        places.into_iter().for_each(|(session, directory)| self.read_requests(session, directory));
        roots.into_iter().for_each(|root| self.read_threads(root));
        self.look_for_cut_off();
        self.call(None, What::File(files::What::Background));
        self.watched.values_mut().for_each(|since| *since = Instant::now());
        self.watch(self.watched.keys().cloned().collect());
        self.sort_out(None);
    }

    fn watch(&mut self, files: Vec<(String, String)>) {
        for (directory, path) in files {
            self.call(None, What::File(files::What::Watch { directory, path }));
        }
    }

    fn read_list(&mut self, list: List) {
        if self.lists.leave(list) {
            if list == List::Running {
                self.runs_asked = Instant::now();
            }
            self.read(match list {
                List::Projects => Read::Projects,
                List::Conversations => Read::Sessions { epoch: self.sessions.now() },
                List::Running => Read::Active { epoch: self.runs.now() },
            });
        }
    }

    /// Whether the server still owes an answer, or gave none.
    pub(crate) fn outstanding(&self) -> bool {
        !self.offline
            && (!self.unlisted.is_empty()
                || !self.unread.is_empty()
                || !self.looked_up.is_empty()
                || !self.threads_asked.is_empty()
                || self.halts.suspected.is_some()
                || !self.nameless.is_empty()
                || self.talks.values().any(|talk| talk.load_problem.is_some() || talk.wonders(&self.runs)))
    }

    /// Asks again for what the server didn't answer, unless the question is still on its way. A lost connection asks for
    /// everything when it's back.
    pub(crate) fn ask_again(&mut self) {
        if self.offline {
            return;
        }
        let mut lists: HashSet<List> = self.unlisted.keys().copied().collect();
        if self.halts.suspected.is_some() || self.talks.values().any(|talk| talk.wonders(&self.runs)) {
            lists.insert(List::Running);
        }
        if self.runs.iter().next().is_some() && self.runs_asked.elapsed() >= STILL_RUNS {
            lists.insert(List::Running);
        }
        lists.retain(|list| !self.lists.flying(list));
        lists.into_iter().for_each(|list| self.read_list(list));
        let unread: Vec<_> = self.unread.difference(&self.asking).cloned().collect();
        unread.into_iter().for_each(|(session, directory)| self.read_requests(session, directory));
        let unloaded = self.talks.values().filter(|talk| talk.load_problem.is_some() && !self.pages.flying(&talk.id));
        let unloaded: Vec<String> = unloaded.map(|talk| talk.id.clone()).collect();
        unloaded.iter().for_each(|session| self.reload(session, true));
        // The client doesn't say when it couldn't find out.
        let late = |asked: &Instant| asked.elapsed() >= LOOKUP;
        let sessions: Vec<String> = self.looked_up.extract_if(|_, asked| late(asked)).map(|(id, _)| id).collect();
        sessions.into_iter().for_each(|session| self.refresh(&session));
        let roots: Vec<String> = self.threads_asked.extract_if(|_, asked| late(asked)).map(|(id, _)| id).collect();
        self.threads_late.extend(roots.iter().cloned());
        roots.into_iter().for_each(|root| self.read_threads(root));
        self.nameless_asked.retain(|directory, _| self.nameless.contains_key(directory));
        let is_due = |asked: Option<&Instant>| asked.is_none_or(|asked| asked.elapsed() >= NAMELESS_AGAIN);
        let due = self.nameless.keys().filter(|directory| is_due(self.nameless_asked.get(*directory)));
        for directory in due.cloned().collect::<Vec<_>>() {
            self.nameless_asked.insert(directory.clone(), Instant::now());
            self.call(None, What::WhoAnswers { directory });
        }
    }

    fn set_alarm(&mut self) {
        if !self.alarm_set {
            self.alarm_set = true;
            let (ring, waker) = (self.alarm.0.clone(), self.link().waker.clone());
            let rung = Box::pin(async move {
                // Nobody listens any more once the window is closed.
                if ring.send(()).is_ok() {
                    waker();
                }
            });
            spawn_boxed_after("ask-again", ASK_AGAIN, rung).expect("no timer thread");
        }
    }

    fn read_requests(&mut self, session: String, directory: String) {
        let epoch = self.requests.next_read();
        self.asking.insert((session.clone(), directory.clone()));
        if session == GLOBAL {
            self.asked_in.insert(directory.clone());
        }
        self.read(Read::Pending { session, directory: Some(directory), epoch });
    }

    pub(crate) fn read_threads(&mut self, root: String) {
        self.read(Read::Children(root.clone()));
        self.threads_asked.insert(root, Instant::now());
    }

    /// Reads the messages of `session` again, if it is open. `whole`: and its details, and how full it is.
    fn reload(&mut self, session: &str, whole: bool) {
        let Some(talk) = self.talks.get_mut(session) else { return };
        talk.whole |= whole;
        if self.pages.leave(session.to_owned()) {
            let whole = std::mem::take(&mut talk.whole);
            let asked = talk.ask_page();
            self.call(None, What::Page { session: session.to_owned(), asked, whole });
        }
    }

    fn read_queue(&mut self, session: &str) {
        if let Some(talk) = self.talks.get_mut(session) {
            let asked = talk.ask();
            self.call(None, What::Queue { session: session.to_owned(), asked });
        }
    }

    fn read_context(&mut self, session: &str) {
        if self.talks.contains_key(session) && self.contexts.leave(session.to_owned()) {
            self.call(None, What::Context { session: session.to_owned() });
        }
    }

    /// Asks what `session` looks like now. One question at a time, so that no older answer lands after a newer one.
    fn refresh(&mut self, session: &str) {
        if self.looked_up.contains_key(session) {
            self.changed_since.insert(session.to_owned());
        } else {
            self.looked_up.insert(session.to_owned(), Instant::now());
            self.read(Read::Lookup(session.to_owned()));
        }
    }

    /// A run of `session` ended. That is told once the server has said how, so nobody takes the end of the run before for
    /// the end of this one.
    fn ends(&mut self, session: &str) {
        self.ending.insert(session.to_owned());
        self.refresh(session);
    }

    /// The server answered what `session` looks like.
    fn refreshed(&mut self, session: &str) {
        self.looked_up.remove(session);
        if self.changed_since.remove(session) {
            self.refresh(session);
        } else {
            self.ending.remove(session);
        }
    }

    /// Asks about sessions until it's known which conversation everything that runs or waits belongs to. `asker` is a
    /// session a request just came from.
    fn sort_out(&mut self, asker: Option<&str>) {
        if self.link.is_none() {
            return;
        }
        // A tool of a running agent can ask something that OpenCode ties to its directory only.
        let directories =
            self.runs.iter().filter_map(|session| self.sessions.get(session)).map(|info| &*info.directory);
        let new: HashSet<String> =
            directories.filter(|directory| !self.asked_in.contains(*directory)).map(str::to_owned).collect();
        new.into_iter().for_each(|directory| self.read_requests(GLOBAL.to_owned(), directory));
        let waiting = self.requests.iter().map(Pending::session).filter(|s| *s != GLOBAL);
        let sessions = self.runs.iter().chain(asker).chain(waiting);
        let unknown: HashSet<String> = sessions.filter_map(|s| self.family.unknown(s)).map(str::to_owned).collect();
        for session in unknown {
            if !self.looked_up.contains_key(&session) {
                self.refresh(&session);
            }
        }
    }

    // What the server says

    /// The conversations `named` were in a list.
    fn show(&mut self, named: &[String]) {
        // First who started whom, because nothing in the metadata may contradict that.
        for info in self.sessions.iter().filter(|info| info.parent.is_some()) {
            self.family.learn(&info.id, info.parent.as_deref());
        }
        named.iter().for_each(|session| self.find_place(session));
        named.iter().for_each(|session| {
            self.tell_session(session);
            self.found(session);
        });
    }

    /// The list of all conversations arrived. It was asked for when [`Sessions::now`] was `epoch`.
    fn take_sessions(&mut self, mut sessions: Vec<SessionInfo>, epoch: u64) {
        sessions.retain(|info| !info.id.is_empty());
        let named: Vec<String> = sessions.iter().map(|info| info.id.to_string()).collect();
        let missing = self.sessions.listed(sessions, epoch);
        self.show(&named);
        // This may ask for the next list, which must count as newer than this one.
        self.listed(List::Conversations);
        missing.iter().for_each(|session| self.refresh(session));
        self.news.push(Update::AllSessions);
        self.sort_out(None);
    }

    /// Takes in one thing that the server said.
    pub(crate) fn take(&mut self, message: Incoming) {
        match message {
            Incoming::Messages { session, messages } => {
                if let Some(talk) = self.talks.get_mut(&session) {
                    talk.messages(messages, None, u64::MAX);
                    self.touch(&session);
                }
                self.page_landed(&session);
            }
            Incoming::Delta(ref d) => self.stream(&d.session_id.clone(), &d.assistant_message_id.clone(), message),
            Incoming::StepStreamed(ref s) => {
                self.stream(&s.session_id.clone(), &s.assistant_message_id.clone(), message);
            }
            Incoming::PartLifecycle(ref p) => {
                self.stream(&p.session_id.clone(), &p.assistant_message_id.clone(), message);
            }
            Incoming::ToolProgress { ref session_id, ref assistant_message_id, .. } => {
                self.stream(&session_id.clone(), &assistant_message_id.clone(), message);
            }
            Incoming::ToolEvent(ref e) => self.stream(&e.session_id.clone(), &e.assistant_message_id.clone(), message),
            Incoming::Event { ty, data } => self.take_event(&ty, &data),
            Incoming::Pending { session, directory, epoch, permissions, forms } => {
                self.take_requests(session, directory.expect("asked for with one"), epoch, permissions, forms);
            }
            Incoming::Active { ids, epoch } => {
                let before: Vec<String> = self.runs.iter().map(str::to_owned).collect();
                self.runs.listed(&ids, epoch);
                for session in before.iter().filter(|session| !self.runs.on(session)).collect::<Vec<_>>() {
                    self.ends(session);
                    self.talks.get_mut(session).into_iter().for_each(Talk::rests);
                }
                self.listed(List::Running);
                let quiet = self.talks.values_mut().filter_map(|talk| talk.runs_listed(epoch).then(|| talk.id.clone()));
                // No event told of what these did, so there may be more that none told of.
                let quiet: HashSet<String> =
                    before.into_iter().chain(quiet).filter(|session| !self.runs.on(session)).collect();
                quiet.iter().for_each(|session| self.reload(session, false));
                // What waits for the person is still running.
                ids.into_iter().for_each(|session| self.read_requests(session, String::new()));
                self.sort_out(None);
                self.settle_waits();
                self.look(List::Running);
            }
            Incoming::ActiveFailed(e) => self.not_listed(List::Running, &e),
            Incoming::Projects(projects) => {
                self.listed(List::Projects);
                let projects: Vec<_> = projects.iter().filter_map(translate::project).collect();
                self.projects = projects.iter().map(|one| (one.id.clone(), one.directory.clone())).collect();
                self.checkouts_stale = true;
                self.news.push(Update::Projects(projects));
                // Before that, nobody could say that one works elsewhere.
                let unknown = self.sessions.iter().filter(|info| self.checkout(info) != Checkout::Own);
                let unknown: Vec<String> = unknown.map(|info| info.id.to_string()).collect();
                unknown.iter().for_each(|session| self.tell_session(session));
            }
            // They stand in the lists at once, and the older ones follow.
            Incoming::Sessions { mut sessions, epoch } if sessions.len() >= SESSION_INDEX_LIMIT => {
                sessions.retain(|info| !info.id.is_empty());
                let named: Vec<String> = sessions.iter().map(|info| info.id.to_string()).collect();
                self.sessions.listed(sessions, epoch);
                self.show(&named);
                self.news.push(Update::NewestSessions);
                self.call(None, What::AllSessions { epoch });
            }
            Incoming::Sessions { sessions, epoch } => self.take_sessions(sessions, epoch),
            Incoming::Children { parent, sessions } => {
                self.threads_asked.remove(&parent);
                self.threads_late.remove(&parent);
                let named: HashSet<String> = sessions.iter().map(|info| info.id.to_string()).collect();
                self.take_infos(sessions);
                // It was deleted while no events came in, or started after the question.
                let known = self.sessions.iter().filter(|info| info.parent.as_deref() == Some(&*parent));
                let missing: Vec<String> =
                    known.map(|info| info.id.to_string()).filter(|id| !named.contains(id)).collect();
                missing.iter().for_each(|session| self.refresh(session));
            }
            Incoming::Info(info) => {
                let session = info.id.to_string();
                let found = self.sessions.get(&session).is_none() && self.talks.contains_key(&session);
                self.take_info(info);
                self.refreshed(&session);
                if found {
                    // Its creation was reported as failed, but the server has it.
                    self.reload(&session, false);
                }
            }
            // It was made since the question, or something else came about it. The next answer counts. One that nobody knows may
            // only have been asked about twice.
            Incoming::LookupMissing(id) if self.changed_since.contains(&id) && self.sessions.get(&id).is_some() => {
                self.refreshed(&id);
            }
            Incoming::LookupMissing(id) => {
                // It may have been asked about before it was made.
                let was_there = self.sessions.get(&id).is_some();
                self.gone(&id, was_there);
                if self.family.unknown(&id) == Some(&id) {
                    self.family.learn(&id, None);
                }
                self.refreshed(&id);
                self.sort_out(None);
            }
            Incoming::Created(info, prompt) => {
                let session = info.id.to_string();
                if self.looked_up.contains_key(&session) {
                    self.changed_since.insert(session.clone());
                }
                self.take_info(info);
                if let Some(id) = prompt {
                    self.sent(session, id);
                }
            }
            Incoming::PromptAccepted { session, id } => self.sent(session, id),
            Incoming::SendFailed { session, id, error } => {
                // One that was deleted has let go of its messages.
                self.not_sent(&session, id, calls::refusal(&error));
                // The answer may have been lost rather than the message: see what the server has.
                self.refresh(&session);
                if self.sessions.get(&session).is_some() {
                    self.reload(&session, false);
                }
            }
            Incoming::Opened | Incoming::Reconnected => {
                self.offline = false;
                self.offline_said = None;
                self.holds_asked.clear();
                self.checkouts_asked.clear();
                self.checkouts_unknown = None;
                // It may be another server by now, or the same with other settings. The next conversation tells.
                self.nameless.clear();
                self.news.push(Update::Connected);
                self.catch_up();
            }
            Incoming::StreamDown(e) | Incoming::Unanswered(e) => {
                self.talks.values_mut().for_each(Talk::gap);
                self.offline = true;
                self.missed.extend(self.requests.iter().map(|request| request.id().to_owned()));
                let why = reasons::away(&e);
                if self.offline_said.as_ref() != Some(&why) {
                    reasons::note(&format!("not connected to {}: {e}", address(&self.server)));
                    self.offline_said = Some(why.clone());
                    self.news.push(Update::Offline(why));
                }
            }
            Incoming::Failed(e) => self.failed(&e),
            // Parts of OpenCode this app doesn't show.
            _ => {}
        }
    }

    /// The sessions with a permission mode get what the settings say now, those in `directory` or everywhere. One that
    /// rests can be woken by others: a thread's report, a program, another window. One that nobody used for a week gets it
    /// when it's used again, because the server has to load its folder for that.
    fn guard_all(&mut self, directory: Option<&str>) {
        match directory {
            Some(directory) => _ = self.guards.since.insert(directory.to_owned(), Instant::now()),
            None => {
                self.guards.since.clear();
                self.guards.connected = Some(Instant::now());
            }
        }
        let has_mode = |id: &str| self.halts.details.get(id).is_some_and(|details| details.permissions.is_some());
        let used = |info: &SessionInfo| {
            let last = info.updated.max(info.busy.get().unwrap_or(0)).max(info.idle.get().unwrap_or(0));
            last > now() - USED || self.talks.contains_key(&*info.id)
        };
        let here = |info: &SessionInfo| directory.is_none_or(|directory| *info.directory == *directory);
        let looked_at = |id: &str| has_mode(id) || self.guards.unheard.contains(id);
        let rest = self.sessions.iter().filter(|info| looked_at(&info.id) && !info.is_archived());
        let mut rest: Vec<&SessionInfo> = rest.filter(|info| used(info) && here(info)).collect();
        // What is read about a folder does for all sessions in it.
        rest.sort_by(|a, b| a.directory.cmp(&b.directory));
        let rest: Vec<String> = rest.into_iter().map(|info| info.id.to_string()).collect();
        // Also when nothing is known about them yet.
        let work = self.runs.iter().filter(|id| self.sessions.get(id).is_none_or(here));
        let work: Vec<String> = work.map(str::to_owned).collect();
        work.into_iter().for_each(|session| self.guard_now(session, Begun::Known));
        for session in rest {
            if !self.guards.waiting.contains(&session) {
                self.guards.waiting.push_back(session);
            }
        }
        self.guard_more();
    }

    /// Looks at the rules of `session` before all that rest.
    fn guard_now(&mut self, session: String, begun: Begun) {
        if self.guards.flying.contains(&session) {
            // Once more when that is over: it may have read what was before.
            self.guards.waiting.retain(|waiting| *waiting != session);
            self.guards.waiting.push_front(session);
        } else {
            self.look_at_rules(session, begun);
        }
    }

    /// Looks at the rules of those that wait for it, a few at a time: there can be hundreds.
    fn guard_more(&mut self) {
        // A lost connection looks at all of them again when it's back.
        while !self.offline
            && self.guards.flying.len() < GUARDS
            && let Some(at) = self.guards.waiting.iter().position(|session| !self.guards.flying.contains(session))
        {
            let session = self.guards.waiting.remove(at).expect("just found");
            self.look_at_rules(session, Begun::Known);
        }
    }

    /// The permission modes of the sessions that work now.
    fn modes_at_work(&self) -> Vec<PermissionMode> {
        self.runs.iter().filter_map(|session| self.halts.details.get(session)?.permissions).collect()
    }

    fn look_at_rules(&mut self, session: String, begun: Begun) {
        let unheard = matches!(begun, Begun::Known) && self.guards.unheard.contains(&session);
        let begun = if unheard { Begun::Unheard } else { begun };
        let directory = self.sessions.get(&session).map(|info| info.directory.to_string());
        let changed = directory.and_then(|directory| self.guards.since.get(&directory).copied());
        let since = changed.max(self.guards.connected).unwrap_or_else(Instant::now);
        self.guards.flying.insert(session.clone());
        self.call(None, What::Guard { session, since, begun });
    }

    /// Asks whether the server holds in `directory` what is forbidden, unless it was asked already.
    fn ask_holds(&mut self, directory: String) {
        if self.holds_asked.insert(directory.clone()) {
            self.call(None, What::Holds { directory });
        }
    }

    /// The plugin for tasks said what becomes of requests that nobody answers, or didn't. It is asked again and again.
    fn attended(&mut self, told: Result<Value, WireError>) {
        match told {
            Ok(told) => self.overdue(&told),
            // It has none, or it still starts. Then nothing is denied.
            Err(error) if display::is_unavailable(&error) || error.status() == Some(404) => {
                self.told_overdue(Overdue::default())
            }
            // That the server is away is said already.
            Err(error) if error.status().is_none() => {}
            Err(error) => self.overdue_failed(plain(&error)),
        }
    }

    fn overdue(&mut self, told: &Value) {
        match serde_json::from_value::<Overdue>(told.clone()) {
            Ok(overdue) => self.told_overdue(overdue),
            Err(error) => self.overdue_failed(error.to_string()),
        }
    }

    /// Says it once, and not every time that it is asked.
    fn overdue_failed(&mut self, why: String) {
        if self.told.overdue_problem.as_ref() != Some(&why) {
            self.news.push(Update::Problem(format!(
                "It isn't known which requests were denied because nobody answered: {why}"
            )));
            self.told.overdue_problem = Some(why);
        }
    }

    fn told_overdue(&mut self, mut overdue: Overdue) {
        self.told.overdue_problem = None;
        // Each answer works the time out anew, and a second more or less is no news.
        for waits in &mut overdue.waits {
            let before = self.told.overdue.waits.iter().find(|before| before.id == waits.id);
            waits.until =
                before.map(|before| before.until).filter(|at| (at - waits.until).abs() < MOVED).unwrap_or(waits.until);
        }
        if self.told.overdue != overdue {
            self.told.overdue = overdue.clone();
            self.news.push(Update::Overdue(overdue));
        }
    }

    /// The message `id` goes back to the person.
    fn not_sent(&mut self, session: &str, id: String, why: Refusal) {
        let message = self.talks.get_mut(session).and_then(|talk| talk.give_back(&id));
        if let Some(UserMessage { text, files, .. }) = message {
            self.touch(session);
            self.news.push(Update::NotSent { session: session.to_owned(), message: id, text, files, why });
        }
    }

    /// An answer to what this adapter asked by itself.
    pub(crate) fn hear_call(&mut self, heard: Heard) {
        match heard {
            Heard::Update(update) => self.news.push(update),
            Heard::Terminals { session, look, terminals } => {
                let last = self.terminals_looks.entry(session.clone()).or_default();
                if look > *last {
                    *last = look;
                    let ids = terminals.iter().map(|terminal| terminal.id.clone()).collect();
                    self.terminals.insert(session.clone(), ids);
                    self.news.push(Update::Terminals { session, terminals });
                }
            }
            Heard::Background { look, commands } => {
                if look > self.background_look {
                    self.background_look = look;
                    self.news.push(Update::Background(commands));
                }
            }
            Heard::Incoming(message) => self.take(message),
            Heard::Loads { directory, loads: true } => *self.loading.entry(directory).or_default() += 1,
            Heard::Loads { directory, loads: false } => {
                let waiting = self.loading.get_mut(&directory).expect("it was said before that something waits");
                *waiting -= 1;
                if *waiting == 0 {
                    self.loading.remove(&directory);
                }
            }
            Heard::TakenBack { session, message, why } => {
                if let Some(talk) = self.talks.get_mut(&session) {
                    talk.forget(&message.id);
                    self.touch(&session);
                }
                if !self.returned.contains(&message.id) {
                    let UserMessage { id, text, files, .. } = message;
                    self.news.push(Update::NotSent { session, message: id, text, files, why });
                }
            }
            Heard::Answered { request, taken: Some(true) } => self.answered_from_here(&request, Ended::Here),
            // Somebody else was faster, or the connection broke while it was on its way.
            Heard::Answered { request, taken } if self.requests.settled(&request) => {
                self.answered_from_here(&request, if taken.is_none() { Ended::Unknown } else { Ended::Elsewhere });
            }
            Heard::Answered { request, .. } => {
                self.decided.retain(|decided| decided.request != request);
                if let Some(request) = self.requests.failed(&request) {
                    self.news.push(Update::Answering { request: request.id().to_owned(), sent: false });
                    // It may have been answered elsewhere in the meantime.
                    let (session, directory) = place(&request);
                    self.read_requests(session, directory);
                }
            }
            Heard::Answers { directory, answers: Answers::Agent(_) | Answers::NoFolder } => {
                self.looked_into.remove(&directory);
                self.nameless.remove(&directory);
            }
            Heard::Answers { directory, answers } => {
                self.nameless.insert(directory.clone(), answers);
                self.nameless_asked.insert(directory, Instant::now());
            }
            Heard::Picked { session } => _ = self.picked.insert(session),
            Heard::AnswersNow { directory, answers } => {
                let is_looked_into = self.looked_into.remove(&directory);
                let is_over = match (self.nameless.get(&directory), &answers) {
                    (None, Answers::Unreadable(_) | Answers::Unfit | Answers::Nobody(_)) if is_looked_into => false,
                    (None, _) | (_, Answers::NoFolder) => true,
                    // The last conversation still has no agent, and nobody else says so.
                    (Some(Answers::Unknown), _) | (_, Answers::Unknown) => return,
                    (_, answers) => matches!(answers, Answers::Agent(_)),
                };
                if is_over {
                    self.nameless.remove(&directory);
                } else {
                    self.nameless.insert(directory, answers);
                }
            }
            Heard::Settings(Looked { directory, unreadable, full }) => {
                if full {
                    self.ask_holds(directory.clone());
                }
                if unreadable.is_empty() {
                    self.unreadable.remove(&directory);
                } else {
                    self.unreadable.insert(directory, unreadable);
                }
            }
            Heard::Checkouts { project, main, found: Ok(Found { known, left }) } => {
                for directory in left {
                    let (project, main) = (project.clone(), main.clone());
                    self.call(None, What::Checkout { project, main, directory });
                }
                let told: Vec<String> = known.iter().map(|(directory, _)| directory.clone()).collect();
                self.checkouts.extend(known.into_iter().map(|(folder, is)| ((project.clone(), folder), is)));
                self.tell_those_in(&project, &told);
            }
            Heard::Checkouts { project, found: Err(error), .. } => {
                self.checkouts_unknown = Some(plain(&error));
                // Its own folder is true in any case, so it stands there, and nothing is out of sight.
                let open = self.checkouts_asked.iter().filter(|place| place.0 == project);
                let open: Vec<_> = open.filter(|place| !self.checkouts.contains_key(*place)).cloned().collect();
                let told: Vec<String> = open.iter().map(|(_, directory)| directory.clone()).collect();
                self.checkouts_failed.extend(open);
                self.tell_those_in(&project, &told);
            }
            Heard::Overdue(told) => self.overdue(&told),
            Heard::Attended(told) => {
                self.attended(told);
                self.call(None, What::Attend { after: ATTENDS });
            }
            Heard::AnsweredLate { request } => self.news.push(Update::Answering { request, sent: false }),
            Heard::Holds { directory, holds } => match holds {
                Some(true) => _ = self.open.remove(&directory),
                Some(false) => _ = self.open.insert(directory),
                None => _ = self.holds_asked.remove(&directory),
            },
            Heard::Guarded { session, problem } => {
                self.guards.flying.remove(&session);
                if self.guards.last.remove(&session) && problem.is_none() {
                    self.guards.unheard.remove(&session);
                }
                let lost = matches!(&problem, Some(Stopped::Wire(error)) if error.status().is_none());
                let is_unheard = self.guards.unheard.contains(&session);
                if problem.is_none() {
                    self.guards.failed.remove(&session);
                }
                // The next step tries it again, and that isn't said each time.
                let news = problem.filter(|_| !(lost && self.offline));
                if let Some(problem) = news.filter(|_| !is_unheard || self.guards.failed.insert(session.clone())) {
                    let title = self.sessions.get(&session).map(|info| info.title.to_string());
                    let title = title.filter(|title| !title.is_empty()).unwrap_or_else(|| "A conversation".into());
                    self.news.push(Update::Problem(problem.why_not_new(&title, self.runs.on(&session))));
                }
                self.guard_more();
            }
            Heard::NotSent { session, id, why } => self.not_sent(&session, id, why),
            Heard::Page { session, asked, messages: Messages { list, authors, about, kinds, older } } => {
                let mut again = false;
                if let Some(talk) = self.talks.get_mut(&session) {
                    talk.learn_authors(authors, about);
                    talk.learn_kinds(kinds);
                    again = talk.messages(list, older, asked);
                    self.touch(&session);
                }
                if self.opened.remove(&session) {
                    self.look_who_answers(&session);
                }
                self.page_landed(&session);
                if again {
                    self.reload(&session, false);
                }
            }
            Heard::Older { ticket, session, answer } => match answer {
                Ok(messages) => self.take_older(session, messages),
                Err(error) => self.refuse(ticket, calls::refusal(&error)),
            },
            Heard::Requeued { session, touched } => {
                if let Some(talk) = self.talks.get_mut(&session) {
                    talk.changed(touched);
                    self.read_queue(&session);
                }
            }
            Heard::Queue { session, asked, waiting } => match (self.talks.get_mut(&session), waiting) {
                (Some(talk), Ok(waiting)) => {
                    for message in talk.waits(waiting, asked) {
                        self.call(None, What::Lost { session: session.clone(), message });
                    }
                }
                // One that is gone or closed has none, and a lost connection asks again.
                (None, _) | (_, Err(_)) => {}
            },
            Heard::Lost { session, message: UserMessage { id, text, files, .. }, why } => {
                self.returned.insert(id.clone());
                self.news.push(Update::NotSent { session, message: id, text, files, why });
            }
            Heard::Context { session, context } => {
                if let Ok(context) = context
                    && self.talks.contains_key(&session)
                    && self.told.contexts.insert(session.clone(), context) != Some(context)
                {
                    self.news.push(Update::Context { session: session.clone(), context });
                }
                if self.contexts.land(&session) {
                    self.read_context(&session);
                }
            }
            Heard::Details { session, look, details } => self.learn_details(&session, details, look),
            Heard::AllSessions { epoch, sessions: Ok(sessions) } => {
                let failed_before = self.unlisted.contains_key(&List::Conversations);
                self.take_sessions(sessions, epoch);
                if failed_before {
                    // The details of the older ones didn't load either.
                    self.call(None, What::AllDetails { asked: self.sessions.now() });
                }
            }
            // It is asked for again, from the start.
            Heard::AllSessions { sessions: Err(error), .. } => {
                let why = format!("The older conversations didn't load: {}", plain(&error));
                self.unlisted.insert(List::Conversations, why);
                self.list_landed(List::Conversations);
            }
            Heard::AllDetails { asked, look, sessions: Ok(rows) } => self.learn_all(&rows, asked, look),
            Heard::AllDetails { sessions: Err(error), .. } => {
                let why = format!("Which conversations were cut off isn't known: {}", plain(&error));
                self.news.push(Update::Problem(why));
            }
            Heard::Approval { id, rest } => {
                self.rests_asked.remove(&id);
                // Nothing came: what the event said still counts.
                if rest != Rest::default() || !self.rests.contains_key(&id) {
                    self.rests.insert(id, rest);
                }
            }
            Heard::Unread { left } => self.learn_unread(left),
            Heard::Failure { session, provider, failure } => self.learn_failure(&session, provider, failure),
            Heard::Resumed { session } => self.resumed(&session),
            Heard::WentOn { session, id, failed, asked_for } => self.went_on(&session, &id, failed, asked_for),
        }
    }

    fn take_older(&mut self, session: String, messages: Messages) {
        if !self.talks.contains_key(&session) {
            return;
        }
        // What is new so far comes first: what the window has must fit what stands behind the older ones.
        let touched = self.touched.remove(&session).unwrap_or_else(|| Touched::Some(HashSet::new()));
        self.tell_messages(session.clone(), &touched);
        let parent = self.parent(&session);
        let talk = self.talks.get_mut(&session).expect("found above");
        talk.learn_authors(messages.authors, messages.about);
        talk.learn_kinds(messages.kinds);
        let new = talk.earlier(messages.list, messages.older);
        let messages: Vec<Message> = new.iter().map(|message| talk.told(message, parent.as_deref())).collect();
        let older = talk.older.is_some();
        if let Some(told) = self.told.talks.get_mut(&session) {
            told.splice(0..0, messages.iter().cloned());
        }
        self.news.push(Update::Older { session, messages, older });
    }

    /// The session that `session` reports to.
    fn parent(&self, session: &str) -> Option<String> {
        self.sessions.get(session)?.parent.as_deref().map(str::to_owned)
    }

    fn file_changed(&mut self, file: &str) {
        let is = |(directory, path): &&(String, String)| {
            file == path
                || file.strip_prefix(directory.as_str()).is_some_and(|rest| rest.trim_start_matches('/') == path)
        };
        let changed: Vec<_> = self.watched.keys().filter(is).cloned().collect();
        self.news.extend(changed.into_iter().map(|(directory, path)| Update::FileChanged { directory, path }));
        let old = |since: &Instant| since.elapsed() >= WATCH_AGAIN;
        let again: Vec<_> = self.watched.iter().filter(|(_, since)| old(since)).map(|(file, _)| file.clone()).collect();
        again.iter().for_each(|file| {
            self.watched.insert(file.clone(), Instant::now());
        });
        self.watch(again);
    }

    fn sent(&mut self, session: String, message: String) {
        if self.talks.get_mut(&session).is_some_and(|talk| talk.sent(&message, &mut self.runs)) {
            self.news.push(Update::Sent { session, message });
        }
    }

    fn stream(&mut self, session: &str, reply: &str, message: Incoming) {
        let Some(talk) = self.talks.get_mut(session) else { return };
        let again = talk.stream(message, now());
        if let Touched::Some(messages) =
            self.touched.entry(session.to_owned()).or_insert_with(|| Touched::Some(HashSet::new()))
        {
            messages.insert(reply.to_owned());
        }
        if again {
            self.reload(session, false);
        }
    }

    fn take_requests(
        &mut self,
        session: String,
        directory: String,
        epoch: u64,
        permissions: Result<Vec<Pending>, WireError>,
        forms: Result<Vec<Pending>, WireError>,
    ) {
        let mut failed = None;
        for (list, forms) in [(permissions, false), (forms, true)] {
            let list = match list {
                Ok(list) => list,
                // Its requests went with it.
                Err(e) if e.is_session_not_found() => Vec::new(),
                Err(e) => {
                    failed = Some(e);
                    continue;
                }
            };
            self.requests.listed(&session, Some(&directory), forms, epoch, list);
        }
        let place = (session, directory);
        self.asking.remove(&place);
        self.settle_waits();
        if let Some(error) = failed {
            self.unread.insert(place);
            self.read_problem = Some(format!("An approval or a question may be missing here: {}", plain(&error)));
        } else {
            self.unread.remove(&place);
            if self.unread.is_empty() {
                self.read_problem = None;
            }
        }
    }

    fn settle_waits(&mut self) {
        self.waits_known |= self.asking.is_empty() && self.read.contains(&List::Running);
    }

    fn listed(&mut self, list: List) {
        self.read.insert(list);
        self.unlisted.remove(&list);
        self.list_landed(list);
    }

    fn list_landed(&mut self, list: List) {
        if self.lists.land(&list) {
            self.read_list(list);
        }
    }

    /// Asks who would answer in the folder of `session`, when it is a conversation of the person that has no agent.
    fn look_who_answers(&mut self, session: &str) {
        let Some(info) = self.sessions.get(session) else { return };
        let is_under = self.halts.details.get(session).is_some_and(|details| details.under.is_some());
        let directory = info.directory.to_string();
        let is_nameless = info.agent.is_empty() && info.parent.is_none() && !is_under;
        if is_nameless && !self.nameless.contains_key(&directory) {
            self.looked_into.insert(directory.clone());
            self.call(None, What::WhoAnswers { directory });
        }
    }

    fn page_landed(&mut self, session: &str) {
        if self.pages.land(&session.to_owned()) {
            self.reload(session, false);
        }
    }

    fn not_listed(&mut self, list: List, error: &WireError) {
        let what = match list {
            List::Projects => "The projects didn't load",
            List::Conversations => "The conversations didn't load",
            List::Running => "What runs and what needs you may be out of date",
        };
        self.unlisted.insert(list, format!("{what}: {}", plain(error)));
        self.list_landed(list);
    }

    /// The server refused something, or didn't answer.
    fn failed(&mut self, error: &WireError) {
        let path = error.path.split('?').next().expect("a split has a first part");
        if error.method == "GET" {
            let list = match path {
                "/api/project" => Some(List::Projects),
                "/api/session" => Some(List::Conversations),
                _ => None,
            };
            if let Some(list) = list {
                return self.not_listed(list, error);
            }
            let session = path.strip_prefix("/api/session/").and_then(|rest| rest.strip_suffix("/message"));
            if let Some(session) = session {
                if let Some(talk) = self.talks.get_mut(session) {
                    let why = format!("The messages didn't load: {}", plain(error));
                    talk.failed(why.clone());
                    self.told.failed.insert(session.to_owned());
                    self.news.push(Update::MessagesFailed { session: session.to_owned(), why });
                }
                self.page_landed(session);
                if error.is_session_not_found() {
                    self.refresh(session);
                }
                return;
            }
        }
        self.news.push(Update::Problem(plain(error)));
    }

    pub(crate) fn take_event(&mut self, ty: &str, data: &Value) {
        match ty {
            "permission.asked" => {
                let id = data["id"].as_str().unwrap_or_default().to_owned();
                let whole = approvals::at_once(data);
                let again = self.rests_asked.contains_key(&id) || self.rests.contains_key(&id);
                if whole.is_none() && !again && self.link.is_some() {
                    let session = data["sessionID"].as_str().unwrap_or_default().to_owned();
                    self.ask_for_rest(session, id.clone(), true);
                }
                if !again {
                    self.rests.insert(id, whole.unwrap_or_else(|| approvals::said(data)));
                }
                self.asked(parse_permission(data));
            }
            "form.created" => self.asked(parse_form(data)),
            "permission.replied" => {
                let request = data["requestID"].as_str().unwrap_or_default();
                if !self.decided_too(request, data["reply"].as_str().unwrap_or_default()) {
                    self.ended_by_event(request, Ended::Elsewhere);
                }
            }
            "form.replied" => self.ended_by_event(data["id"].as_str().unwrap_or_default(), Ended::Elsewhere),
            "form.cancelled" => self.ended_by_event(data["id"].as_str().unwrap_or_default(), Ended::Unanswered),
            // A server that just started answers with empty lists first, then says so when they fill up.
            "agent.updated"
            | "config.updated"
            | "integration.updated"
            | "model.updated"
            | "provider.updated"
            | "command.updated"
            | "skill.updated" => {
                if matches!(ty, "agent.updated" | "config.updated") && self.link.is_some() {
                    self.guard_all(data["eventLocation"]["directory"].as_str());
                }
                if ty == "integration.updated" {
                    self.news.push(Update::AccountsChanged);
                }
                self.readers.iter().for_each(|(directory, reader)| reader.request(&self.server, directory));
            }
            "credential.updated" | "credential.switched" => self.news.push(Update::AccountsChanged),
            "project.updated" => self.read_list(List::Projects),
            display::OVERDUE => self.overdue(data),
            display::CHANGED => {
                let session = data["session"].as_str().unwrap_or_default().to_owned();
                self.news.push(Update::Display { ticket: None, session, answer: Ok(data["canvas"].clone()) });
            }
            "filesystem.changed" => self.file_changed(data["file"].as_str().unwrap_or_default()),
            // It has the whole command, but not in what order it came with an answer that is on its way.
            "experimental.job.updated" => self.call(None, What::File(files::What::Background)),
            "plugin.updated" => {
                self.holds_asked.clear();
                let again: Vec<String> = self.open.iter().cloned().collect();
                again.into_iter().for_each(|directory| self.ask_holds(directory));
                self.news.push(Update::PluginsChanged);
            }
            _ => {
                if let Some(session) = data["sessionID"].as_str() {
                    self.take_session_event(session, ty, data);
                }
            }
        }
    }

    fn take_session_event(&mut self, session: &str, ty: &str, data: &Value) {
        if let ("session.inbox.cancelled" | "session.inbox.delivered", Some(message)) = (ty, data["inboxID"].as_str()) {
            self.is_out(session, message);
        }
        match ty {
            "session.inbox.enqueued" | "session.inbox.cancelled" | "session.inbox.delivery.changed" => {
                if let (Some(talk), Some(id), "session.inbox.enqueued") =
                    (self.talks.get_mut(session), data["inboxID"].as_str(), ty)
                {
                    talk.arrived(id, &mut self.runs);
                }
                self.read_queue(session);
            }
            // A message reached the session. It may have been written in another app.
            "session.inbox.delivered" => self.reload(session, false),
            "session.execution.started" => {
                self.runs.changed(session, true);
                self.ending.remove(session);
                self.sort_out(None);
            }
            // The server is going away. It says what still runs when it's back.
            "session.execution.interrupted" if data["reason"] == "shutdown" => {}
            "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted" => {
                self.runs.changed(session, false);
                if let Some(talk) = self.talks.get_mut(session) {
                    talk.rests();
                    self.read_queue(session);
                }
                self.ends(session);
                // The server drops the approvals of a run that was stopped without an event for each.
                if self.requests.iter().any(|r| r.session() == session) {
                    self.read_requests(session.to_owned(), String::new());
                }
            }
            "session.created"
            | "session.forked"
            | "session.renamed"
            | "session.archived"
            | "session.unarchived"
            | "session.viewed"
            | "session.moved"
            | "session.revert.staged"
            | "session.revert.cleared"
            | "session.revert.committed"
            | "session.agent.selected"
            | "session.model.selected" => self.refresh(session),
            "session.deleted" => {
                // Its details can still be on their way.
                self.gone(session, self.sessions.get(session).is_some() || self.talks.contains_key(session));
                if self.looked_up.contains_key(session) {
                    self.changed_since.insert(session.to_owned());
                }
            }
            _ => {}
        }
        // The rules of an agent aren't those of another, and a thread gets the rules of who started it.
        if ty == "session.agent.selected" || (ty == "session.created" && data["parentID"].is_string()) {
            let begun = if ty == "session.created" { Begun::Now(data.clone()) } else { Begun::Known };
            self.guard_now(session.to_owned(), begun);
        } else if ty == "session.created"
            && let Some(mode) = permissions::inherited(data, &self.modes_at_work())
        {
            // An agent made it with OpenCode's tool for that, which hands on its rules and nothing else.
            self.guard_now(session.to_owned(), Begun::Now(permissions::adopted(data, mode)));
        } else if ty == "session.created" && permissions::looks_inherited(data).is_some() {
            self.guards.unheard.insert(session.to_owned());
        }
        if ty == "session.created" && data["metadata"].is_object() {
            self.call(None, What::Details { session: session.to_owned() });
        }
        self.halts_event(session, ty, data);
        self.moves_default(session, ty, data);
        if matches!(ty, "session.step.ended" | "session.compaction.ended" | "session.revert.committed") {
            self.read_context(session);
        }
        if let Some(talk) = self.talks.get_mut(session) {
            let again = talk.event(ty, data, now());
            self.touch(session);
            if again {
                self.reload(session, false);
            }
        }
    }

    fn forget_talk(&mut self, session: &str) {
        self.opened.remove(session);
        self.talks.remove(session);
        self.told.talks.remove(session);
        self.told.failed.remove(session);
        self.told.queues.remove(session);
        self.told.contexts.remove(session);
        self.touched.remove(session);
    }

    /// The server has no `session` any more, or never had: `was_there` says which.
    fn gone(&mut self, session: &str, was_there: bool) {
        self.sessions.left(session);
        self.guards.unheard.remove(session);
        self.find_places_under(&HashSet::from([session.to_owned()]));
        if was_there {
            if self.requests.iter().any(|r| r.session() == session) {
                self.read_requests(session.to_owned(), String::new());
            }
            // Before the news that it is gone, because nobody has a place for them after that.
            for (message, is_sure) in self.talks.get_mut(session).map(Talk::never_read).unwrap_or_default() {
                let UserMessage { id, text, files, .. } = message;
                self.returned.insert(id.clone());
                let why = if is_sure {
                    Refusal::Failed("The conversation was deleted before the agent read it.".into())
                } else {
                    Refusal::Unsure("the conversation was deleted, and the agent may have read it before".into())
                };
                self.news.push(Update::NotSent { session: session.to_owned(), message: id, text, files, why });
            }
            self.forget_talk(session);
        }
        self.news.push(Update::Gone(session.to_owned()));
    }

    fn asked(&mut self, request: Option<Pending>) {
        let Some(request) = request else {
            let words = "An agent asked for something that this app can't show, and waits. Stop the agent and tell it what to do instead.";
            return self.news.push(Update::Problem(words.into()));
        };
        let session = request.session().to_owned();
        self.requests.arrived(request);
        if session != GLOBAL {
            self.sort_out(Some(&session));
        }
    }

    fn answered(&mut self, id: &str, how: Ended) {
        self.ended.insert(id.to_owned(), how);
        self.requests.answered(id);
    }

    /// The server says that `request` is over. When an answer from here is on its way, only the server's word for that
    /// answer says whose it was.
    fn ended_by_event(&mut self, request: &str, how: Ended) {
        if !self.requests.settle(request) {
            self.answered(request, how);
        }
    }

    /// Whether `request`, which ended with `reply`, was decided by an answer from here to another one: a refusal counts for
    /// those of the same session, and "always" for all that it allows. The server tells the answered one first and the
    /// others right after it, so only what waited at that moment can belong to it.
    fn decided_too(&mut self, request: &str, reply: &str) -> bool {
        if let Some(decided) = self.decided.iter_mut().find(|decided| decided.request == request) {
            if decided.decision == reply {
                let (session, all) = (&decided.session, reply == "always");
                let waiting = self.requests.iter().filter(|other| all || other.session() == session);
                decided.others = waiting.map(|other| other.id().to_owned()).filter(|id| id != request).collect();
                decided.at = Instant::now();
            }
            return false;
        }
        let decided = self.decided.iter_mut().find(|decided| {
            decided.decision == reply && decided.others.contains(request) && decided.at.elapsed() < DECIDES
        });
        let Some(decided) = decided else { return false };
        // The person can have answered this one too, and then the word for that answer says how it ended.
        if self.requests.settle(request) {
            return true;
        }
        match decided.how {
            Some(how) => self.answered(request, how),
            None => {
                // Whose answer the first one got isn't known yet.
                self.requests.send(request);
                self.requests.settle(request);
                decided.followed.push(request.to_owned());
            }
        }
        true
    }

    /// The server's word for an answer from here to `request`, and with it for those that it decided too.
    fn answered_from_here(&mut self, request: &str, how: Ended) {
        self.answered(request, how);
        if let Some(decided) = self.decided.iter_mut().find(|decided| decided.request == request) {
            decided.how = Some(how);
            std::mem::take(&mut decided.followed).iter().for_each(|other| self.answered(other, how));
        }
    }

    pub(crate) fn take_info(&mut self, info: SessionInfo) {
        self.take_infos(vec![info]);
    }

    /// Takes in several at once. There can be thousands, so nothing here looks at all sessions for each of them.
    fn take_infos(&mut self, infos: Vec<SessionInfo>) {
        let (mut named, mut new) = (Vec::new(), HashSet::new());
        // OpenCode's client makes one of an answer that has no session in it. The question stays open and is asked again.
        for info in infos.into_iter().filter(|info| !info.id.is_empty()) {
            let id = info.id.to_string();
            if self.sessions.get(&id).is_none() {
                new.insert(id.clone());
            }
            if let Some(talk) = self.talks.get_mut(&id) {
                // It can be moved to another folder, and files that go with a message are named from there.
                talk.directory = info.directory.to_string();
            }
            self.sessions.arrived(info);
            named.push(id);
        }
        named.iter().for_each(|session| self.find_place(session));
        named.iter().for_each(|session| self.tell_session(session));
        if !new.is_empty() {
            self.find_places_under(&new);
        }
        named.iter().for_each(|session| self.found(session));
        self.sort_out(None);
    }

    /// Finds out where `session` is shown: under the one that started it, or else under the one that its metadata names. That
    /// one has to be there, in the same project, and not below `session` itself.
    fn find_place(&mut self, session: &str) {
        let Some(info) = self.sessions.get(session) else { return };
        let parent = info.parent.as_deref().map(str::to_owned).or_else(|| {
            let under = self.halts.details.get(session)?.under.as_deref()?;
            // The user's copy of such a session is one of its own.
            let fits = |there: &SessionInfo| there.project == info.project && info.fork_source().is_none();
            let fits = self.sessions.get(under).is_some_and(fits) && !self.family.descends(under, session);
            fits.then(|| under.to_owned())
        });
        self.family.learn(session, parent.as_deref());
        if info.parent.is_none() {
            return;
        }
        // Who really started it can close a circle with what the metadata of others says. Then that gives way.
        let (mut above, mut seen) = (parent, HashSet::new());
        while let Some(id) = above.filter(|id| seen.insert(id.clone())) {
            above = self.family.parent(&id).map(str::to_owned);
            let placed = above.is_some() && self.sessions.get(&id).is_some_and(|info| info.parent.is_none());
            if placed && self.family.descends(&id, session) {
                self.family.learn(&id, None);
                self.tell_session(&id);
            }
        }
    }

    /// The `parents` came or went, so those that want to be shown under them are placed anew.
    fn find_places_under(&mut self, parents: &HashSet<String>) {
        let wants = |info: &&SessionInfo| {
            let details = self.halts.details.get(&*info.id);
            let under = details.and_then(|details| details.under.as_ref());
            info.parent.is_none() && under.is_some_and(|under| parents.contains(under))
        };
        let ids: Vec<String> = self.sessions.iter().filter(wants).map(|info| info.id.to_string()).collect();
        for id in ids {
            self.find_place(&id);
            self.tell_session(&id);
        }
    }

    // What is news

    fn tell_session(&mut self, session: &str) {
        if let Some(info) = self.sessions.get(session) {
            let viewed = self.viewed.get(session).copied();
            let mut told = translate::session(info, viewed);
            told.permissions = self.halts.details.get(session).and_then(|details| details.permissions);
            told.halted = self.halted(info);
            told.no_network = self.halts.no_network.contains(session);
            told.parent = self.family.parent(session).map(str::to_owned);
            told.checkout = self.checkout(info);
            self.checkouts_stale = true;
            // What the server says is from the run before this one, which never ended.
            if self.left_at(info).is_some() {
                told.outcome = None;
            }
            self.news.push(Update::Session(Box::new(told)));
        }
    }

    /// Asks in which checkouts the conversations are that work outside the folder that the server has for their project. A
    /// thread belongs where its conversation does, so its own folder doesn't matter.
    fn ask_checkouts(&mut self) {
        if self.offline || self.link.is_none() || !std::mem::take(&mut self.checkouts_stale) {
            return;
        }
        let mut all: Vec<&SessionInfo> =
            self.sessions.iter().filter(|info| self.family.parent(&info.id).is_none()).collect();
        // Somebody wants to go to the newest ones first.
        all.sort_by_key(|info| (std::cmp::Reverse(info.idle.get().max(Some(info.created))), info.id.clone()));
        let mut new: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for info in all {
            let place = (info.project.to_string(), info.directory.to_string());
            let elsewhere = self.projects.get(&place.0).is_some_and(|main| *main != place.1);
            if elsewhere && self.checkouts_asked.insert(place.clone()) {
                new.entry(place.0).or_default().push(place.1);
            }
        }
        for (project, directories) in new {
            let main = self.projects[&project].clone();
            self.call(None, What::Checkouts { project, main, directories });
        }
    }

    /// The checkout that the conversation `info` works in, as far as the server said it.
    fn checkout(&self, info: &SessionInfo) -> Checkout {
        let main = self.projects.get(&*info.project).filter(|_| self.family.parent(&info.id).is_none());
        if main.is_none_or(|main| *main == *info.directory) {
            return Checkout::Own;
        }
        let place = (info.project.to_string(), info.directory.to_string());
        match self.checkouts.get(&place) {
            Some(checkout) => checkout.clone(),
            None if self.checkouts_failed.contains(&place) => Checkout::In(place.1),
            None => Checkout::Unknown,
        }
    }

    fn tell_those_in(&mut self, project: &str, directories: &[String]) {
        let there = |info: &&SessionInfo| {
            *info.project == *project && directories.iter().any(|directory| *directory == *info.directory)
        };
        let ids: Vec<String> = self.sessions.iter().filter(there).map(|info| info.id.to_string()).collect();
        ids.iter().for_each(|session| self.tell_session(session));
    }

    fn touch(&mut self, session: &str) {
        self.touched.insert(session.to_owned(), Touched::All);
    }

    /// Adds to the news what changed since the last time, for all that isn't told where it happens.
    fn tell(&mut self) {
        self.ask_checkouts();
        let queues = self.talks.iter().map(|(session, talk)| (session.clone(), talk.queue(&self.runs)));
        for (session, waiting) in queues.collect::<Vec<_>>() {
            if self.told.queues.get(&session).map_or(&[][..], Vec::as_slice) != waiting {
                self.told.queues.insert(session.clone(), waiting.clone());
                self.touch(&session);
                self.news.push(Update::Queue { session, waiting });
            }
        }
        for (session, touched) in std::mem::take(&mut self.touched) {
            self.tell_messages(session, &touched);
        }
        let works: HashSet<String> = self.runs.iter().map(str::to_owned).collect();
        let expected = self.talks.values().filter(|talk| talk.busy(&self.runs)).map(|talk| talk.id.clone());
        let ending = self.ending.intersection(&self.told.works).cloned();
        let works: HashSet<String> = works.into_iter().chain(expected).chain(ending).collect();
        let changed: Vec<String> = works.symmetric_difference(&self.told.works).cloned().collect();
        self.news.extend(changed.into_iter().map(|session| Update::Works { works: works.contains(&session), session }));
        self.told.works = works;

        self.ask_for_rests();
        let known = self.requests.iter().filter(|request| !self.lacks_rest(request));
        let requests: Vec<String> = known.map(|request| request.id().to_owned()).collect();
        let answered = self.told.requests.iter().filter(|id| !requests.contains(id)).cloned();
        for request in answered {
            let unheard = if self.missed.contains(&request) { Ended::Unknown } else { Ended::Unanswered };
            let how = self.ended.get(&request).copied().unwrap_or(unheard);
            self.news.push(Update::Ended { request: request.clone(), how });
            self.news.push(Update::Answered(request));
        }
        self.ended.clear();
        self.missed.retain(|id| self.requests.waits(id));
        let new = self.requests.iter().filter(|request| requests.iter().any(|id| id == request.id()));
        for request in new {
            // What is known of it now. It's told again when more is known.
            let rest = self.rests.get(request.id()).cloned().unwrap_or_default();
            if self.told.rests.get(request.id()) != Some(&rest) {
                self.news.push(Update::Asked(translate::request(request, &rest)));
                self.told.rests.insert(request.id().to_owned(), rest);
            }
        }
        self.rests.retain(|id, _| self.requests.waits(id));
        self.rests_asked.retain(|id, _| self.requests.waits(id));
        self.told.rests.retain(|id, _| self.requests.waits(id));
        self.told.requests = requests;

        let late = self.threads_late.iter().map(|root| (root.clone(), ThreadsNote::Late));
        let loading = self.threads_asked.keys().map(|root| (root.clone(), ThreadsNote::Loading));
        // One that is late is on its way again, and stays late until it arrives.
        let threads: HashMap<String, ThreadsNote> = loading.chain(late).collect();
        let settled = self.told.threads.keys().filter(|root| !threads.contains_key(*root));
        self.news.extend(settled.map(|root| Update::Threads { session: root.clone(), note: None }));
        let new = threads.iter().filter(|(root, note)| self.told.threads.get(*root) != Some(note));
        self.news.extend(new.map(|(root, note)| Update::Threads { session: root.clone(), note: Some(*note) }));
        self.told.threads = threads;

        let known: BTreeSet<&String> = self.nameless.keys().chain(self.told.unanswered.keys()).collect();
        let now = |directory: &String| {
            let why = self.nameless.get(directory)?;
            let except = self.picked.iter().cloned().collect();
            Some(Unanswered { why: unanswered(directory, why), begun: *why == Answers::Unknown, except })
        };
        let now: Vec<_> = known.into_iter().map(|directory| (directory.clone(), now(directory))).collect();
        for (directory, unanswered) in now {
            if self.told.unanswered.get(&directory) != unanswered.as_ref() {
                match unanswered.clone() {
                    Some(now) => _ = self.told.unanswered.insert(directory.clone(), now),
                    None => _ = self.told.unanswered.remove(&directory),
                }
                self.news.push(Update::Unanswered { directory, unanswered });
            }
        }

        let mut unlisted: Vec<_> = self.unlisted.iter().collect();
        unlisted.sort_unstable();
        let trouble: Vec<String> =
            self.read_problem.iter().chain(unlisted.into_iter().map(|(_, why)| why)).cloned().collect();
        let unknown = self.checkouts_unknown.as_ref().map(|why| {
            format!(
                "Some conversations stand under the folder that they work in and not under their project. Which project that is couldn't be read: {why}"
            )
        });
        let unreadable: BTreeSet<&String> = self.unreadable.values().flatten().collect();
        let unreadable = unreadable.into_iter().map(|file| {
            format!("{file} can't be read. What was forbidden before stays forbidden, and nothing gets full access.")
        });
        let full = |id: &str| {
            self.halts.details.get(id).is_some_and(|details| details.permissions == Some(PermissionMode::FullAccess))
        };
        let mut loading: Vec<&String> = self.loading.keys().collect();
        loading.sort_unstable();
        let loading = loading.into_iter().map(|directory| {
            format!("The agents are still starting in {directory}. What you send there waits until they are ready.")
        });
        let open = self
            .sessions
            .iter()
            .any(|info| self.open.contains(&*info.directory) && !info.is_archived() && full(&info.id));
        let trouble: Vec<String> = trouble
            .into_iter()
            .chain(unknown)
            .chain(loading)
            .chain(unreadable)
            .chain(open.then(|| OPEN.to_owned()))
            .collect();
        if trouble != self.told.trouble {
            self.told.trouble = trouble.clone();
            self.news.push(Update::Trouble(trouble));
        }
        let waits = if self.offline || self.unlisted.contains_key(&List::Running) || !self.unread.is_empty() {
            Waits::Unsure
        } else if self.waits_known {
            Waits::Known
        } else {
            Waits::Unknown
        };
        if waits != self.told.waits {
            self.told.waits = waits;
            self.news.push(Update::Waits(waits));
        }
    }

    /// Whether `request` is an approval that isn't known whole yet.
    /// Whether an approval waits to be told until the call that asks is read.
    fn lacks_rest(&self, request: &Pending) -> bool {
        let asked = || self.rests_asked.get(request.id());
        matches!(request, Pending::Permission { .. })
            && if self.rests.contains_key(request.id()) {
                // What the event said isn't all, as long as the call is on its way.
                asked().is_some_and(|asked| asked.elapsed() < WHOLE)
            } else {
                asked().is_none_or(|asked| asked.elapsed() < WHOLE)
            }
    }

    fn ask_for_rests(&mut self) {
        let is_new = |request: &&Pending| {
            let id = request.id();
            matches!(request, Pending::Permission { .. })
                && !self.rests_asked.contains_key(id)
                && !self.rests.contains_key(id)
        };
        let new = self.requests.iter().filter(is_new);
        let new: Vec<_> = new.map(|request| (request.session().to_owned(), request.id().to_owned())).collect();
        for (session, id) in new {
            if self.link.is_some() {
                self.ask_for_rest(session, id, false);
            }
        }
    }

    /// Asks for what the approval `id` is about. When its time is up, it is told with what is known by then.
    /// `is_new`: the agent asks this moment.
    fn ask_for_rest(&mut self, session: String, id: String, is_new: bool) {
        self.rests_asked.insert(id.clone(), Instant::now());
        self.call(None, What::Approval { session, id, is_new });
        let waker = self.link().waker.clone();
        let rung = Box::pin(async move { waker() });
        spawn_boxed_after("whole-approval", WHOLE, rung).expect("no timer thread");
    }

    fn tell_messages(&mut self, session: String, touched: &Touched) {
        let parent = self.parent(&session);
        let Some(talk) = self.talks.get(&session).filter(|talk| talk.loaded) else { return };
        let Some(told) = self.told.talks.get_mut(&session) else {
            return self.tell_all_messages(session);
        };
        // They load again. The window has to hear it, also when they are the same as before.
        if talk.load_problem.is_none() && self.told.failed.contains(&session) {
            return self.tell_all_messages(session);
        }
        let visible = visible(talk, self.told.queues.get(&session));
        if !begins_with(&visible, told) {
            let now: HashSet<&str> = visible.iter().map(|message| message.id()).collect();
            told.retain(|message| {
                work::did("compared");
                let kept = now.contains(message.id());
                if !kept {
                    let (session, message) = (session.clone(), message.id().to_owned());
                    self.news.push(Update::MessageGone { session, message });
                }
                kept
            });
            if !begins_with(&visible, told) {
                // Something came in between.
                return self.tell_all_messages(session);
            }
        }
        for (at, message) in visible.into_iter().enumerate() {
            let same = at < told.len() && matches!(touched, Touched::Some(ids) if !ids.contains(message.id()));
            if same {
                continue;
            }
            let message = talk.told(message, parent.as_deref());
            match told.get_mut(at) {
                Some(before) => {
                    self.news.extend(difference(&session, before, &message));
                    *before = message;
                }
                None => {
                    let whole = Box::new(message.clone());
                    self.news.push(Update::Message { session: session.clone(), message: whole });
                    told.push(message);
                }
            }
        }
    }

    fn tell_all_messages(&mut self, session: String) {
        let talk = &self.talks[&session];
        let parent = self.parent(&session);
        let messages = visible(talk, self.told.queues.get(&session)).into_iter();
        let messages = messages.map(|message| talk.told(message, parent.as_deref()));
        let messages: Vec<Message> = messages.collect();
        let older = talk.older.is_some();
        self.told.failed.remove(&session);
        self.told.talks.insert(session.clone(), messages.clone());
        self.news.push(Update::Messages { session, messages, older });
    }
}

/// The messages of `talk` without those that wait for the agent: they stand in the queue.
fn visible<'a>(talk: &'a Talk, waiting: Option<&Vec<Waiting>>) -> Vec<&'a theirs::Message> {
    let waits =
        |message: &theirs::Message| waiting.into_iter().flatten().any(|waiting| waiting.message.id == message.id());
    talk.talk.messages.iter().filter(|message| !waits(message)).collect()
}

/// Whether the window knows the first ones of `now`, in the same order and nothing else. It is asked for each piece of text
/// that an agent writes, so it looks at each message once and copies nothing.
fn begins_with(now: &[&theirs::Message], told: &[Message]) -> bool {
    let same = |(told, now): (&Message, &&theirs::Message)| {
        work::did("compared");
        told.id() == now.id()
    };
    told.len() <= now.len() && told.iter().zip(now).all(same)
}

/// The smallest updates that make `now` out of `before`.
fn difference(session: &str, before: &Message, now: &Message) -> Vec<Update> {
    if before == now {
        return Vec::new();
    }
    let whole = || vec![Update::Message { session: session.to_owned(), message: Box::new(now.clone()) }];
    let (Message::Reply(old), Message::Reply(new)) = (before, now) else { return whole() };
    let apart_from_parts = types::Reply { parts: old.parts.clone(), ..(**new).clone() };
    if apart_from_parts != **old || new.parts.len() < old.parts.len() {
        return whole();
    }
    let (session, message) = (|| session.to_owned(), || new.id.clone());
    let changed = new.parts.iter().enumerate().filter(|(at, part)| old.parts.get(*at) != Some(*part));
    let updates = changed.map(|(at, part)| match grown(old.parts.get(at), part) {
        Some(text) => Update::Text { session: session(), message: message(), part: at, text: text.to_owned() },
        None => Update::Part { session: session(), message: message(), part: at, content: Box::new(part.clone()) },
    });
    updates.collect()
}

/// What was added to a text, when nothing else changed about it.
fn grown<'a>(old: Option<&Part>, new: &'a Part) -> Option<&'a str> {
    match (old?, new) {
        (Part::Text { text: old }, Part::Text { text: new }) => new.strip_prefix(old.as_str()),
        (
            Part::Reasoning { text: old, started: before, completed: open },
            Part::Reasoning { text: new, started, completed },
        ) if before == started && open == completed => new.strip_prefix(old.as_str()),
        _ => None,
    }
}

mod halts;
#[cfg(test)]
mod tests;
