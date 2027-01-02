//! Tests play the server with this: they say what comes in, and see what is asked of it. Nothing goes over a network.

pub mod live;
mod own;

use std::ops::ControlFlow;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use opencode_kit::async_task::async_queue;
pub use opencode_kit::client::{DeltaKind, Incoming, SESSION_INDEX_PATH, StreamDelta};
use opencode_kit::client::{Request as Read, Server};
pub use opencode_kit::model::{OptTimestamp, SessionInfo, SessionOutcome, parse_project, parse_session};
pub use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::{Value, json};
use types::Ticket;
use types::agents::Place;

use crate::Opencode;
use crate::calls::{Call, Heard, What};
use crate::checkouts::Found;
use crate::display::Question;
use crate::engine::{LOOKUP, Link};
use crate::files;
pub use crate::requests::GLOBAL;

/// What marks the end of a queue. The app itself asks for none of these.
const END: &str = "end";

/// What was asked of the server.
pub struct Asked(Receiver<String>);

/// An adapter that is connected to nothing but the test.
pub fn opencode() -> (Opencode, Asked) {
    opencode_at(Server::new("http://127.0.0.1:9"))
}

/// The same, but what it reads without the test in between, such as the lists of a folder, it reads from `server`.
pub fn opencode_at(server: Server) -> (Opencode, Asked) {
    let mut opencode = Opencode::new(server);
    let (sender, asked) = channel();
    let (drawn, set, called) = (sender.clone(), sender.clone(), sender.clone());
    // A test that doesn't care what is asked for has let go of the other end.
    let reads = async_queue("reads", move |request: Read| {
        sender.send(read_words(request)).ok();
        std::future::ready(ControlFlow::Continue(()))
    });
    let display = async_queue("display", move |question: Question| {
        let end = question.about == END;
        let Question { about, method, input, .. } = question;
        drawn.send(if end { END.into() } else { format!("display {about} {method} {}", without_session(input)) }).ok();
        std::future::ready(ControlFlow::Continue(()))
    });
    let setups = async_queue("setups", move |question: Question| {
        let end = question.about == END;
        set.send(if end { END.into() } else { format!("setups {} {}", question.about, question.method) }).ok();
        std::future::ready(ControlFlow::Continue(()))
    });
    let (inbox, display_inbox, setups_inbox) = (channel().1, channel().1, channel().1);
    let calls = Box::new(move |call: Call| {
        called.send(call_words(&call.what)).ok();
    });
    let (calls_inbox, waker) = (channel().1, std::sync::Arc::new(|| {}));
    opencode.attach(Link { reads, inbox, display, display_inbox, setups, setups_inbox, calls, calls_inbox, waker });
    (opencode, Asked(asked))
}

fn without_session(mut input: Value) -> Value {
    input.as_object_mut().expect("an object").remove("session");
    input
}

fn read_words(request: Read) -> String {
    match request {
        Read::Pending { session, directory, .. } if session == GLOBAL => format!("requests in {}", directory.unwrap()),
        Read::Pending { session, .. } => format!("requests {session}"),
        Read::Active { .. } => "running".to_owned(),
        Read::Sessions { .. } => "conversations".to_owned(),
        Read::Projects => "projects".to_owned(),
        Read::Lookup(id) => format!("lookup {id}"),
        Read::Children(id) => format!("threads {id}"),
        Read::Worktrees { project, .. } => project,
        _ => "other".to_owned(),
    }
}

fn call_words(what: &What) -> String {
    match what {
        What::Page { session, .. } => format!("page {session}"),
        What::Older { session, cursor } => format!("older {session} {cursor}"),
        What::Queue { session, .. } => format!("queue {session}"),
        What::Lost { message, .. } => format!("lost {}", message.id),
        What::Context { session } => format!("context {session}"),
        What::Details { session } => format!("details {session}"),
        What::AllDetails { .. } => "details".to_owned(),
        What::AllSessions { .. } => "older conversations".to_owned(),
        What::Failure { session } => format!("failure {session}"),
        What::Guard { session, .. } => format!("guard {session}"),
        What::Answer { session, .. } => format!("answer {session}"),
        What::Viewed { session, .. } => format!("view {session}"),
        What::Holds { directory } => format!("holds {directory}"),
        What::Approval { id, is_new, .. } => format!("approval {id}{}", if *is_new { "" } else { " of before" }),
        What::Resumed { session } => format!("resumed {session}"),
        What::Start(new) => match &new.place {
            Place::Folder(directory) => format!("start {} in {directory}", new.session),
            Place::NewWorktree { of, .. } => format!("start {} in a worktree of {of}", new.session),
        },
        What::Send { session, .. } => format!("send {session}"),
        What::WorkIn { session, directory } => format!("work in {directory} {session}"),
        What::WhoAnswers { directory } => format!("who answers in {directory}"),
        What::Checkouts { project, directories, .. } => format!("checkouts of {project}: {}", directories.join(" ")),
        What::Checkout { project, directory, .. } => format!("checkout of {project}: {directory}"),
        What::Stop { session, going, mark, .. } => {
            let going = if going.is_empty() { "" } else { " going on" };
            format!("stop {session}{going}{}", if mark.is_some() { " everywhere" } else { "" })
        }
        What::Forget { session, .. } => format!("forget {session}"),
        What::GoOn(go_on) => {
            let model = go_on.model.as_ref().map(|model| format!(" with {}", model.id)).unwrap_or_default();
            let again = if go_on.failed > 0 { format!(" after {}", go_on.failed) } else { String::new() };
            format!("go on {}{model}{again}", go_on.session)
        }
        What::Keep { session, stop, .. } => format!("{} {session}", if *stop { "stop and keep" } else { "keep" }),
        What::File(files::What::StartTerminal { session, name, command, .. }) => {
            format!("terminal {session} {name}: {}", command.as_deref().unwrap_or_default())
        }
        What::Attend { after } => format!("attend after {}", after.as_secs()),
        What::AnswerLate { request, allow } => format!("answer late {request} {allow}"),
        What::File(files::What::Background) => "background".to_owned(),
        _ => "other call".to_owned(),
    }
}

impl Asked {
    /// What was asked for since the last time, in order of the alphabet.
    pub fn take(&self, opencode: &Opencode) -> Vec<String> {
        opencode.read(Read::Worktrees { project: END.into(), root: String::new() });
        for queue in [&opencode.link().display, &opencode.link().setups] {
            let (about, method) = (END.to_owned(), String::new());
            let question = Question { ticket: Ticket(0), about, directory: String::new(), method, input: json!({}) };
            queue.send(question).expect("the queue stopped");
        }
        let mut ends = 0;
        let mut all = Vec::new();
        while ends < 3 {
            let asked = self.0.recv().expect("the queue stopped");
            if asked == END { ends += 1 } else { all.push(asked) }
        }
        all.sort_unstable();
        all
    }

    pub fn has(&self, opencode: &Opencode, what: &str) -> bool {
        self.take(opencode).iter().any(|asked| asked == what)
    }
}

impl Opencode {
    /// The server says `message`.
    pub fn hear(&mut self, message: Incoming) {
        self.take(message);
    }

    /// The server sends an event.
    pub fn hear_event(&mut self, ty: &str, data: &Value) {
        self.take_event(ty, data);
    }

    /// The server describes a session, without having been asked.
    pub fn hear_info(&mut self, info: SessionInfo) {
        self.take_info(info);
    }

    /// The server says in which checkout of its repository the folder `directory` of `project` is.
    pub fn hear_checkout(&mut self, project: &str, directory: &str, main: Option<&str>) {
        let checkout = main.map_or(types::Checkout::Own, |main| types::Checkout::In(main.to_owned()));
        let found = Found { known: vec![(directory.to_owned(), checkout)], left: Vec::new() };
        self.hear_call(Heard::Checkouts { project: project.into(), main: String::new(), found: Ok(found) });
    }

    /// The question about the checkouts of `project` failed.
    pub fn hear_no_checkouts(&mut self, project: &str, error: WireError) {
        self.hear_call(Heard::Checkouts { project: project.into(), main: String::new(), found: Err(error) });
    }

    /// The server lists what it has when the window opens on it.
    pub fn hear_lists(&mut self, sessions: Vec<SessionInfo>) {
        self.take(Incoming::Projects(Vec::new()));
        self.take(Incoming::Sessions { sessions, epoch: self.sessions.now() });
        self.take(Incoming::Active { ids: Vec::new(), epoch: self.runs.now() });
    }

    /// The server lists what runs now.
    pub fn hear_running(&mut self, ids: &[&str]) {
        let ids = ids.iter().map(|id| (*id).to_owned()).collect();
        self.take(Incoming::Active { ids, epoch: self.runs.now() });
    }

    /// The questions about sessions and threads were asked so long ago that no answer will come.
    pub fn questions_grow_old(&mut self) {
        let long_ago = Instant::now().checked_sub(LOOKUP).expect("a computer that has run for 20 seconds");
        self.halts_grow_old(long_ago);
        self.looked_up.values_mut().chain(self.threads_asked.values_mut()).for_each(|asked| *asked = long_ago);
    }

    /// The time that an approval waits for its call is up.
    pub fn approvals_grow_old(&mut self) {
        let long_ago = Instant::now().checked_sub(LOOKUP).expect("a computer that has run for 20 seconds");
        self.rests_asked.values_mut().for_each(|asked| *asked = long_ago);
    }

    /// The number that the next list of requests is asked for with.
    pub fn requests_read(&mut self) -> u64 {
        self.requests.next_read()
    }

    /// Whether the server still owes an answer, or gave none.
    pub fn owes(&self) -> bool {
        self.outstanding()
    }

    /// Whether work goes on after a restart. `None`: the window hasn't said it.
    pub fn goes_on(&self) -> Option<bool> {
        self.halts.go_on
    }

    /// It's time to ask again for what wasn't answered.
    pub fn alarm_rings(&mut self) {
        self.ask_again();
    }
}

/// A session as the server describes it.
pub fn session(id: &str, parent: Option<&str>, directory: &str, created: i64) -> SessionInfo {
    parse_session(&json!({
        "id": id, "title": id, "parentID": parent, "projectID": "global", "location": {"directory": directory},
        "time": {"created": created, "updated": created},
    }))
}

/// An answer that never came, because nobody listens at the server's address.
pub fn refused() -> WireError {
    let mut error = WireError::from(String::new());
    error.kind = WireKind::Unreachable("connection refused".into());
    error
}

/// An approval that `session` asks for.
pub fn approval(session: &str) -> Value {
    json!({"id": format!("per_{session}"), "sessionID": session, "action": "shell", "resources": ["ls"]})
}
