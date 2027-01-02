//! What this adapter asks of OpenCode by itself, because OpenCode's client can't or doesn't say who asked: each call
//! carries the ticket of its command, and its answer says what became of it.
//!
//! What changes a session goes out in the order it was asked for, one after the other for each session. Everything else
//! goes at once.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use std::time::Duration;

use opencode_kit::async_task::{AsyncQueue, async_queue, sleep_async, spawn_async};
use opencode_kit::client::{
    Incoming, Prepared, Prompt as TheirPrompt, SESSION_INDEX_LIMIT, SESSION_INDEX_PATH, Server,
};
use opencode_kit::integration::location_query;
use opencode_kit::model::{self as theirs, Delivery, Message, ModelRef, StepError, parse_messages, parse_session};
use opencode_kit::wire_error::{WireError, WireKind};
use rune::Waker;
use rune_core::time::Instant;
use serde_json::{Value, json};
use types::agents::{PermissionMode, Place, Refusal, Terminal, Update, Waiting};
use types::{Answer, Attachment, Author, COORDINATOR, Context, ModelChoice, Ticket, Time, UsageOf, UserMessage};

use crate::accounts;
use crate::approvals::{self, Rest};
use crate::authors;
use crate::checkouts::{self, Found};
use crate::computer::Computer;
use crate::display;
use crate::engine::{PAGE, now};
use crate::files;
use crate::going_back::{self, Lost};
use crate::guard::{self, Answers, Loading, Looked, Shared, Stopped, guard};
use crate::halts::{self, Details, Note};
use crate::kinds::Kinds;
use crate::outdated;
use crate::permissions;
use crate::reasons::{self, plain, plain_text};
use crate::server::encode;
use crate::translate;
use crate::usage;

/// What tells an agent to go on, and what the conversation shows in its place.
const GO_ON: &str = "Your work was interrupted. Continue from where you left off, without repeating what is done.";
/// Not "where it stopped": the server can have lost the last text.
const GOES_ON: &str = "Goes on with its work.";
/// How many of the last messages are looked through for the notice of a restart.
const RECENT: usize = 20;

/// How often, and how far apart, a message that was taken out is added again while the connection is gone.
const PUT_BACK: usize = 20;
const TRY_AGAIN: Duration = Duration::from_millis(500);
/// How long another window takes at most to write what it read.
const WRITTEN: Duration = Duration::from_millis(250);
/// How often the server is asked whether it has a model before work goes on.
const MODEL_TRIES: usize = 20;
/// The same before a message of the person, who waits for it, once the server has loaded the folder. It's sent after that
/// all the same, and the server says why it can't be answered.
const MODEL_SOON: usize = 6;

pub(crate) struct Call {
    /// The command that it carries out. `None`: the adapter wants it by itself.
    pub ticket: Option<Ticket>,
    pub what: What,
}

/// What is known of how a session began, when its rules are looked at.
pub(crate) enum Begun {
    /// This moment. The server said this about it.
    Now(Value),
    /// Earlier, and nobody listened, or it wasn't known then who made it.
    Unheard,
    /// It doesn't matter any more.
    Known,
}

pub(crate) enum What {
    // Reading
    /// An open session: its messages and those that wait. `whole`: also its details and how full it is.
    Page {
        session: String,
        asked: u64,
        whole: bool,
    },
    Older {
        session: String,
        cursor: String,
    },
    Queue {
        session: String,
        asked: u64,
    },
    /// Whether the server has this message of the window. It is in no list.
    Lost {
        session: String,
        message: UserMessage,
    },
    Context {
        session: String,
    },
    Details {
        session: String,
    },
    /// Asks the plugin for tasks after `after` what becomes of requests that nobody answers.
    Attend {
        after: Duration,
    },
    /// The user's late answer to one of them.
    AnswerLate {
        request: String,
        allow: bool,
    },
    /// Every conversation that isn't archived. The client's own list ends after the newest [`SESSION_INDEX_LIMIT`].
    AllSessions {
        epoch: u64,
    },
    /// Every conversation and the newest threads, with their details.
    AllDetails {
        asked: u64,
    },
    /// Which of these sessions have a message that they should have gone to work on before the server started anew. It came
    /// after `since`.
    Unread {
        sessions: Vec<String>,
        since: Time,
    },
    /// Why the last run of a session failed.
    Failure {
        session: String,
    },
    /// What OpenCode's client leaves out of the approval `id`.
    Approval {
        session: String,
        id: String,
        /// Whether it was asked for this moment, and not before this window listened.
        is_new: bool,
    },
    /// The whole change that the approval `request` would make to `path`.
    AskedChange {
        session: String,
        request: String,
        path: String,
    },
    /// Puts what a session's agent may not do behind the session's permission mode, if it has one.
    Guard {
        session: String,
        since: Instant,
        begun: Begun,
    },
    /// Whether the server has the plugin that holds what is forbidden also while no window is open.
    Holds {
        directory: String,
    },
    /// Whether the server went on with a session by itself after it restarted.
    Resumed {
        session: String,
    },
    File(files::What),
    Usage {
        of: UsageOf,
        from: Time,
        to: Time,
    },
    Limits,
    Versions,
    Accounts(types::accounts::Ask),
    /// A text by a model that has neither a session nor tools.
    Compose {
        prompt: String,
        model: Option<ModelChoice>,
    },
    /// The model of the last reply that began no later than `at`.
    RanWith {
        session: String,
        at: Time,
    },

    // Changing
    /// The person's answer to `request`. `directory` is where a question of no session was asked.
    Answer {
        session: String,
        request: String,
        directory: Option<String>,
        answer: Answer,
        /// Whether it would allow a change of files, which may have been changed since.
        changes: bool,
    },
    /// In which checkouts of the project these folders are. `main` is the folder that the server has for it.
    Checkouts {
        project: String,
        main: String,
        directories: Vec<String>,
    },
    /// The same for one folder, which takes longer. One after the other for each project, in the order they are asked.
    Checkout {
        project: String,
        main: String,
        directory: String,
    },
    /// Whether it is known by now who answers in `directory`.
    WhoAnswers {
        directory: String,
    },
    /// The person read `session` until then.
    Viewed {
        session: String,
        until: Time,
    },
    Start(Box<New>),
    Send {
        session: String,
        permissions: Option<PermissionMode>,
        prompt: Box<TheirPrompt>,
        /// Whether it may be a conversation of the person without an agent. It gets the one that OpenCode takes by itself.
        unnamed: bool,
    },
    Move {
        session: String,
        message: String,
        delivery: Delivery,
    },
    Requeue {
        session: String,
        change: Requeue,
        runs: bool,
    },
    Withdraw {
        session: String,
        message: String,
    },
    Tell {
        session: String,
        id: String,
        text: String,
        label: Option<String>,
        wake: bool,
    },
    /// `on_way` are messages that the server may not have yet. They are taken back. `going` are those that tell it to go on.
    /// `mark`: another window may be about to tell it that, so the session has to say when the person didn't want it.
    Stop {
        session: String,
        on_way: Vec<UserMessage>,
        going: Vec<String>,
        mark: Option<Time>,
    },
    /// The session doesn't go on later with the message `id` any more.
    Forget {
        session: String,
        id: String,
    },
    GoOn(Box<GoOn>),
    /// Keeps `note` in the session, or takes it off. `stop` ends what runs first.
    Keep {
        session: String,
        note: Option<Note>,
        stop: bool,
    },
    Fork {
        session: String,
        before: Option<String>,
        agent: Option<String>,
    },
    Rewind {
        session: String,
        to: String,
        files: bool,
        overwrite: bool,
    },
    UndoRewind {
        session: String,
        overwrite: bool,
    },
    Compact {
        session: String,
        id: String,
    },
    Update {
        session: String,
        change: Value,
    },
    WorkIn {
        session: String,
        directory: String,
    },
    Delete {
        session: String,
    },
}

/// A page of messages, the oldest first.
#[derive(Debug)]
pub(crate) struct Messages {
    pub list: Vec<Message>,
    /// Who wrote the messages like the user's, by id, where anything says so.
    pub authors: HashMap<String, Author>,
    /// The session that a program's message is about, by its id.
    pub about: HashMap<String, String>,
    /// What kind of failure the calls of tools had.
    pub kinds: Kinds,
    /// Where the messages before them begin, when there are any.
    pub older: Option<String>,
}

/// A session that doesn't exist yet, and its first message.
pub(crate) struct New {
    pub session: String,
    pub place: Place,
    pub parent: Option<String>,
    pub title: Option<String>,
    pub permissions: Option<PermissionMode>,
    pub prompt: TheirPrompt,
}

/// A change of the messages that wait. The server can only add at the end, so all behind the change are added again.
pub(crate) enum Requeue {
    Order(Vec<String>),
    Text { message: String, text: String },
}

pub(crate) struct GoOn {
    pub session: String,
    /// Whether to end what runs first: OpenCode may still be trying a used-up limit again and again.
    pub stop: bool,
    /// The id of the message that says so.
    pub id: String,
    pub model: Option<ModelRef>,
    /// The message that waits longest, when it is what the session goes on with.
    pub waiting: Option<String>,
    pub why: Why,
    /// How often that didn't get through before.
    pub failed: u32,
}

/// Why a session is told to go on.
pub(crate) enum Why {
    /// The person said so. These stops were known then, so they don't count any more. `None`: the window knew nothing of the
    /// session, and those count that come after the call begins.
    Asked { over: Option<Vec<Time>> },
    /// Its time has come. It was tried since then.
    Later { tried: Time },
    /// A restart cut it off. The note is kept in it from now on.
    Restart(Box<Note>),
}

/// What the person reads who answers a request that is gone.
const GONE: &str = "This doesn't wait any more: it was answered elsewhere, or denied because nobody answered in time.";

/// What came back.
pub(crate) enum Heard {
    Update(Update),
    /// What becomes of the requests that nobody answers, and the same as the answer to [`What::Attend`].
    Overdue(Value),
    Attended(Result<Value, WireError>),
    /// The late answer to `request` got through, or didn't.
    AnsweredLate {
        request: String,
    },
    /// A message went out in `session` with an agent that the person picked.
    Picked {
        session: String,
    },
    /// Who would answer in `directory` now.
    AnswersNow {
        directory: String,
        answers: Answers,
    },
    /// Who answers in a new conversation of the person in `directory`.
    Answers {
        directory: String,
        answers: Answers,
    },
    /// The message `id` wasn't sent.
    NotSent {
        session: String,
        id: String,
        why: Refusal,
    },
    /// The server had the message or was about to, and has it no more.
    TakenBack {
        session: String,
        message: UserMessage,
        why: Refusal,
    },
    /// The server took the answer to `request`, or didn't. `None`: nobody knows.
    Answered {
        request: String,
        taken: Option<bool>,
    },
    /// An answer to [`What::Checkouts`] or [`What::Checkout`].
    Checkouts {
        project: String,
        main: String,
        found: Result<Found, WireError>,
    },
    /// Files of the settings that can't be read.
    Settings(Looked),
    /// The rules of `session` were looked at.
    Guarded {
        session: String,
        problem: Option<Stopped>,
    },
    /// Whether the server holds in `directory` what is forbidden, also while no window is open. `None`: it didn't say.
    Holds {
        directory: String,
        holds: Option<bool>,
    },
    /// In the words of OpenCode's client, for what it could have said as well.
    Incoming(Incoming),
    Page {
        session: String,
        asked: u64,
        messages: Messages,
    },
    Older {
        ticket: Ticket,
        session: String,
        answer: Result<Messages, WireError>,
    },
    /// A change of the messages that wait came to its end, well or not. `touched`: some of them were taken out for it.
    Requeued {
        session: String,
        touched: bool,
    },
    Queue {
        session: String,
        asked: u64,
        waiting: Result<Vec<Waiting>, WireError>,
    },
    /// The server doesn't have the message that it took, or doesn't say.
    Lost {
        session: String,
        message: UserMessage,
        why: Refusal,
    },
    Context {
        session: String,
        context: Result<Context, WireError>,
    },
    Details {
        session: String,
        look: u64,
        details: Details,
    },
    AllSessions {
        epoch: u64,
        sessions: Result<Vec<theirs::SessionInfo>, WireError>,
    },
    AllDetails {
        asked: u64,
        look: u64,
        sessions: Result<Vec<Value>, WireError>,
    },
    /// The sessions, each with that message.
    Unread {
        left: Vec<(String, String)>,
    },
    Approval {
        id: String,
        rest: Rest,
    },
    Terminals {
        session: String,
        look: u64,
        terminals: Vec<Terminal>,
    },
    Background {
        look: u64,
        commands: Vec<types::agents::Background>,
    },
    Failure {
        session: String,
        provider: String,
        failure: Option<(StepError, Time)>,
    },
    Resumed {
        session: String,
    },
    /// The server loads a folder, and a message waits for that, or doesn't any more.
    Loads {
        directory: String,
        loads: bool,
    },
    /// A session was told to go on with the message `id`, or why that failed. `asked_for`: by a command, which was answered.
    WentOn {
        session: String,
        id: String,
        failed: Option<String>,
        asked_for: bool,
    },
}

/// Where calls go in.
pub(crate) type Calls = Box<dyn FnMut(Call) + Send>;

impl What {
    /// The session whose changes it has to stay in order with.
    fn lane(&self) -> Option<&str> {
        match self {
            What::Start(new) => Some(&new.session),
            What::GoOn(go_on) => Some(&go_on.session),
            What::Checkout { project, .. } => Some(project),
            What::Send { session, .. }
            | What::Move { session, .. }
            | What::Requeue { session, .. }
            | What::Withdraw { session, .. }
            | What::Tell { session, .. }
            | What::Keep { session, .. }
            | What::Forget { session, .. }
            | What::Fork { session, .. }
            | What::Rewind { session, .. }
            | What::UndoRewind { session, .. }
            | What::Guard { session, .. }
            | What::Compact { session, .. }
            | What::Update { session, .. }
            | What::Delete { session }
            | What::WorkIn { session, .. } => Some(session),
            // One that takes back a message has to come after it. Any other stop doesn't wait.
            What::Stop { session, on_way, going, .. } if !(on_way.is_empty() && going.is_empty()) => Some(session),
            _ => None,
        }
    }
}

/// `computer` is the one that the window runs on, when it can be asked.
pub(crate) fn connect(server: Server, computer: Option<Arc<dyn Computer>>, waker: Waker) -> (Calls, Receiver<Heard>) {
    let (sender, inbox) = channel();
    let mut lanes: HashMap<String, AsyncQueue<Call>> = HashMap::new();
    let (aside, rings) = (sender.clone(), waker.clone());
    let aside = move |heard: Heard| {
        // Nobody listens any more once the window is closed.
        if aside.send(heard).is_ok() {
            rings();
        }
    };
    let shared = Arc::new(Shared::telling(aside));
    let calls = move |call: Call| {
        if let What::Stop { on_way, going, .. } = &call.what {
            // At once, so that one that waits its turn isn't sent at all.
            on_way.iter().map(|message| &message.id).chain(going).for_each(|message| shared.stop(message));
        }
        match &call.what {
            What::Stop { session, .. } => shared.halt(session),
            What::Send { session, .. } | What::Tell { session, wake: true, .. } => shared.wake(session),
            What::GoOn(go_on) => shared.wake(&go_on.session),
            _ => {}
        }
        if let What::GoOn(go_on) = &call.what {
            // One after a restart has the same id each time. A stop from before this doesn't count.
            shared.begin(&go_on.id);
        }
        let shared = shared.clone();
        let (server, computer, sender, waker) = (server.clone(), computer.clone(), sender.clone(), waker.clone());
        let Some(lane) = call.what.lane().map(str::to_owned) else {
            let done = async move {
                // One call has nothing after it to break off.
                let _ = tell(&sender, &waker, answer(&server, computer.as_deref(), &shared, call).await);
            };
            return spawn_async("call", done).expect("no thread for a call");
        };
        let lane = lanes.entry(lane).or_insert_with(|| {
            async_queue("session", move |call: Call| {
                let (server, computer, shared) = (server.clone(), computer.clone(), shared.clone());
                let (sender, waker) = (sender.clone(), waker.clone());
                async move { tell(&sender, &waker, answer(&server, computer.as_deref(), &shared, call).await) }
            })
        });
        assert!(lane.send(call).is_ok(), "the calls of a session stopped");
    };
    (Box::new(calls), inbox)
}

fn tell(sender: &Sender<Heard>, waker: &Waker, heard: Vec<Heard>) -> ControlFlow<()> {
    for heard in heard {
        // Nobody listens any more once the window is closed.
        if sender.send(heard).is_err() {
            return ControlFlow::Break(());
        }
    }
    waker();
    ControlFlow::Continue(())
}

/// Whether the server certainly doesn't have what a call was to write.
pub(crate) fn never_arrived(error: &WireError) -> bool {
    certainly_failed(error, cfg!(target_arch = "wasm32"))
}

/// A browser says the same of a call that found no server and of one whose answer got lost, and the client calls both
/// `Unreachable`. One that only reads changed nothing either way.
fn certainly_failed(error: &WireError, in_browser: bool) -> bool {
    error.failed_for_sure() && !(in_browser && error.method != "GET" && matches!(error.kind, WireKind::Unreachable(_)))
}

pub(crate) fn refusal(error: &WireError) -> Refusal {
    if reasons::is_out_of_queue(error) {
        return Refusal::Changed(format!("{}.", plain(error)));
    }
    if never_arrived(error) { Refusal::Failed(plain(error)) } else { Refusal::Unsure(plain(error)) }
}

pub(crate) fn refused(ticket: Option<Ticket>, why: Refusal) -> Heard {
    Heard::Update(match ticket {
        Some(ticket) => Update::Refused { ticket, why },
        None => Update::Problem(why.words().to_owned()),
    })
}

const NO_TASKS: &str = "The server runs without the part of the app that looks after requests. Start the team again.";

/// The answer to a command that has no update of its own.
fn done<T>(ticket: Option<Ticket>, result: Result<T, WireError>) -> Vec<Heard> {
    match result {
        Ok(_) => ticket.map(|ticket| Heard::Update(Update::Done(ticket))).into_iter().collect(),
        Err(error) => vec![refused(ticket, refusal(&error))],
    }
}

fn at(session: &str, rest: &str) -> String {
    format!("/api/session/{session}{rest}")
}

async fn answer(server: &Server, computer: Option<&dyn Computer>, shared: &Shared, call: Call) -> Vec<Heard> {
    let Call { ticket, what } = call;
    let asked_by = || ticket.expect("only a command asks for this");
    match what {
        What::Page { session, asked, whole } => page(server, shared, session, asked, whole).await,
        What::Older { session, cursor } => {
            let path = at(&session, &format!("/message?limit={PAGE}&cursor={}", encode(&cursor)));
            let answer = messages(server, &path).await;
            vec![Heard::Older { ticket: asked_by(), session, answer }]
        }
        What::Queue { session, asked } => {
            let waiting = waiting(server, &session).await;
            vec![Heard::Queue { session, asked, waiting }]
        }
        What::Lost { session, message } => {
            let why = match server.get(&at(&session, &format!("/message/{}", message.id))).await {
                Ok(_) => return Vec::new(),
                // Another window may have taken it out of the queue for a moment, to change that.
                Err(error) if error.status() == Some(404) => match inbox(server, &session).await {
                    Ok(rows) if rows.iter().any(|row| row["id"] == *message.id) => return Vec::new(),
                    Ok(_) => Refusal::Failed(LOST.into()),
                    Err(error) => Refusal::Unsure(plain(&error)),
                },
                Err(error) => Refusal::Unsure(plain(&error)),
            };
            vec![Heard::Lost { session, message, why }]
        }
        What::Context { session } => vec![fullness(server, session).await],
        What::Details { session } => details(server, shared, session).await.into_iter().collect(),
        What::AllSessions { epoch } => {
            let mut rows = Vec::new();
            let read = all_conversations(server, &mut rows).await;
            let sessions = read.map(|()| rows.iter().map(parse_session).collect());
            vec![Heard::AllSessions { epoch, sessions }]
        }
        What::AllDetails { asked } => {
            let look = shared.look();
            vec![Heard::AllDetails { asked, look, sessions: all_details(server).await }]
        }
        What::Unread { sessions, since } => match left_unread(server, computer, sessions, since).await {
            Ok(left) => vec![Heard::Unread { left }],
            Err(error) => {
                let why = format!("Whether agents missed messages when the app ended isn't known: {}", plain(&error));
                vec![Heard::Update(Update::Problem(why))]
            }
        },
        What::Failure { session } => {
            let last = server.get(&at(&session, &format!("/message?order=desc&limit={RECENT}"))).await;
            // It's asked about again with the next connection.
            let Ok(last) = last else { return Vec::new() };
            let rows = last["data"].as_array().map_or(&[][..], Vec::as_slice);
            let of = |kind: &str| rows.iter().find(|row| row["type"] == *kind).unwrap_or(&Value::Null);
            let (end, reply) = (of("idle"), of("assistant"));
            let provider = reply["model"]["providerID"].as_str().unwrap_or_default().to_owned();
            let time = end["time"]["created"].as_i64().unwrap_or(0);
            let failure = StepError::parse(&end["error"]).map(|error| (error, time));
            vec![Heard::Failure { session, provider, failure }]
        }
        What::Guard { session, since, begun } => {
            let begun = match begun {
                Begun::Now(created) => guard::at_once(server, shared, &session, &created).await.map_err(Stopped::from),
                Begun::Unheard => guard::adopt(server, shared, &session, since).await,
                Begun::Known => Ok(()),
            };
            let looked = match begun {
                Ok(()) => guard(server, shared, &session, None, None, since, None).await,
                Err(stopped) => Err(stopped),
            };
            let mut heard = Vec::new();
            let mut problem = None;
            match looked {
                Ok(looked) => heard.extend(looked.map(Heard::Settings)),
                // It was deleted since, or nobody can work in it any more.
                Err(Stopped::Wire(error)) if error.is_session_not_found() || guard::is_folder_gone(&error) => {}
                Err(stopped) => problem = Some(stopped),
            }
            heard.push(Heard::Guarded { session, problem });
            heard
        }
        What::Approval { session, id, is_new } => {
            let rest = approvals::read(server, shared, &session, &id, is_new).await;
            vec![Heard::Approval { id, rest }]
        }
        What::AskedChange { session, request, path } => {
            match approvals::change(server, &session, &request, &path).await {
                Ok(patch) => vec![Heard::Update(Update::AskedChange { request, path, patch })],
                Err(why) => vec![refused(ticket, why)],
            }
        }
        What::Attend { after } => {
            sleep_async(after).await;
            vec![Heard::Attended(display::ask(display::TASKS, server, "", "requests", &json!({})).await)]
        }
        What::AnswerLate { request, allow } => {
            let input = json!({"id": request, "allow": allow});
            let answer = display::ask(display::TASKS, server, "", "answer", &input).await;
            let told = match answer {
                Ok(told) => vec![Heard::Overdue(told), Heard::Update(Update::Done(ticket.expect("the user asks")))],
                Err(error) if display::is_unavailable(&error) => {
                    vec![refused(ticket, Refusal::Failed(NO_TASKS.into()))]
                }
                Err(error) => vec![refused(ticket, refusal(&error))],
            };
            std::iter::once(Heard::AnsweredLate { request }).chain(told).collect()
        }
        What::Holds { directory } => {
            let holds = guard::holds(server, &directory).await;
            vec![Heard::Holds { directory, holds }]
        }
        What::Resumed { session } => {
            let last = server.get(&at(&session, &format!("/message?order=desc&limit={RECENT}"))).await;
            let resumed = last.is_ok_and(|last| went_on_by_itself(last["data"].as_array().map_or(&[], Vec::as_slice)));
            resumed.then_some(Heard::Resumed { session }).into_iter().collect()
        }
        What::File(what) => files::answer(server, shared, ticket, what).await,
        What::Usage { of, from, to } => vec![match usage::spent(server, of, from, to).await {
            Ok(spent) => Heard::Update(Update::Usage { ticket: asked_by(), spent }),
            Err(why) => refused(ticket, Refusal::Failed(why)),
        }],
        What::Limits => {
            let (plans, problems) = usage::limits(server, computer).await;
            // What could be read counts, and what couldn't is said.
            let why = (!problems.is_empty()).then(|| refused(ticket, Refusal::Failed(problems.join("\n"))));
            std::iter::once(Heard::Update(Update::Limits(plans))).chain(why).collect()
        }
        What::Versions => vec![match usage::versions(server, computer).await {
            Ok(versions) => Heard::Update(Update::Versions(versions)),
            Err(why) => refused(ticket, Refusal::Failed(why)),
        }],
        What::Accounts(ask) => vec![match accounts::answer(server, ask).await {
            Ok(Some(told)) => Heard::Update(Update::Accounts { ticket: asked_by(), told }),
            Ok(None) => Heard::Update(Update::Done(asked_by())),
            Err(why) => refused(ticket, Refusal::Failed(why)),
        }],
        What::RanWith { session, at } => vec![match usage::ran_with(server, &session, at).await {
            Ok(model) => Heard::Update(Update::RanWith { ticket: asked_by(), model }),
            Err(error) => refused(ticket, refusal(&error)),
        }],
        What::Compose { prompt, model } => vec![match compose(server, &prompt, model.as_ref()).await {
            Ok(text) => Heard::Update(Update::Composed { ticket: asked_by(), text }),
            Err(why) => refused(ticket, why),
        }],

        What::Answer { session, request, directory, answer, changes } => {
            let decision = translate::decision(&answer);
            if changes && let Err(why) = outdated::check(server, &shared.asked, &session, &request, &answer).await {
                return vec![Heard::Answered { request, taken: Some(false) }, refused(ticket, why)];
            }
            let sent = match (answer, decision) {
                (Answer::RejectWith(words), Some(decision)) => {
                    let words = format!("{}{words}", translate::REFUSED);
                    let body = json!({"decision": decision, "message": words});
                    server
                        .write("POST", &at(&session, &format!("/permission/{request}/reply")), Some(body))
                        .await
                        .map(|_| ())
                }
                (_, Some(decision)) => server.reply_permission(&session, &request, decision).await,
                (Answer::Answers(answers), _) => {
                    server.reply_form_in(&session, &request, answers, directory.as_deref()).await
                }
                _ => server.cancel_form_in(&session, &request, directory.as_deref()).await,
            };
            let taken = match &sent {
                Ok(()) => Some(true),
                Err(error) if never_arrived(error) => Some(false),
                Err(_) => None,
            };
            if taken == Some(true) {
                shared.asked.forget(&request);
            }
            let told = Heard::Answered { request, taken };
            let answered = match &sent {
                Err(error) if error.status() == Some(404) && !error.is_session_not_found() => {
                    vec![refused(ticket, Refusal::Failed(GONE.into()))]
                }
                _ => done(ticket, sent),
            };
            std::iter::once(told).chain(answered).collect()
        }
        What::Viewed { session, until } => done(ticket, server.view(&session, until).await),
        What::Start(new) => start(server, shared, *new).await,
        What::Send { session, permissions, prompt, unnamed } => {
            let id = prompt.id.clone().expect("every message has one");
            match send(server, shared, &session, permissions, &prompt, unnamed).await {
                Ok(looked) => {
                    let picked = prompt.agent.is_some().then(|| Heard::Picked { session: session.clone() });
                    let accepted = Heard::Incoming(Incoming::PromptAccepted { session, id });
                    std::iter::once(accepted).chain(looked.map(Heard::Settings)).chain(picked).collect()
                }
                Err(Stopped::Wire(error)) => vec![Heard::Incoming(Incoming::SendFailed { session, id, error })],
                Err(stopped) => vec![Heard::NotSent { session, id, why: stopped.why() }],
            }
        }
        What::Move { session, message, delivery } => {
            if let Some(why) = read_already(server, &session, &message).await {
                return vec![refused(ticket, why)];
            }
            // One for the running turn wakes a resting agent.
            if let Err(stopped) = guard(server, shared, &session, None, None, Instant::now(), Some(&message)).await {
                return vec![refused(ticket, stopped.why())];
            }
            done(ticket, server.set_delivery(&session, &message, delivery).await)
        }
        What::Withdraw { session, message } => {
            if let Some(why) = read_already(server, &session, &message).await {
                return vec![refused(ticket, why)];
            }
            let cancelled = server.cancel_inbox(&session, &message).await;
            // The server says yes to this too when the agent has read the message since the look above. Its words would then be
            // in the conversation and come back into the text box. Without an answer they come back: twice is better than never.
            let is_read = server.get(&at(&session, &format!("/message/{message}"))).await.is_ok();
            match cancelled {
                Ok(()) if is_read => {
                    vec![refused(ticket, Refusal::Changed("The agent has just read this message.".into()))]
                }
                cancelled => done(ticket, cancelled),
            }
        }
        What::Checkouts { project, main, directories } => {
            let found = checkouts::find(server, computer, &project, &main, directories).await;
            vec![Heard::Checkouts { project, main, found }]
        }
        What::Checkout { project, main, directory } => {
            let found = checkouts::of(server, &project, &main, &directory).await;
            let found = found.map(|checkout| {
                checkouts::keep(computer, &main, &directory, &checkout);
                Found { known: vec![(directory, checkout)], left: Vec::new() }
            });
            vec![Heard::Checkouts { project, main, found }]
        }
        What::WhoAnswers { directory } => {
            let answers = guard::who_answers_now(server, &directory).await;
            vec![Heard::AnswersNow { directory, answers }]
        }
        What::Requeue { session, change, runs } => requeue(server, shared, ticket, session, change, runs).await,
        What::Tell { session, id, text, label, wake } => {
            if let Err(stopped) = guard(server, shared, &session, None, None, Instant::now(), Some(&id)).await {
                return vec![refused(ticket, stopped.why())];
            }
            let mut body = json!({"id": id, "text": text, "resume": wake});
            if wake {
                body["metadata"] = json!({halts::WAKES: true});
            }
            done(ticket, server.write("POST", &at(&session, "/synthetic"), Some(labelled(body, label))).await)
        }
        What::Stop { session, on_way, going, mark } => {
            // Before the run is ended: who tells it to go on from now on has to know.
            let marked = match mark {
                Some(at) => mark_stopped(server, &session, at).await,
                None => Ok(()),
            };
            let mut heard = stop(server, ticket, session.clone(), on_way, going).await;
            let marked = match (marked, mark) {
                (Ok(()), Some(at)) => stays_marked(server, &session, at).await,
                (marked, _) => marked,
            };
            // One that isn't there yet has nothing to go on with.
            if let Err(error) = marked.or_else(|error| if error.is_session_not_found() { Ok(()) } else { Err(error) }) {
                heard.push(Heard::Update(Update::Problem(format!(
                    "Another window may still tell the agent to go on: {}",
                    plain(&error)
                ))));
            }
            heard
        }
        What::Forget { session, id } => {
            let mut heard = done(ticket, forget(server, &session, &id).await);
            heard.extend(details(server, shared, session).await);
            heard
        }
        What::GoOn(go_on) => {
            let result = self::go_on(server, shared, &go_on).await;
            let failed = result.as_ref().err().filter(|stopped| !matches!(stopped, Stopped::ByPerson));
            let failed = failed.map(|stopped| stopped.why().words().to_owned());
            let mut heard = match (ticket, result) {
                (None, _) => Vec::new(),
                (Some(ticket), Ok(())) => vec![Heard::Update(Update::Done(ticket))],
                (ticket, Err(stopped)) => vec![refused(ticket, stopped.why())],
            };
            heard.extend(details(server, shared, go_on.session.clone()).await);
            heard.push(Heard::WentOn { session: go_on.session, id: go_on.id, failed, asked_for: ticket.is_some() });
            heard
        }
        What::Keep { session, note, stop } => {
            let mut heard = done(ticket, keep(server, &session, note.as_ref(), stop).await);
            heard.extend(details(server, shared, session).await);
            heard
        }
        What::Fork { session, before, agent } => match fork(server, &session, before.as_deref(), agent).await {
            Ok(info) => {
                let session = info.id.to_string();
                let forked = Update::Forked { ticket: asked_by(), session };
                vec![Heard::Incoming(Incoming::Info(info)), Heard::Update(forked)]
            }
            Err(error) => vec![refused(ticket, refusal(&error))],
        },
        What::Rewind { session, to, files, overwrite } => {
            match rewind(server, shared, &session, &to, files, overwrite).await {
                Ok(lost) if !lost.is_empty() => vec![refused(ticket, lost.why())],
                result => done(ticket, result),
            }
        }
        What::UndoRewind { session, overwrite } => match going_back::by_undo(server, &session).await {
            Ok(lost) if !shared.may_overwrite(&session, None, overwrite, &lost) => vec![refused(ticket, lost.why())],
            Ok(_) => {
                let cleared = server.revert_clear(&session).await;
                if cleared.is_ok() {
                    shared.went(&session);
                }
                done(ticket, cleared)
            }
            Err(error) => done::<()>(ticket, Err(error)),
        },
        What::Compact { session, id } => done(ticket, server.compact(&session, &id, None).await),
        What::Update { session, change } => done(ticket, server.write("PATCH", &at(&session, ""), Some(change)).await),
        What::Delete { session } => done(ticket, server.delete_session(&session).await),
        What::WorkIn { session, directory } => {
            let body = json!({"directory": directory});
            done(ticket, server.write("POST", &at(&session, "/move"), Some(body)).await)
        }
    }
}

// Writing without a session

const COMPOSE: &str = "/api/experimental/generate/text";
/// How long a model may write. OpenCode itself tries a provider again for about a minute and a half.
const COMPOSES: Duration = Duration::from_secs(150);
/// How far apart it is asked again while it knows no model.
const NO_MODEL: Duration = Duration::from_secs(1);

/// OpenCode offers the model no tools here, drops a call of one that it makes anyway, and stores nothing.
async fn compose(server: &Server, prompt: &str, model: Option<&ModelChoice>) -> Result<String, Refusal> {
    let mut body = json!({"prompt": prompt});
    if let Some(model) = model {
        body["model"] = translate::model_body(&translate::their_model(model));
    }
    let started = Instant::now();
    loop {
        let answer = server.plugin_request("POST", COMPOSE, Some(body.clone()), None, &[], Some(COMPOSES)).await;
        let (status, answer, _) = answer.map_err(|why| Refusal::Unsure(plain_text(&why)))?;
        match composed(status, answer.unwrap_or_default()) {
            // It knows no model until it has loaded its own settings, which this call has it do. In which folder they are, it
            // doesn't say, so nobody can ask whether it is done (`guard::is_loading`).
            Err(NotComposed::NoModel(_)) if started.elapsed() < guard::STARTING => sleep_async(NO_MODEL).await,
            Err(NotComposed::NoModel(why) | NotComposed::Failed(why)) => return Err(Refusal::Failed(why)),
            Err(NotComposed::NoSuchCall) => {
                return Err(Refusal::NotSupported(
                    "The overview can't be written here: a model can't write a text by itself on this computer.".into(),
                ));
            }
            Ok(text) => return Ok(text),
        }
    }
}

#[derive(Debug, PartialEq)]
enum NotComposed {
    /// The server has no such address: it is another version.
    NoSuchCall,
    NoModel(String),
    Failed(String),
}

fn composed(status: u16, mut answer: Value) -> Result<String, NotComposed> {
    if let (200, Value::String(text)) = (status, answer["data"]["text"].take()) {
        return Ok(text);
    }
    let said = answer["message"].as_str().map_or_else(
        || {
            let kind = match status {
                200..300 => WireKind::Shape("no text".into()),
                _ => WireKind::Status { status, tag: None, message: None },
            };
            format!("{}.", plain(&WireError::new("POST", COMPOSE, kind)))
        },
        str::to_owned,
    );
    Err(match (status, answer["_tag"].as_str()) {
        (404, Some("ModelNotFoundError")) | (503, Some("ServiceUnavailableError")) => NotComposed::NoModel(said),
        (404 | 405, _) => NotComposed::NoSuchCall,
        _ => NotComposed::Failed(said),
    })
}

// Reading

async fn fullness(server: &Server, session: String) -> Heard {
    let path = format!("/api/experimental/session/{session}/context/usage?topItems=1");
    let context = server.get(&path).await.map(|answer| context(&answer["data"]["window"]));
    Heard::Context { session, context }
}

async fn page(server: &Server, shared: &Shared, session: String, asked: u64, whole: bool) -> Vec<Heard> {
    // Before the messages: one that the agent reads in between stands among both then, and in neither the other way.
    let waiting = waiting(server, &session).await;
    let details = if whole { details(server, shared, session.clone()).await } else { None };
    let path = at(&session, &format!("/message?limit={PAGE}&order=desc"));
    let page = match messages(server, &path).await {
        Ok(messages) => Heard::Page { session: session.clone(), asked, messages },
        Err(error) => Heard::Incoming(Incoming::Failed(error)),
    };
    let queue = Heard::Queue { session: session.clone(), asked, waiting };
    let mut heard: Vec<Heard> = details.into_iter().chain([page, queue]).collect();
    if whole {
        heard.push(fullness(server, session).await);
    }
    heard
}

/// A page of messages, the oldest first, and where the one before it begins.
async fn messages(server: &Server, path: &str) -> Result<Messages, WireError> {
    // Files stay on the server. The client's own call for a page leaves out who wrote a message.
    let page = server.clone().with_media_refs().get(path).await?;
    let shape = || WireError::new("GET", path, WireKind::Shape("no list of messages in the reply".into()));
    let rows = page["data"].as_array().ok_or_else(shape)?;
    let users = rows.iter().filter(|row| row["type"] == "user");
    let authors = users.filter_map(|row| Some((row["id"].as_str()?.to_owned(), authors::named(&row["metadata"]))));
    let authors = authors.filter(|(_, author)| !author.is_unknown()).collect();
    let notices = rows.iter().filter(|row| row["type"] == "synthetic");
    let about =
        notices.filter_map(|row| Some((row["id"].as_str()?.to_owned(), authors::about(&row["metadata"])?))).collect();
    // The server names a next page behind the last one too.
    let older = page["cursor"]["next"].as_str().filter(|_| rows.len() >= PAGE).map(str::to_owned);
    // The client sorts them by time. The server doesn't: a reply that takes long to begin has an earlier time than what
    // comes before it. Its pages begin with the newest.
    let places: HashMap<&str, usize> =
        rows.iter().enumerate().filter_map(|(at, row)| Some((row["id"].as_str()?, at))).collect();
    let mut list = parse_messages(&page);
    list.sort_by_key(|message| Reverse(places.get(message.id()).copied()));
    Ok(Messages { list, authors, about, kinds: Kinds::of(rows), older })
}

async fn inbox(server: &Server, session: &str) -> Result<Vec<Value>, WireError> {
    let path = at(session, "/inbox");
    let mut answer = server.get(&path).await?;
    match answer["data"].take() {
        Value::Array(rows) => Ok(rows),
        _ => Err(WireError::new("GET", &path, WireKind::Shape("no list of messages in the reply".into()))),
    }
}

async fn waiting(server: &Server, session: &str) -> Result<Vec<Waiting>, WireError> {
    let rows = inbox(server, session).await?;
    let all: Vec<Waiting> = rows.iter().filter_map(translate::waiting).collect();
    // The agent reads those for the running turn first, whatever their place.
    let (now, queued) = all.into_iter().partition::<Vec<_>, _>(|waiting| waiting.when == types::agents::When::Now);
    Ok(now.into_iter().chain(queued).collect())
}

fn context(window: &Value) -> Context {
    let count = |key: &str| window[key].as_u64().unwrap_or(0);
    // The next call sends the last answer too.
    let used = count("measured") + count("lastOutput");
    Context { used, holds: Some(count("limit")).filter(|holds| *holds > 0) }
}

/// `None` when it couldn't be read: the next change of the session asks again.
/// The conversations and the newest threads. They are asked for apart, because the threads can be so many that they push
/// the conversations off a list of both. When older conversations don't load, the details of the newer ones still count.
async fn all_details(server: &Server) -> Result<Vec<Value>, WireError> {
    let mut all = Vec::new();
    let read = all_conversations(server, &mut all).await;
    if all.is_empty() {
        read?;
    }
    let known: HashSet<String> = all.iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect();
    let (newest, _) = some_sessions(server, "/api/session?archived=false&order=desc&limit=500").await?;
    all.extend(newest.into_iter().filter(|row| row["id"].as_str().is_some_and(|id| !known.contains(id))));
    Ok(all)
}

/// Reads every conversation that isn't archived into `all`, the newest first. After an error it has those before that.
async fn all_conversations(server: &Server, all: &mut Vec<Value>) -> Result<(), WireError> {
    let (newest, mut next) = some_sessions(server, SESSION_INDEX_PATH).await?;
    all.extend(newest);
    while let Some(cursor) = next {
        // The cursor stands for the rest of the question too.
        let path = format!("/api/session?limit={SESSION_INDEX_LIMIT}&cursor={}", encode(&cursor));
        let (older, further) = some_sessions(server, &path).await?;
        if further.as_ref() == Some(&cursor) {
            return Err(WireError::new("GET", &path, WireKind::Shape("the list of sessions has no end".into())));
        }
        all.extend(older);
        next = further;
    }
    Ok(())
}

/// The sessions of one answer, and where the next ones begin if there may be more.
async fn some_sessions(server: &Server, path: &str) -> Result<(Vec<Value>, Option<String>), WireError> {
    let mut answer = server.get(path).await?;
    let Value::Array(rows) = answer["data"].take() else {
        return Err(WireError::new("GET", path, WireKind::Shape("no list of sessions in the reply".into())));
    };
    let is_full = rows.len() >= SESSION_INDEX_LIMIT;
    let next = answer["cursor"]["next"].as_str().filter(|_| is_full).map(str::to_owned);
    if is_full && next.is_none() {
        return Err(WireError::new("GET", path, WireKind::Shape("a full list of sessions without a next one".into())));
    }
    Ok((rows, next))
}

/// How long another window may take to wake a session.
const AGAIN: Duration = Duration::from_secs(1);

async fn left_unread(
    server: &Server,
    computer: Option<&dyn Computer>,
    sessions: Vec<String>,
    since: Time,
) -> Result<Vec<(String, String)>, WireError> {
    let info = server.get("/api/info").await?;
    let pid = info["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok());
    let host = info["hostname"].as_str().unwrap_or_default();
    // Without that moment, a message that came just now can't be told from one that was left.
    let Some(started) = computer.zip(pid).and_then(|(computer, pid)| computer.started(pid, host)) else {
        return Ok(Vec::new());
    };
    let mut left = Vec::new();
    for session in sessions {
        let rows = inbox(server, &session).await?;
        if rows.is_empty() {
            continue;
        }
        let info = server.get(&at(&session, "")).await?;
        if let Some(message) = halts::left_unread(&info["data"], &rows, started, since) {
            left.push((session, message));
        }
    }
    Ok(left)
}

async fn details(server: &Server, shared: &Shared, session: String) -> Option<Heard> {
    let look = shared.look();
    let info = server.get(&at(&session, "")).await.ok()?;
    Some(Heard::Details { session, look, details: Details::of(&info["data"]) })
}

/// Whether the newest thing that sent the agent to work was the server itself, after a restart. `messages` are the last
/// ones, the newest first.
fn went_on_by_itself(messages: &[Value]) -> bool {
    let sent = messages.iter().find(|message| message["type"] == "user" || message["type"] == "synthetic");
    sent.is_some_and(is_restart)
}

/// The server's word to an agent that it goes on after a restart, as a message or as the event for it.
pub(crate) fn is_restart(message: &Value) -> bool {
    message["metadata"]["notice"] == "restart"
}

/// Why a message comes back that the server took and doesn't have.
const LOST: &str = "No agent has read it, and it isn't in the conversation any more. The computer's disk may be full.";

/// Why nothing can be done with a message that isn't in the queue any more.
async fn read_already(server: &Server, session: &str, message: &str) -> Option<Refusal> {
    match inbox(server, session).await {
        Ok(rows) if rows.iter().any(|row| row["id"] == *message) => None,
        Ok(_) => Some(Refusal::Changed("The agent has read this message already, or it was taken back.".into())),
        Err(error) => Some(refusal(&error)),
    }
}

// Changing

async fn start(server: &Server, shared: &Shared, new: New) -> Vec<Heard> {
    let (session, id) = (new.session.clone(), new.prompt.id.clone().expect("every message has one"));
    let mut made = Made::default();
    match create(server, shared, new, &mut made).await {
        Ok((info, looked, answers)) => {
            let told = [Incoming::Created(info, None), Incoming::PromptAccepted { session, id }];
            let told = told.map(Heard::Incoming).into_iter().chain(looked.map(Heard::Settings));
            told.chain(answers).collect()
        }
        Err(stopped) => {
            // When the answer got lost, the conversation or its message may be there, so all stays.
            let is_lost = matches!(&stopped, Stopped::Wire(error) if made.is_asked_for && !never_arrived(error));
            // Before anything is taken away, because the news of that says less about why the message didn't go.
            shared.say(match stopped {
                Stopped::Wire(error) => Heard::Incoming(Incoming::SendFailed { session: session.clone(), id, error }),
                stopped => Heard::NotSent { session: session.clone(), id, why: stopped.why() },
            });
            if is_lost { Vec::new() } else { take_away(server, &session, made).await.into_iter().collect() }
        }
    }
}

/// What was made for a first message.
#[derive(Default)]
struct Made {
    /// The project and the folder of a new worktree.
    worktree: Option<(String, String)>,
    /// The server was asked for the conversation, and has it.
    is_asked_for: bool,
    is_there: bool,
}

/// Takes away what was `made` for a first message that didn't go, unless somebody has used it since.
async fn take_away(server: &Server, session: &str, made: Made) -> Option<Heard> {
    if made.is_there && !(is_empty(server, session).await && server.delete_session(session).await.is_ok()) {
        return None;
    }
    let (project, directory) = made.worktree?;
    let others = format!("/api/session?directory={}&limit=1", crate::server::encode(&directory));
    if !has_none(server, &others, Instant::now() + guard::QUICK).await {
        return None;
    }
    let why = if files::has_no_commit_of_its_own(server, &directory).await {
        // Not by force, so the server refuses when a file was added or changed.
        plain(&server.remove_worktree_force(&project, &directory, false).await.err()?)
    } else {
        "It may have a commit that is on no branch".to_owned()
    };
    let why = why.trim_end_matches('.');
    let why = format!("The new separate copy {directory} (Git worktree) wasn't needed, but it is still there: {why}.");
    Some(refused(None, Refusal::Failed(why)))
}

/// The new session, and what else the window hears of it. Notes in `made` what is there when it fails.
async fn create(
    server: &Server,
    shared: &Shared,
    new: New,
    made: &mut Made,
) -> Result<(theirs::SessionInfo, Option<Looked>, Option<Heard>), Stopped> {
    let New { session, place, parent, title, permissions, mut prompt } = new;
    let id = prompt.id.clone().expect("every message has one");
    // Before anything is made, because a worktree takes its time. Only one of another branch can have agents of its own.
    let of_branch = matches!(&place, Place::NewWorktree { branch: Some(_), .. });
    if let Some(agent) = prompt.agent.as_ref().filter(|_| !of_branch) {
        let (Place::Folder(directory) | Place::NewWorktree { of: directory, .. }) = &place;
        guard::is_there(server, shared, directory, agent, &id).await?;
    }
    let directory = match place {
        Place::Folder(directory) => directory,
        Place::NewWorktree { of, branch } => {
            if let Some(mode) = permissions.filter(|_| !of_branch) {
                guard::for_new(server, shared, &of, mode, prompt.agent.as_deref(), &id).await?;
            }
            let place = server.resolve_location(&of).await?;
            let directory = server.create_worktree(&place.project_id, &of, branch.as_deref()).await?;
            made.worktree = Some((place.project_id.to_string(), directory.clone()));
            directory
        }
    };
    if let Some(agent) = prompt.agent.as_ref().filter(|_| of_branch) {
        guard::is_there(server, shared, &directory, agent, &id).await?;
    }
    let (mut looked, mut answers) = (None, None);
    let mut body = json!({"id": session, "location": {"directory": directory}});
    if let Some(parent) = &parent {
        body["parentID"] = parent.as_str().into();
    }
    // OpenCode names only what has no title.
    if let Some(title) = title {
        body["title"] = title.into();
    }
    if let Some(mode) = permissions {
        let (rules, now) = guard::for_new(server, shared, &directory, mode, prompt.agent.as_deref(), &id).await?;
        body["metadata"] = permissions::keep(&Value::Null, mode);
        body["permissions"] = rules.into();
        looked = Some(now);
    }
    // OpenCode takes its default agent for a session without one, and never says which that is. The window has to know it. A
    // thread isn't the person's to talk in, so that agent isn't meant for it.
    if parent.is_none() {
        let told = match &prompt.agent {
            Some(picked) => Answers::Agent(picked.to_string()),
            None => guard::agent_for_new(server, shared, &directory, &id).await?,
        };
        if let Answers::Agent(agent) = &told {
            prompt.agent = Some(agent.as_str().into());
        }
        answers = Some(Heard::Answers { directory: directory.clone(), answers: told });
    }
    if let Some(agent) = prompt.agent.take() {
        body["agent"] = agent.into();
    }
    if parent.is_none() {
        // Every window sees the conversation once it is made, so it is made when its first message can go. A thread can get
        // its model from its parent, which only the server knows.
        let named = prompt.model.as_ref().map(|model| (&*model.provider, &*model.id));
        may_go(shared, &id, has_model_in(server, shared, &directory, named, MODEL_SOON, &id).await)?;
    }
    if let Some(model) = prompt.model.take() {
        body["model"] = translate::model_body(&model);
    }
    if shared.is_stopped(&id) {
        return Err(Stopped::ByPerson);
    }
    made.is_asked_for = true;
    let created = server.write("POST", "/api/session", Some(body.clone())).await?;
    made.is_there = true;
    if created["data"]["location"]["directory"] != *directory {
        // A session with a parent begins in its parent's folder.
        server.move_session(&session, &directory).await?;
    }
    if permissions.is_none() && parent.is_some() {
        // It has its parent's rules, but not its parent's agent.
        looked = guard(server, shared, &session, None, None, Instant::now(), Some(&id)).await?;
    }
    if parent.is_some() {
        may_be_sent(server, shared, &session, &id).await?;
    }
    post(server, &session, &prompt).await?;
    stays_coordinator(server, &session, &prompt, body["agent"].as_str()).await;
    let info = server.get(&at(&session, "")).await?;
    Ok((parse_session(&info["data"]), looked, answers))
}

/// Whether certainly nothing was written in `session`. Every window sees it before its first message is there, so somebody
/// can have written in it from another one.
async fn is_empty(server: &Server, session: &str) -> bool {
    let end = Instant::now() + guard::QUICK;
    for rest in ["/inbox", "/message?limit=1"] {
        if !has_none(server, &at(session, rest), end).await {
            return false;
        }
    }
    true
}

/// Whether the server says for sure that the list at `path` is empty.
async fn has_none(server: &Server, path: &str, end: Instant) -> bool {
    let rows = guard::quick(server, "GET", path, None, end).await;
    rows.is_some_and(|rows| rows["data"].as_array().is_some_and(Vec::is_empty))
}

/// Sends what the user wrote, with a mark that says so. A shortcut has no place for one.
async fn post(server: &Server, session: &str, prompt: &TheirPrompt) -> Result<(), WireError> {
    let request = match server.prepare(session, prompt).await {
        Prepared::Prompt(body) => {
            let mut body: Value = serde_json::from_slice(&body).expect("the client makes it");
            authors::mark(&mut body);
            Prepared::Prompt(body.to_string().into_bytes())
        }
        command => command,
    };
    server.send_prepared(session, prompt, request).await.map(|_| ())
}

/// A command in the settings can name an agent, and OpenCode gives the session to that one before the command goes in. When
/// the message was for the Coordinator, the session goes back to it right away, because the main channel of a project is found
/// by that role. OpenCode looks who answers before each step, so at most the first one is the other agent's. When the server
/// doesn't answer in a moment, the session stays as it is and the window shows whose it is.
async fn stays_coordinator(server: &Server, session: &str, prompt: &TheirPrompt, agent: Option<&str>) {
    if prompt.command.is_none() || agent != Some(COORDINATOR) {
        return;
    }
    let end = Instant::now() + guard::QUICK;
    let Some(info) = guard::quick(server, "GET", &at(session, ""), None, end).await else { return };
    if info["data"]["agent"] != COORDINATOR {
        guard::quick(server, "POST", &at(session, "/agent"), Some(json!({"agent": COORDINATOR})), end).await;
    }
}

async fn send(
    server: &Server,
    shared: &Shared,
    session: &str,
    permissions: Option<PermissionMode>,
    prompt: &TheirPrompt,
    unnamed: bool,
) -> Result<Option<Looked>, Stopped> {
    // Also without a new mode: the settings may have changed since, and another agent may do other things.
    let id = prompt.id.as_deref().expect("every message has one");
    let agent = prompt.agent.as_deref();
    if let Some(info) = guard::quick(server, "GET", &at(session, ""), None, Instant::now() + guard::QUICK).await {
        let (info, directory) = (&info["data"], info["data"]["location"]["directory"].as_str());
        // It may have been switched off since the last message.
        if let (Some(agent), Some(directory)) = (agent.or(info["agent"].as_str()), directory) {
            guard::is_there(server, shared, directory, agent, id).await?;
        }
    }
    let looked = guard(server, shared, session, permissions, agent, Instant::now(), Some(id)).await?;
    // Before the message, because OpenCode's client leaves them out for one that waits.
    if let Some(agent) = &prompt.agent {
        server.switch_agent(session, agent).await?;
    }
    if let Some(model) = &prompt.model {
        server.switch_model(session, model).await?;
    }
    may_be_sent(server, shared, session, id).await?;
    if unnamed && prompt.agent.is_none() {
        name_agent(server, session).await;
        if shared.is_stopped(id) {
            return Err(Stopped::ByPerson);
        }
    }
    post(server, session, &TheirPrompt { agent: None, model: None, ..prompt.clone() }).await?;
    stays_coordinator(server, session, prompt, agent).await;
    Ok(looked)
}

/// The server copies a conversation with its agent, so another one is put in right after that. When that fails, the copy
/// goes again: with the Coordinator in it, it would be the project's main channel.
async fn fork(
    server: &Server,
    session: &str,
    before: Option<&str>,
    agent: Option<String>,
) -> Result<theirs::SessionInfo, WireError> {
    let info = server.fork_session(session, before).await?;
    let Some(agent) = agent else { return Ok(info) };
    let copy = info.id.to_string();
    if let Err(problem) = server.switch_agent(&copy, &agent).await {
        server.delete_session(&copy).await?;
        return Err(problem);
    }
    let info = server.get(&at(&copy, "")).await?;
    Ok(parse_session(&info["data"]))
}

/// Gives `session` the agent that OpenCode takes for it anyway, when it is a conversation of the person that has none. When
/// that can't be told in a moment, it stays as it is until the next message.
async fn name_agent(server: &Server, session: &str) {
    let end = Instant::now() + guard::QUICK;
    let Some(info) = guard::quick(server, "GET", &at(session, ""), None, end).await else { return };
    let info = &info["data"];
    // Whatever is shown under another one, such as a thread or the work on a task, isn't the person's.
    let is_own = info["parentID"].is_null() && Details::of(info).under.is_none();
    let Some(directory) = info["location"]["directory"].as_str().filter(|_| is_own && info["agent"].is_null()) else {
        return;
    };
    // An agent or a program can also begin one without saying whom it is for.
    let first = guard::quick(server, "GET", &at(session, "/message?limit=1&order=asc"), None, end).await;
    let Some(first) = first else { return };
    if matches!(authors::named(&first["data"][0]["metadata"]), Author::Agent(_) | Author::Program(_)) {
        return;
    }
    if let Some(agent) = guard::default_agent(server, directory, end).await {
        guard::quick(server, "POST", &at(session, "/agent"), Some(json!({"agent": agent})), end).await;
    }
}

fn labelled(mut body: Value, label: Option<String>) -> Value {
    if let Some(label) = label {
        body["description"] = label.into();
    }
    body
}

/// Ends what runs, and waits until it has ended.
async fn halt(server: &Server, session: &str) -> Result<(), WireError> {
    server.interrupt(session).await?;
    server.wait(session).await
}

/// Goes back, or returns the files that it would overwrite and does nothing.
async fn rewind(
    server: &Server,
    shared: &Shared,
    session: &str,
    to: &str,
    files: bool,
    overwrite: bool,
) -> Result<Lost, WireError> {
    // Also with `overwrite`: that is about the files that the person was told of, and more can have been changed since.
    let look = async || {
        if !files {
            return Ok::<_, WireError>(Lost::default());
        }
        let lost = going_back::by_rewind(server, session, to).await?;
        Ok(if shared.may_overwrite(session, Some(to), overwrite, &lost) { Lost::default() } else { lost })
    };
    // Before the agent is stopped, because a refusal does nothing. And after: what it wrote last is known only then.
    let runs = server.get("/api/session/active").await?["data"][session].is_object();
    let lost = if runs { Lost::default() } else { look().await? };
    if !lost.is_empty() {
        return Ok(lost);
    }
    if runs {
        halt(server, session).await?;
        let lost = look().await?;
        if !lost.is_empty() {
            return Ok(lost);
        }
    }
    let body = json!({"messageID": to, "files": files});
    server.write("POST", &at(session, "/revert/stage"), Some(body)).await?;
    shared.went(session);
    Ok(Lost::default())
}

/// Ends what runs, and takes back the messages `on_way` and those that tell the agent to go on.
async fn stop(
    server: &Server,
    ticket: Option<Ticket>,
    session: String,
    on_way: Vec<UserMessage>,
    going: Vec<String>,
) -> Vec<Heard> {
    let stopped = server.interrupt(&session).await;
    if on_way.is_empty() && going.is_empty() {
        return done(ticket, stopped);
    }
    match stopped {
        // It was to begin with one of them.
        Err(error) if error.is_session_not_found() => return done(ticket, Ok(())),
        Err(error) => return done::<()>(ticket, Err(error)),
        Ok(()) => {}
    }
    let waiting = match inbox(server, &session).await {
        Ok(rows) => rows,
        Err(error) => return done::<()>(ticket, Err(error)),
    };
    let mut heard = Vec::new();
    for id in going.iter().filter(|id| waiting.iter().any(|row| row["id"] == ***id)) {
        if let Err(error) = server.cancel_inbox(&session, id).await {
            return done::<()>(ticket, Err(error));
        }
    }
    // One that isn't there was never sent, or the agent has read it: then it stands in the conversation.
    for message in on_way.into_iter().filter(|message| waiting.iter().any(|row| row["id"] == *message.id)) {
        match server.cancel_inbox(&session, &message.id).await {
            Ok(()) => {
                let why = Refusal::Failed(guard::STOPPED.into());
                heard.push(Heard::TakenBack { session: session.clone(), message, why });
            }
            Err(error) => return heard.into_iter().chain(done::<()>(ticket, Err(error))).collect(),
        }
    }
    heard.extend(done(ticket, Ok(())));
    heard
}

async fn keep(server: &Server, session: &str, note: Option<&Note>, stop: bool) -> Result<(), WireError> {
    if stop {
        halt(server, session).await?;
    }
    let info = server.get(&at(session, "")).await?;
    let metadata = Note::put(&info["data"], note);
    if metadata == info["data"]["metadata"] || (note.is_none() && Note::of(&info["data"]).is_none()) {
        return Ok(());
    }
    server.write("PATCH", &at(session, ""), Some(json!({"metadata": metadata}))).await.map(|_| ())
}

/// Changes the note in `session`: `change` gets the one that is there and valid, and says what is there from now on, or
/// nothing when it can stay. The server takes the metadata only as a whole, so it is read right before.
async fn change_note(
    server: &Server,
    session: &str,
    change: impl FnOnce(&Value, Option<Note>) -> Result<Option<Note>, Stopped>,
) -> Result<(), Stopped> {
    let info = server.get(&at(session, "")).await?["data"].take();
    if let Some(note) = change(&info, Note::valid(&info))? {
        let metadata = Note::put(&info, Some(&note));
        server.write("PATCH", &at(session, ""), Some(json!({"metadata": metadata}))).await?;
    }
    Ok(())
}

fn only_wire(result: Result<(), Stopped>) -> Result<(), WireError> {
    match result {
        Err(Stopped::Wire(error)) => Err(error),
        Err(_) => unreachable!("only a call that goes on is stopped"),
        Ok(()) => Ok(()),
    }
}

/// `note` of the session `info`, or a new one, once the person didn't want it to go on `at` that moment.
fn stopped(info: &Value, note: Option<Note>, at: Time) -> Note {
    let busy = parse_session(info).busy.get().unwrap_or(0);
    let note = note.unwrap_or_else(|| Note { made: now().max(busy + 1), ..Note::default() });
    Note { later: None, stopped: Some(at), ..note }
}

/// Whichever window is about to tell `session` to go on, the person doesn't want that.
async fn mark_stopped(server: &Server, session: &str, moment: Time) -> Result<(), WireError> {
    only_wire(change_note(server, session, |info, note| Ok(Some(stopped(info, note, moment)))).await)
}

/// Another window that wrote at the same moment may have written over the mark.
async fn stays_marked(server: &Server, session: &str, moment: Time) -> Result<(), WireError> {
    sleep_async(WRITTEN).await;
    let info = server.get(&at(session, "")).await?["data"].take();
    // One that a run made old needs none: that run began before the stop, or somebody wants it.
    let is_gone = Note::of(&info).is_none() || Note::valid(&info).is_some_and(|note| note.stopped.is_none());
    if is_gone {
        mark_stopped(server, session, moment).await?;
    }
    Ok(())
}

async fn forget(server: &Server, session: &str, id: &str) -> Result<(), WireError> {
    let forget = |info: &Value, note: Option<Note>| {
        let note = note.filter(|note| note.later.as_ref().is_some_and(|later| later.id == id));
        Ok(note.map(|note| stopped(info, Some(note), now())))
    };
    only_wire(change_note(server, session, forget).await)
}

/// Whether the person, in whichever window, still wants what `go_on` is for. `before` is when they had stopped the session
/// as this began.
fn is_wanted(go_on: &GoOn, note: Option<&Note>, before: Option<Time>) -> bool {
    let stopped = note.and_then(|note| note.stopped);
    match &go_on.why {
        Why::Asked { over: Some(over) } => stopped.is_none_or(|stopped| over.contains(&stopped)),
        Why::Asked { over: None } => stopped.is_none() || stopped == before,
        Why::Later { .. } => note.and_then(|note| note.later.as_ref()).is_some_and(|later| later.id == go_on.id),
        Why::Restart(_) => stopped.is_none(),
    }
}

async fn go_on(server: &Server, shared: &Shared, go_on: &GoOn) -> Result<(), Stopped> {
    let GoOn { session, stop, id, model, waiting, why, failed } = go_on;
    // Whoever archives a conversation is done with it. Only when they ask for it does it go on.
    let is_done = |info: &Value| !matches!(why, Why::Asked { .. }) && !info["data"]["time"]["archived"].is_null();
    let info = server.get(&at(session, "")).await?;
    if is_done(&info) {
        return Err(Stopped::ByPerson);
    }
    let before = Note::valid(&info["data"]).and_then(|note| note.stopped);
    // Another window was faster. Its run must not be touched.
    let told = match server.get(&at(session, &format!("/message/{id}"))).await {
        Ok(_) => true,
        Err(error) if error.status() == Some(404) => false,
        Err(error) => return Err(error.into()),
    };
    let rows = inbox(server, session).await?;
    let waits = |id: &str| rows.iter().any(|row| row["id"] == *id);
    // Another window can also have had the message read that lay there.
    if told || waits(id) || waiting.as_ref().is_some_and(|message| !waits(message)) {
        return Ok(());
    }
    if *stop {
        halt(server, session).await?;
    }
    guard(server, shared, session, None, None, Instant::now(), Some(id)).await?;
    if let Some(model) = model {
        server.switch_model(session, model).await?;
    }
    let keep = |_: &Value, note: Option<Note>| {
        if !is_wanted(go_on, note.as_ref(), before) {
            return Err(Stopped::ByPerson);
        }
        Ok(match (why, note) {
            (Why::Asked { .. }, _) => None,
            (Why::Restart(new), _) => Some(Note::clone(new)),
            (Why::Later { tried }, Some(mut note)) => {
                let later = note.later.as_mut().filter(|later| later.tried.is_none());
                later.map(|later| later.tried = Some(*tried)).map(|()| note)
            }
            (Why::Later { .. }, None) => unreachable!("then it isn't wanted"),
        })
    };
    change_note(server, session, keep).await?;
    has_model(server, shared, session, model.as_ref(), MODEL_TRIES, id).await?;
    // The last thing before it is sent. When nobody can say what the person wants, nothing is sent.
    let info = server.get(&at(session, "")).await?;
    let note = Note::valid(&info["data"]);
    if shared.is_stopped(id) || is_done(&info) || !is_wanted(go_on, note.as_ref(), before) {
        return Err(Stopped::ByPerson);
    }
    match waiting {
        Some(first) => wake(server, session, first).await?,
        None => {
            let words = match failed {
                0 => GOES_ON.to_owned(),
                1 => "Goes on with its work. The first try didn't get through.".to_owned(),
                failed => format!("Goes on with its work. {failed} tries before that didn't get through."),
            };
            let body = json!({"id": id, "text": GO_ON, "description": words});
            server.write("POST", &at(session, "/synthetic"), Some(body)).await?;
        }
    }
    Ok(())
}

/// Has `session` go to work on a `message` that lies unread in its inbox. OpenCode does that when such a message comes to the
/// running turn out of the queue, so one that isn't there goes there first. To interrupt the session and let it go on would
/// do it too, but also end what another window has just woken.
async fn wake(server: &Server, session: &str, message: &str) -> Result<(), WireError> {
    let rows = inbox(server, session).await?;
    let Some(row) = rows.iter().find(|row| row["id"] == *message) else { return Ok(()) };
    let mut done = Ok(());
    if row["delivery"] == "steer" {
        done = server.set_delivery(session, message, Delivery::Queue).await;
    }
    // Another window can do the same at the same time, and then one of these is refused. What counts is that it is read.
    done = done.and(server.set_delivery(session, message, Delivery::Steer).await);
    match done {
        Err(error) if inbox(server, session).await?.iter().any(|row| row["id"] == *message) => {
            // The other one may be between the two.
            sleep_async(AGAIN).await;
            let is_there = inbox(server, session).await?.iter().any(|row| row["id"] == *message);
            if is_there { Err(error) } else { Ok(()) }
        }
        _ => Ok(()),
    }
}

/// Waits until the server can work on the person's `message`. When it has no model although it has loaded the folder, the
/// message is sent all the same, and the server says why it can't be answered.
async fn may_be_sent(server: &Server, shared: &Shared, session: &str, message: &str) -> Result<(), Stopped> {
    may_go(shared, message, has_model(server, shared, session, None, MODEL_SOON, message).await)
}

/// The same with what came of the wait for a model.
fn may_go(shared: &Shared, message: &str, model: Result<(), Stopped>) -> Result<(), Stopped> {
    match model {
        Err(stopped @ (Stopped::Starting | Stopped::ByPerson)) => Err(stopped),
        // When the server can't be asked, it doesn't take the message either.
        _ if shared.is_stopped(message) => Err(Stopped::ByPerson),
        _ => Ok(()),
    }
}

/// Waits until the server has the model that `session` goes on with: `model`, or its own, or the default one. It has none
/// before it has loaded the folder, and for a moment while it loads its plugins again. A run that begins then fails and
/// isn't tried again. `tries` is how often a server that has loaded the folder is asked. `message` waits for this.
async fn has_model(
    server: &Server,
    shared: &Shared,
    session: &str,
    model: Option<&ModelRef>,
    tries: usize,
    message: &str,
) -> Result<(), Stopped> {
    let info = server.get(&at(session, "")).await?["data"].take();
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    let own = &info["model"];
    let named = model.map(|model| (&*model.provider, &*model.id));
    let named = named.or_else(|| Some((own["providerID"].as_str()?, own["id"].as_str()?)));
    has_model_in(server, shared, directory, named, tries, message).await
}

/// The same for the model `named` by its provider and its id, or the default one, in `directory`.
async fn has_model_in(
    server: &Server,
    shared: &Shared,
    directory: &str,
    named: Option<(&str, &str)>,
    tries: usize,
    message: &str,
) -> Result<(), Stopped> {
    let query = location_query(Some(directory));
    let mut loading = Loading::new(shared, directory, Some(message));
    let mut tried = 0;
    loop {
        if shared.is_stopped(message) {
            return Err(Stopped::ByPerson);
        }
        let there = match named {
            Some((provider, id)) => {
                let models = server.get_ready(&format!("/api/model{query}")).await?;
                let mut models = models["data"].as_array().into_iter().flatten();
                models.any(|model| model["providerID"] == *provider && model["id"] == *id)
            }
            None => server.get_ready(&format!("/api/model/default{query}")).await?["data"].is_object(),
        };
        if there {
            return Ok(());
        }
        if guard::is_loading(server, directory).await? {
            loading.wait().await?;
            continue;
        }
        tried += 1;
        if tried >= tries {
            let what = named.map_or("any model".into(), |(provider, id)| format!("the model {provider}/{id}"));
            return Err(Stopped::Model(what));
        }
        sleep_async(TRY_AGAIN).await;
    }
}

async fn requeue(
    server: &Server,
    shared: &Shared,
    ticket: Option<Ticket>,
    session: String,
    change: Requeue,
    runs: bool,
) -> Vec<Heard> {
    let end = |touched| Heard::Requeued { session: session.clone(), touched };
    let rows = match inbox(server, &session).await {
        Ok(rows) => rows,
        Err(error) => return vec![end(false), refused(ticket, refusal(&error))],
    };
    let rows: Vec<Value> = rows.into_iter().filter(|row| row["type"] == "user").collect();
    let Some(again) = requeued(rows, change) else {
        let why = "The messages that wait have changed since: the agent may have read one.";
        return vec![end(false), refused(ticket, Refusal::Changed(why.into()))];
    };
    // All are taken out before the first goes back in, so the agent can't read them in the wrong order. One that it read
    // in between isn't added a second time, because the server knows its id.
    let mut out = Vec::new();
    let mut failed = None;
    for row in again {
        match server.cancel_inbox(&session, row["id"].as_str().unwrap_or_default()).await {
            Ok(()) => out.push(row),
            Err(error) => {
                if !never_arrived(&error) {
                    // It may be out.
                    out.push(row);
                }
                failed = Some(error);
                break;
            }
        }
    }
    let mut heard = vec![end(!out.is_empty())];
    let mut woke = false;
    for row in &out {
        // The person may have stopped the agent since.
        let wakes = runs && !shared.is_halted(&session);
        woke |= wakes;
        let body = Some(prompt_again(row, wakes));
        if let Err(error) = put_back(server, &session, body).await {
            // It's nowhere now, so it goes back to the person.
            let (session, message, why) = (session.clone(), lost(row), refusal(&error));
            heard.push(Heard::TakenBack { session, message, why });
            failed = Some(error);
        }
    }
    if woke && shared.is_halted(&session) {
        // One went back just before that, and the agent began with it.
        if let Err(error) = server.interrupt(&session).await {
            heard.push(refused(None, refusal(&error)));
        }
    }
    heard.push(match failed {
        None => return heard.into_iter().chain(done::<()>(ticket, Ok(()))).collect(),
        // Some of them are changed or in another place by now.
        Some(error) if !out.is_empty() => refused(ticket, Refusal::Unsure(plain(&error))),
        Some(error) => refused(ticket, refusal(&error)),
    });
    heard
}

/// The message `row` of the inbox, with the content of its files.
fn lost(row: &Value) -> UserMessage {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let files = row["payload"]["files"].as_array().into_iter().flatten().map(|file| Attachment {
        name: text(&file["name"]),
        mime: text(&file["mime"]),
        data: file["data"].as_str().map(str::to_owned),
    });
    let files = files.collect();
    let by = authors::named(&row["payload"]["metadata"]);
    UserMessage { id: text(&row["id"]), created: None, text: text(&row["payload"]["text"]), files, by }
}

/// Adds a message that was taken out. The server adds none twice, so it's tried again when the connection broke.
async fn put_back(server: &Server, session: &str, body: Option<Value>) -> Result<(), WireError> {
    let mut tries = 0;
    loop {
        match server.write("POST", &at(session, "/prompt"), body.clone()).await {
            Err(error) if error.status().is_none() && tries < PUT_BACK => {
                tries += 1;
                sleep_async(TRY_AGAIN).await;
            }
            result => return result.map(|_| ()),
        }
    }
}

/// Those of `rows` that have to be added again, in their new order and with their new text. `None` when `change` was made
/// from other messages.
fn requeued(mut rows: Vec<Value>, change: Requeue) -> Option<Vec<Value>> {
    let place = |rows: &[Value], id: &str| rows.iter().position(|row| row["id"] == *id);
    match change {
        Requeue::Text { message, text } => {
            let mut again = rows.split_off(place(&rows, &message)?);
            let payload = again[0]["payload"].as_object_mut()?;
            payload.insert("text".into(), text.into());
            // They say where in the old text something stood.
            for list in ["files", "agents", "skills"] {
                let entries = payload.get_mut(list).and_then(Value::as_array_mut).into_iter().flatten();
                entries.filter_map(Value::as_object_mut).for_each(|entry| {
                    entry.remove("mention");
                });
            }
            if let Some(metadata) = payload.get_mut("metadata").and_then(Value::as_object_mut) {
                metadata.remove("displayText");
            }
            Some(again)
        }
        Requeue::Order(ids) => {
            let known: HashSet<&str> = rows.iter().filter_map(|row| row["id"].as_str()).collect();
            let named: HashSet<&str> = ids.iter().map(String::as_str).collect();
            if known != named || ids.len() != rows.len() {
                return None;
            }
            let ordered: Vec<Value> =
                ids.iter().map(|id| rows[place(&rows, id).expect("checked above")].clone()).collect();
            let same = ordered.iter().zip(&rows).take_while(|(new, old)| new["id"] == old["id"]).count();
            Some(ordered.into_iter().skip(same).collect())
        }
    }
}

/// The message `row` of the inbox as it is sent. `runs`: the agent works, so it may be woken for it.
fn prompt_again(row: &Value, runs: bool) -> Value {
    let mut body = row["payload"].clone();
    body["id"] = row["id"].clone();
    body["delivery"] = row["delivery"].clone();
    body["resume"] = runs.into();
    if !runs {
        body["metadata"][halts::RESTS] = true.into();
    } else if let Some(metadata) = body["metadata"].as_object_mut() {
        metadata.remove(halts::RESTS);
    }
    // Not by `[]`, which would add an empty entry.
    for file in body.get_mut("files").and_then(Value::as_array_mut).into_iter().flatten() {
        let (mime, data) = (file["mime"].take(), file["data"].take());
        let uri = format!("data:{};base64,{}", mime.as_str().unwrap_or_default(), data.as_str().unwrap_or_default());
        let file = file.as_object_mut().expect("a file is an object");
        file.remove("mime");
        file.remove("data");
        file.insert("uri".into(), uri.into());
    }
    body
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn in_a_browser_a_lost_answer_is_not_taken_for_a_message_that_was_not_sent() {
        let broken = |kind| WireError::new("POST", "/api/session/s/prompt", kind);
        let lost = broken(WireKind::Unreachable("connection failed".into()));
        assert!(certainly_failed(&lost, false) && !certainly_failed(&lost, true));
        let read = WireError::new("GET", "/api/session/s/inbox", WireKind::Unreachable("connection failed".into()));
        assert!(certainly_failed(&read, true), "nothing was to be written");
        let refused = broken(WireKind::Status { status: 400, tag: None, message: None });
        assert!(certainly_failed(&refused, false) && certainly_failed(&refused, true));
    }

    /// What a server of version 2.6.7 answered, and one that doesn't have the call.
    #[test]
    fn a_server_that_can_write_no_text_is_told_from_one_that_failed() {
        assert_eq!(composed(200, json!({"data": {"text": "It stands."}})), Ok("It stands.".into()));
        let unknown =
            json!({"_tag": "ModelNotFoundError", "providerID": "a", "modelID": "b", "message": "Model not found: a/b"});
        assert_eq!(composed(404, unknown), Err(NotComposed::NoModel("Model not found: a/b".into())));
        let none = json!({"_tag": "ServiceUnavailableError", "message": "No model specified"});
        assert_eq!(composed(503, none), Err(NotComposed::NoModel("No model specified".into())));
        for (status, answer) in [(404, Value::Null), (404, json!({"_tag": "NotFound"})), (405, Value::Null)] {
            assert_eq!(composed(status, answer), Err(NotComposed::NoSuchCall));
        }
        let limit = json!({"_tag": "ProviderRequestError", "reason": "rate_limit", "message": "Usage limit reached", "status": 429});
        assert_eq!(composed(502, limit), Err(NotComposed::Failed("Usage limit reached".into())));
        assert_eq!(
            composed(200, json!({"data": {}})),
            Err(NotComposed::Failed(
                "The answer can't be read. This window and the part of the app that runs the agents may be of different versions.".into()
            ))
        );
    }

    fn row(id: &str) -> Value {
        json!({"id": id, "type": "user", "delivery": "queue", "payload": {"text": id}})
    }

    fn ids(rows: Option<Vec<Value>>) -> Option<Vec<String>> {
        rows.map(|rows| rows.iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect())
    }

    #[test]
    fn only_what_stands_behind_a_change_is_added_again() {
        let order = |order: &[&str]| {
            let order = Requeue::Order(order.iter().map(|id| (*id).to_owned()).collect());
            ids(requeued(vec![row("a"), row("b"), row("c")], order))
        };
        assert_eq!(order(&["a", "c", "b"]).unwrap(), ["c", "b"]);
        assert_eq!(order(&["a", "b", "c"]).unwrap(), [""; 0]);
        for changed in [&["a", "b"][..], &["a", "b", "d"], &["a", "b", "b"], &["a", "b", "c", "c"]] {
            assert_eq!(order(changed), None, "{changed:?}");
        }
        let text = |id: &str| Requeue::Text { message: id.into(), text: "new".into() };
        let again = requeued(vec![row("a"), row("b"), row("c")], text("b")).unwrap();
        assert_eq!(
            (again[0]["payload"]["text"].as_str(), again[1]["payload"]["text"].as_str()),
            (Some("new"), Some("c"))
        );
        assert!(requeued(vec![row("a")], text("b")).is_none());
    }

    /// The status of an answer that never comes.
    const HANGS: u16 = 0;

    /// A server that answers each request with what `answer` says about its first line, or breaks off. Returns what it was
    /// asked.
    pub(crate) fn played(
        answer: impl Fn(usize, &str) -> Option<(u16, Value)> + Send + 'static,
    ) -> (Server, Arc<std::sync::Mutex<Vec<String>>>) {
        heard_by(move |count, words, _| answer(count, words))
    }

    /// The same for one that looks at what it's sent.
    fn heard_by(
        answer: impl Fn(usize, &str, &Value) -> Option<(u16, Value)> + Send + 'static,
    ) -> (Server, Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server::new(&format!("http://{}", listener.local_addr().unwrap()));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let told = asked.clone();
        std::thread::spawn(move || {
            let mut hanging = Vec::new();
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let (mut first, mut length) = (String::new(), 0);
                if reader.read_line(&mut first).is_err() || first.is_empty() {
                    continue;
                }
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(size) = line.to_lowercase().strip_prefix("content-length:") {
                        length = size.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body = serde_json::from_slice::<Value>(&body).unwrap_or_default();
                let id = body["id"].as_str().map(str::to_owned);
                let words = first.split(' ').take(2).map(str::to_owned).chain(id).collect::<Vec<_>>().join(" ");
                let mut told = told.lock().unwrap();
                told.push(words.clone());
                let answer = answer(told.len(), &words, &body);
                if matches!(answer, Some((HANGS, _))) {
                    hanging.push(reader);
                    continue;
                }
                if let Some((status, body)) = answer {
                    let body = body.to_string();
                    let head = "content-type: application/json\r\nconnection: close";
                    let answer =
                        format!("HTTP/1.1 {status} X\r\n{head}\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                    // Who asked hangs up when it is too much.
                    reader.get_mut().write_all(answer.as_bytes()).ok();
                }
            }
        });
        (server, asked)
    }

    /// Puts b before a, and returns what was said until the command was answered.
    fn reorder(server: Server) -> Vec<Update> {
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        let change = Requeue::Order(vec!["b".into(), "a".into()]);
        calls(Call { ticket: Some(Ticket(1)), what: What::Requeue { session: "s".into(), change, runs: true } });
        let mut told = Vec::new();
        let first = heard.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(matches!(first, Heard::Requeued { .. }), "the queue is read again, however it ended");
        loop {
            let update = match heard.recv_timeout(Duration::from_secs(20)).unwrap() {
                Heard::Update(update) => update,
                Heard::TakenBack { session, message: UserMessage { id, text, files, .. }, why } => {
                    Update::NotSent { session, message: id, text, files, why }
                }
                _ => continue,
            };
            let last = matches!(update, Update::Done(_) | Update::Refused { .. });
            told.push(update);
            if last {
                return told;
            }
        }
    }

    #[test]
    fn a_request_that_is_gone_says_why_that_can_be() {
        let gone = json!({"_tag": "PermissionNotFoundError", "message": "Permission request not found"});
        for (status, why, known) in [(404, Some(GONE), Some(false)), (500, None, None)] {
            let gone = gone.clone();
            let (server, asked) = played(move |_, _| Some((status, gone.clone())));
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            for answer in [Answer::Once, Answer::Answers(json!({"color": "red"})), Answer::Dismiss] {
                let what =
                    What::Answer { session: "s".into(), request: "r".into(), directory: None, answer, changes: false };
                calls(Call { ticket: Some(Ticket(1)), what });
                let next = || heard.recv_timeout(Duration::from_secs(20)).unwrap();
                let Heard::Answered { taken, .. } = next() else { panic!("it says what became of it") };
                assert_eq!(taken, known);
                let Heard::Update(Update::Refused { why: said, .. }) = next() else { panic!("it was refused") };
                match why {
                    Some(why) => assert_eq!(said.words(), why),
                    None => assert_eq!(said.words(), "Permission request not found", "the server's own sentence"),
                }
            }
            assert_eq!(asked.lock().unwrap().len(), 3);
        }
    }

    /// A folder where the agent `careful` may not edit, and a session `s` in it that says what it was created with.
    pub(crate) fn careful(words: &str) -> Option<(u16, Value)> {
        let deny = json!([{"action": "edit", "resource": "*", "effect": "deny"}]);
        let agents = json!([{"id": "build", "permissions": []}, {"id": "careful", "permissions": deny}]);
        let plugins = json!([{"id": "opencode.config.agent", "state": {"status": "active"}}]);
        let path = words.split(' ').nth(1).unwrap().split('?').next().unwrap();
        let answer = match path {
            "/api/plugin" => json!({"data": plugins}),
            "/api/agent" => json!({"data": agents}),
            "/api/config" => json!([]),
            "/api/fs/list" => json!({"data": []}),
            _ => json!({"data": thread()}),
        };
        Some((200, answer))
    }

    /// The person picks no agent. OpenCode takes one, and the session has to say which.
    #[test]
    fn a_conversation_names_the_agent_that_opencode_takes_and_no_answer_holds_it_up() {
        let is = |words: &str, path: &str| words.split(['?', ' ']).nth(1) == Some(path);
        // What of it isn't answered, or how else, and whether the session has the agent.
        for (trouble, parent, named) in [
            (None, None, true),
            (None, Some("p"), false),
            (Some(("/api/agent", Some((HANGS, Value::Null)))), None, false),
            (Some(("/api/config", Some((HANGS, Value::Null)))), None, false),
            (Some(("/api/fs/list", Some((HANGS, Value::Null)))), None, false),
            (Some(("/api/plugin", Some((HANGS, Value::Null)))), None, false),
            (Some(("/api/plugin", Some((200, json!({"data": []}))))), None, false),
            (Some(("/api/agent", None)), None, false),
            (Some(("/api/agent", Some((500, Value::Null)))), None, false),
            (Some(("/api/agent", Some((200, json!({"data": []}))))), None, false),
        ] {
            let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
            let (kept, wrong) = (bodies.clone(), trouble.clone());
            let (server, asked) = heard_by(move |_, words, body| {
                if words.starts_with("POST /api/session") {
                    kept.lock().unwrap().push((words.split(' ').nth(1).unwrap().to_owned(), body.clone()));
                }
                if let Some((path, answer)) = &wrong
                    && is(words, path)
                {
                    return answer.clone();
                }
                let mut plain = thread();
                (plain["parentID"], plain["metadata"], plain["agent"]) = (Value::Null, Value::Null, Value::Null);
                let data = match words.split(['?', ' ']).nth(1).unwrap() {
                    "/api/agent" => json!([{"id": "lead", "mode": "primary", "permissions": []}]),
                    "/api/model/default" => json!({"id": "m"}),
                    "/api/session/s/prompt" => json!({"id": "m"}),
                    "/api/plugin" | "/api/config" => return careful(words),
                    _ => plain,
                };
                Some((200, json!({"data": data})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
            let (place, parent) = (Place::Folder("/work".into()), parent.map(str::to_owned));
            let new = New { session: "s".into(), place, parent, title: None, permissions: None, prompt };
            let began = Instant::now();
            calls(Call { ticket: None, what: What::Start(Box::new(new)) });
            let told = loop {
                match heard.recv_timeout(Duration::from_secs(20)).unwrap() {
                    Heard::Loads { .. } => {}
                    told => break told,
                }
            };
            assert!(matches!(told, Heard::Incoming(Incoming::Created(..))), "{trouble:?}");
            // One that loads for ever holds it up for as long as any message.
            let loads = matches!(&trouble, Some(("/api/plugin", Some((200, _)))));
            // Settings that name nobody who is there stay so.
            let is_settled = matches!(&trouble, Some(("/api/agent", Some((200, _)))));
            let most = match (loads, is_settled) {
                (true, _) => guard::STARTING,
                (_, true) => Duration::from_secs(1),
                _ => Duration::from_secs(3),
            } + Duration::from_millis(900);
            assert!(began.elapsed() < most, "{trouble:?} {:?}", began.elapsed());
            let bodies = bodies.lock().unwrap();
            let of = |path: &str| bodies.iter().filter(|(asked, _)| asked == path).collect::<Vec<_>>();
            let agent = if named { json!("lead") } else { Value::Null };
            assert_eq!((of("/api/session").len(), of("/api/session/s/prompt").len()), (1, 1), "{trouble:?}");
            assert_eq!(of("/api/session")[0].1["agent"], agent, "{trouble:?} {:?}", asked.lock().unwrap());
        }
    }

    /// Right after the start of a computer everything takes its time, or fails once.
    #[test]
    fn a_new_conversation_gets_its_agent_from_a_slow_server_too() {
        let is = |words: &str, path: &str| words.split(['?', ' ']).nth(1) == Some(path);
        let build = json!({"data": [{"id": "build", "mode": "primary"}]});
        // How the first two answers about something are.
        for (path, first) in [
            ("/api/plugin", Some((HANGS, Value::Null))),
            ("/api/plugin", Some((503, Value::Null))),
            ("/api/plugin", Some((200, json!({"data": []})))),
            ("/api/agent", Some((500, Value::Null))),
            ("/api/agent", None),
            // The settings are there, but not yet in the agents.
            ("/api/agent", Some((200, build))),
            ("/api/config", Some((500, Value::Null))),
            ("/api/fs/list", None),
        ] {
            let case = format!("{path} {first:?}");
            let (kept, count) = (Arc::new(std::sync::Mutex::new(Vec::new())), Arc::new(std::sync::Mutex::new(0)));
            let bodies = kept.clone();
            let (server, _) = heard_by(move |_, words, body| {
                if words.starts_with("POST") && is(words, "/api/session") {
                    kept.lock().unwrap().push(body["agent"].clone());
                }
                if is(words, path) {
                    let mut count = count.lock().unwrap();
                    *count += 1;
                    // One that hangs takes the whole of its time.
                    if *count <= if matches!(first, Some((HANGS, _))) { 1 } else { 2 } {
                        return first.clone();
                    }
                }
                let data = match words.split(['?', ' ']).nth(1).unwrap() {
                    "/api/agent" => json!([{"id": "lead", "mode": "primary", "permissions": []}]),
                    "/api/config" => return Some((200, json!([{"info": {"default_agent": "lead"}}]))),
                    "/api/model/default" | "/api/session/s/prompt" => json!({"id": "m"}),
                    "/api/plugin" | "/api/fs/list" => return careful(words),
                    _ => json!({"id": "s", "location": {"directory": "/work"}}),
                };
                Some((200, json!({"data": data})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
            let place = Place::Folder("/work".into());
            let new = New { session: "s".into(), place, parent: None, title: None, permissions: None, prompt };
            calls(Call { ticket: None, what: What::Start(Box::new(new)) });
            loop {
                match heard.recv_timeout(Duration::from_secs(20)).unwrap() {
                    Heard::Incoming(Incoming::Created(..)) => break,
                    Heard::Loads { .. } => {}
                    _ => panic!("{case}: it wasn't created"),
                }
            }
            assert_eq!(*bodies.lock().unwrap(), [json!("lead")], "{case}");
        }
    }

    /// Picked for a new conversation, picked for one that is there, and the one that it has.
    #[test]
    fn a_message_whose_agent_is_missing_goes_nowhere() {
        let prompt = |agent: Option<&str>| {
            let agent = agent.map(|agent| agent.into());
            TheirPrompt { id: Some("m".into()), text: "Go".into(), agent, ..TheirPrompt::default() }
        };
        let place = Place::Folder("/work".into());
        let gone = prompt(Some("gone"));
        let new =
            New { session: "s".into(), place, parent: None, title: None, permissions: None, prompt: gone.clone() };
        let send = |prompt: TheirPrompt| {
            let prompt = Box::new(prompt);
            What::Send { session: "s".into(), permissions: None, prompt, unnamed: false }
        };
        for what in [What::Start(Box::new(new)), send(gone), send(prompt(None))] {
            let (server, asked) = played(|_, words| match words.split(['?', ' ']).nth(1).unwrap() {
                "/api/session/s" => {
                    Some((200, json!({"data": {"id": "s", "agent": "gone", "location": {"directory": "/work"}}})))
                }
                _ => careful(words),
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            calls(Call { ticket: None, what });
            let told = loop {
                match heard.recv_timeout(Duration::from_secs(20)).unwrap() {
                    Heard::Loads { .. } => {}
                    told => break told,
                }
            };
            let Heard::NotSent { why, .. } = told else { panic!("it was sent") };
            assert!(why.words().contains("\"gone\" isn't there"), "{why:?}");
            assert!(!asked.lock().unwrap().iter().any(|words| words.starts_with("POST")));
        }
    }

    /// Otherwise it would stand there without a message for as long as that takes, and somebody could write in it.
    #[test]
    fn a_conversation_is_only_made_when_its_first_message_can_go() {
        for stops in [false, true] {
            let looks = std::sync::atomic::AtomicUsize::new(0);
            let (waits, is_waiting) = channel();
            let (server, asked) = played(move |_, words| match words.split(['?', ' ']).nth(1).unwrap() {
                "/api/model/default" => {
                    waits.send(()).ok();
                    let is_there = looks.fetch_add(1, std::sync::atomic::Ordering::Relaxed) > 2;
                    Some((200, json!({"data": if is_there { json!({"id": "m"}) } else { Value::Null }})))
                }
                "/api/session" | "/api/session/s" | "/api/session/s/prompt" => {
                    Some((200, json!({"data": {"id": "s", "location": {"directory": "/work"}}})))
                }
                "/api/agent" => Some((200, json!({"data": [{"id": "careful", "mode": "primary"}]}))),
                _ => careful(words),
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
            let place = Place::Folder("/work".into());
            let new = New { session: "s".into(), place, parent: None, title: None, permissions: None, prompt };
            calls(Call { ticket: None, what: What::Start(Box::new(new)) });
            is_waiting.recv_timeout(Duration::from_secs(20)).unwrap();
            if stops {
                let message = UserMessage { id: "m".into(), ..UserMessage::default() };
                let (on_way, going) = (vec![message], Vec::new());
                calls(Call { ticket: None, what: What::Stop { session: "s".into(), on_way, going, mark: None } });
            }
            let told = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            assert_eq!(matches!(told, Heard::NotSent { .. }), stops);
            let asked = asked.lock().unwrap();
            let made = asked.iter().position(|words| words.starts_with("POST /api/session "));
            let looked = asked.iter().rposition(|words| words.contains("/api/model/default")).unwrap();
            assert!(if stops { made.is_none() } else { looked < made.unwrap() }, "{asked:?}");
            assert!(!asked.iter().any(|words| words.starts_with("DELETE")), "{asked:?}");
        }
    }

    /// It is there for every window before its first message is, and somebody can write in it from another one.
    #[test]
    fn a_conversation_whose_first_message_fails_goes_only_when_it_is_empty() {
        let (one, none) = (json!([row("a")]), json!([]));
        for (messages, inbox, goes) in [
            (Some(none.clone()), Some(none.clone()), true),
            (Some(one.clone()), Some(none.clone()), false),
            (Some(none.clone()), Some(one), false),
            // Nobody knows.
            (None, Some(none.clone()), false),
            (Some(none), None, false),
        ] {
            let case = format!("{messages:?} {inbox:?}");
            let (tells, is_told) = channel();
            let (goes_first, first) = channel();
            let (server, asked) = played(move |_, words| {
                if words.starts_with("DELETE") {
                    goes_first.send(is_told.recv_timeout(Duration::from_secs(5)).is_err()).unwrap();
                }
                let rows = |rows: &Option<Value>| {
                    Some(rows.as_ref().map_or((500, Value::Null), |rows| (200, json!({"data": rows}))))
                };
                match words.split(['?', ' ']).nth(1).unwrap() {
                    "/api/session/s/prompt" => Some((400, json!({"message": "No."}))),
                    "/api/session/s/message" => rows(&messages),
                    "/api/session/s/inbox" => rows(&inbox),
                    "/api/session" | "/api/session/s" => {
                        Some((200, json!({"data": {"id": "s", "location": {"directory": "/work"}}})))
                    }
                    "/api/model/default" => Some((200, json!({"data": {"id": "m"}}))),
                    "/api/agent" => Some((200, json!({"data": [{"id": "careful", "mode": "primary"}]}))),
                    _ => careful(words),
                }
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
            let place = Place::Folder("/work".into());
            let new = New { session: "s".into(), place, parent: None, title: None, permissions: None, prompt };
            calls(Call { ticket: None, what: What::Start(Box::new(new)) });
            let told = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(matches!(told, Heard::Incoming(Incoming::SendFailed { .. })), "{case}");
            tells.send(()).unwrap();
            until_done(&mut calls, &heard);
            assert_eq!(first.try_recv().ok(), goes.then_some(false), "the window hears why before the end: {case}");
            let asked = asked.lock().unwrap();
            assert_eq!(asked.iter().any(|words| words.starts_with("DELETE")), goes, "{case} {asked:?}");
        }
    }

    /// The server says yes to taking a message out of the queue, also when the agent read it a moment before.
    #[test]
    fn a_message_that_the_agent_reads_meanwhile_is_not_taken_back() {
        for (status, taken_back) in [(200, false), (404, true), (500, true)] {
            let (server, _) = played(move |_, words| match words.split(['?', ' ']).nth(1).unwrap() {
                "/api/session/s/inbox" => Some((200, json!({"data": [{"id": "m"}]}))),
                "/api/session/s/inbox/m" => Some((204, Value::Null)),
                "/api/session/s/message/m" => Some((status, json!({"data": {"id": "m", "type": "user"}}))),
                _ => careful(words),
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            calls(Call { ticket: Some(Ticket(1)), what: What::Withdraw { session: "s".into(), message: "m".into() } });
            let told = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            let right = match told {
                Heard::Update(Update::Done(Ticket(1))) => taken_back,
                Heard::Update(Update::Refused { ticket: Ticket(1), why: Refusal::Changed(_) }) => !taken_back,
                _ => false,
            };
            assert!(right, "{status}");
        }
    }

    /// It can stand further up than the page that was read, when much was said while nobody listened.
    #[test]
    fn only_the_server_says_that_a_message_is_lost() {
        for (status, waits, wanted) in [(200, false, ""), (404, true, ""), (404, false, "lost"), (500, false, "unsure")]
        {
            let (server, _) = played(move |_, words| match words.split(['?', ' ']).nth(1).unwrap() {
                "/api/session/s/message/m" => Some((status, json!({"data": {"id": "m", "type": "user"}}))),
                "/api/session/s/inbox" => {
                    Some((200, json!({"data": if waits { json!([{"id": "m"}]) } else { json!([]) }})))
                }
                _ => careful(words),
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let message = UserMessage { id: "m".into(), text: "Paint it".into(), ..UserMessage::default() };
            calls(Call { ticket: None, what: What::Lost { session: "s".into(), message } });
            let told = match heard.recv_timeout(Duration::from_secs(if wanted.is_empty() { 1 } else { 20 })) {
                Ok(Heard::Lost { message, why: Refusal::Failed(_), .. }) if message.text == "Paint it" => "lost",
                Ok(Heard::Lost { why: Refusal::Unsure(_), .. }) => "unsure",
                Ok(_) => "something else",
                Err(_) => "",
            };
            assert_eq!(told, wanted, "{status} {waits}");
        }
    }

    /// Waits until everything that session `s` was to do is done, and returns what was told meanwhile.
    fn until_done(calls: &mut Calls, heard: &Receiver<Heard>) -> Vec<Heard> {
        let (ticket, what) = (Some(Ticket(9)), What::Withdraw { session: "s".into(), message: "none".into() });
        calls(Call { ticket, what });
        let mut told = Vec::new();
        loop {
            match heard.recv_timeout(Duration::from_secs(20)).unwrap() {
                Heard::Update(Update::Refused { ticket: Ticket(9), .. }) => return told,
                other => told.push(other),
            }
        }
    }

    /// Only the branch says which agents are there. A worktree that turns out to be for nothing doesn't stay.
    #[test]
    fn a_new_worktree_has_the_agents_of_its_branch_and_goes_when_it_is_not_used() {
        let (yes, no) = (Some((204, Value::Null)), |why: &str| Some((400, json!({"data": {"message": why}}))));
        for (agent, others, made, commits, removed, is_sent, goes) in [
            ("branch", json!([]), true, "0\n", yes.clone(), true, false),
            ("nowhere", json!([]), true, "0\n", yes.clone(), false, true),
            ("nowhere", json!([]), true, "0\n", no("It has files."), false, true),
            // A commit that is on no branch would be lost, and when Git says nothing, there may be one.
            ("nowhere", json!([]), true, "1\n", yes.clone(), false, false),
            ("nowhere", json!([]), true, "fatal: no", yes.clone(), false, false),
            // Somebody works there already.
            ("nowhere", json!([{"id": "t"}]), true, "0\n", yes.clone(), false, false),
            // Nobody knows whether the conversation is there.
            ("branch", json!([]), false, "0\n", yes, false, false),
        ] {
            let case = format!("{agent} {others} {made} {commits} {removed:?}");
            let why = match (commits, &removed) {
                ("0\n", Some((400, _))) => Some("It has files."),
                ("0\n", _) => None,
                _ => Some("It may have a commit that is on no branch."),
            };
            let (server, asked) = heard_by(move |_, words, body| {
                let (method, path) = words.split_once(' ').unwrap();
                let data = match (method, path.split(['?', ' ']).next().unwrap()) {
                    ("GET", "/api/location") => {
                        let project = json!({"id": "p", "directory": "/work", "canonical": "/work"});
                        return Some((200, json!({"directory": "/work", "project": project})));
                    }
                    ("POST", "/api/worktree") => json!({"directory": "/new"}),
                    ("POST", "/api/shell") => {
                        assert!(path.contains("new"), "{path}");
                        json!({"id": "sh", "status": "exited"})
                    }
                    ("GET", "/api/shell/sh/output") => json!({"output": commits}),
                    ("DELETE", "/api/shell/sh") => return Some((204, Value::Null)),
                    ("DELETE", "/api/worktree") => {
                        assert_eq!(*body, json!({"projectID": "p", "directory": "/new", "force": false}));
                        return removed.clone();
                    }
                    ("GET", "/api/session") => others.clone(),
                    ("POST", "/api/session") if !made => return None,
                    ("GET", "/api/agent") if path.contains("new") => {
                        json!([{"id": "branch", "mode": "primary", "permissions": []}])
                    }
                    (_, "/api/session" | "/api/session/s") => {
                        json!({"id": "s", "location": {"directory": "/new"}})
                    }
                    (_, "/api/model/default" | "/api/session/s/prompt") => json!({"id": "m"}),
                    _ => return careful(words),
                };
                Some((200, json!({"data": data})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let (id, agent) = (Some("m".into()), Some(agent.into()));
            let prompt = TheirPrompt { id, text: "Go".into(), agent, ..TheirPrompt::default() };
            let place = Place::NewWorktree { of: "/work".into(), branch: Some("lamps".into()) };
            let permissions = Some(PermissionMode::AcceptEdits);
            let new = New { session: "s".into(), place, parent: None, title: None, permissions, prompt };
            calls(Call { ticket: None, what: What::Start(Box::new(new)) });
            let told = until_done(&mut calls, &heard);
            let sent = told.iter().any(|told| matches!(told, Heard::Incoming(Incoming::PromptAccepted { .. })));
            let asked = asked.lock().unwrap();
            assert_eq!(sent, is_sent, "{case} {asked:?}");
            assert_eq!(asked.iter().any(|words| words.starts_with("DELETE /api/worktree")), goes, "{case} {asked:?}");
            let said = told.iter().find_map(|told| match told {
                Heard::Update(Update::Problem(why)) => Some(why.as_str()),
                _ => None,
            });
            let why = why.map(|why| {
                format!("The new separate copy /new (Git worktree) wasn't needed, but it is still there: {why}")
            });
            assert_eq!(said, why.as_deref(), "{case}");
        }
    }

    /// The person can try that again with what waits now, unlike what went wrong.
    #[test]
    fn a_message_that_was_read_meanwhile_is_told_from_one_that_can_not_be_changed() {
        for (message, is_changed) in [("Pending input cannot change to steer: msg_a", true), ("No.", false)] {
            let kind = WireKind::Status { status: 409, tag: None, message: Some(message.into()) };
            let why = refusal(&WireError::new("POST", "/api/session/s/inbox", kind));
            assert_eq!(matches!(why, Refusal::Changed(_)), is_changed, "{why:?}");
        }
    }

    /// It gets the agent just before the message, unless it isn't the person's own or the server doesn't say in time.
    #[test]
    fn a_conversation_without_an_agent_gets_it_with_the_next_message() {
        let plain = json!({"location": {"directory": "/work"}});
        let with = |key: &str, value: Value| {
            let mut info = plain.clone();
            info[key] = value;
            info
        };
        let by_agent = json!([{"metadata": {"sessionOrigin": {"sessionID": "ses_maker"}}}]);
        let hangs = Some((HANGS, Value::Null));
        for (info, first, unanswered, named) in [
            (plain.clone(), json!([]), None, true),
            (plain.clone(), json!([{"metadata": {"projectile-committing-by": "user"}}]), None, true),
            (with("agent", json!("lead")), json!([]), None, false),
            (with("parentID", json!("ses_a")), json!([]), None, false),
            (with("metadata", json!({"projectile-committing-parent": "ses_a"})), json!([]), None, false),
            (plain.clone(), by_agent, None, false),
            (plain.clone(), json!([]), Some(("/api/plugin", Some((200, json!({"data": []}))))), false),
            (plain.clone(), json!([]), Some(("/api/session/s/message", None)), false),
            (plain.clone(), json!([]), Some(("/api/agent", hangs.clone())), false),
            (plain.clone(), json!([]), Some(("/api/config", hangs.clone())), false),
            // It may have worked: the message goes all the same.
            (plain.clone(), json!([]), Some(("/api/session/s/agent", hangs.clone())), true),
        ] {
            let case = format!("{info} {first} {unanswered:?}");
            let (server, asked) = played(move |_, words| {
                let path = words.split(['?', ' ']).nth(1).unwrap();
                if let Some((_, answer)) = unanswered.as_ref().filter(|(wrong, _)| *wrong == path) {
                    return answer.clone();
                }
                let data = match path {
                    "/api/session/s" => info.clone(),
                    "/api/session/s/message" => first.clone(),
                    "/api/agent" => json!([{"id": "lead", "mode": "primary", "permissions": []}]),
                    "/api/model/default" | "/api/session/s/prompt" => json!({"id": "m"}),
                    "/api/session/s/agent" => return Some((204, Value::Null)),
                    _ => return careful(words),
                };
                Some((200, json!({"data": data})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
            let what = What::Send { session: "s".into(), permissions: None, prompt: prompt.into(), unnamed: true };
            let began = Instant::now();
            calls(Call { ticket: None, what });
            heard.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(began.elapsed() < Duration::from_millis(1800), "{case} {:?}", began.elapsed());
            let asked = asked.lock().unwrap();
            let posts =
                asked.iter().filter(|words| words.starts_with("POST")).map(|words| words.split(' ').nth(1).unwrap());
            let agent = named.then_some("/api/session/s/agent");
            let all = agent.into_iter().chain(["/api/session/s/prompt"]).collect::<Vec<_>>();
            assert_eq!(posts.collect::<Vec<_>>(), all, "{case}");
        }
    }

    /// It has the mode and the rules of its parent, but not its parent's agent.
    fn thread() -> Value {
        let rules = json!([{"action": "*", "resource": "*", "effect": "allow"}]);
        json!({"id": "s", "parentID": "p", "agent": "careful", "location": {"directory": "/work"},
            "permissions": rules, "metadata": permissions::keep(&Value::Null, PermissionMode::FullAccess)})
    }

    #[test]
    fn a_thread_gets_what_is_known_about_its_agent_before_anything_is_asked() {
        let (server, asked) = played(|_, words| careful(words));
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        let mut look = |begun: Begun| {
            asked.lock().unwrap().clear();
            let what = What::Guard { session: "s".into(), since: Instant::now(), begun };
            calls(Call { ticket: None, what });
            let guarded = |heard: Heard| matches!(heard, Heard::Guarded { problem: None, .. });
            while !guarded(heard.recv_timeout(Duration::from_secs(20)).unwrap()) {}
            asked.lock().unwrap().clone()
        };
        look(Begun::Known);
        let asked = look(Begun::Now(thread()));
        assert_eq!(asked[0], "PATCH /api/session/s", "{asked:?}");
        assert!(asked.len() > 3, "it is checked afterwards: {asked:?}");
    }

    /// It began while no window listened, and only its first message says who made it.
    #[test]
    fn a_session_that_an_agent_made_unheard_gets_the_mode_that_its_rules_are_from() {
        let denied = json!({"action": "shell", "resource": "*", "effect": "deny"});
        let full = Value::from(permissions::rules(PermissionMode::FullAccess, std::slice::from_ref(&denied)));
        let origin = json!({"sessionOrigin": {"sessionID": "ses_maker"}});
        for (first, has_mode, adopts) in
            [(origin.clone(), true, true), (origin, false, false), (json!({}), true, false)]
        {
            let full = full.clone();
            let changes = Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = changes.clone();
            let (server, _) = heard_by(move |_, words, body| {
                if words.starts_with("PATCH") {
                    kept.lock().unwrap().push(body.clone());
                }
                let mut made = thread();
                (made["parentID"], made["metadata"], made["permissions"]) = (Value::Null, Value::Null, full.clone());
                let answer = match words {
                    "GET /api/session/s" => made,
                    "GET /api/session/s/message?limit=1&order=asc" => json!([{"metadata": first}]),
                    "GET /api/session/ses_maker" if has_mode => thread(),
                    "GET /api/session/ses_maker" => made,
                    _ => return careful(words),
                };
                Some((200, json!({"data": answer})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let what = What::Guard { session: "s".into(), since: Instant::now(), begun: Begun::Unheard };
            calls(Call { ticket: None, what });
            assert!(matches!(
                heard.recv_timeout(Duration::from_secs(20)).unwrap(),
                Heard::Guarded { problem: None, .. }
            ));
            let changes = changes.lock().unwrap();
            assert_eq!(!changes.is_empty(), adopts, "{changes:?}");
            // The maker's agent may not use the shell, and this one couldn't either until now.
            let keeps = |change: &Value| change["permissions"].as_array().is_some_and(|all| all.contains(&denied));
            assert!(changes.first().is_none_or(keeps), "{changes:?}");
            // Nor may it edit, which its own agent may not. That comes with the mode, not after it.
            let own = json!({"action": "edit", "resource": "*", "effect": "deny"});
            let has = |change: &Value| change["permissions"].as_array().is_some_and(|all| all.contains(&own));
            assert!(changes.first().is_none_or(has), "{changes:?}");
        }
    }

    /// OpenCode has no models for a moment while it loads its plugins again. A run that begins then fails for good.
    #[test]
    fn work_goes_on_only_when_the_server_has_a_model_for_it() {
        let model = |id: &str| json!({"providerID": "p", "id": id});
        for (own, other) in [(Value::Null, None), (model("m"), None), (model("gone"), Some("m"))] {
            let count = std::sync::atomic::AtomicUsize::new(0);
            let session = own.clone();
            let said = Arc::new(std::sync::Mutex::new(Value::Null));
            let kept = said.clone();
            let (server, asked) = heard_by(move |_, words, body| {
                if words.contains("/synthetic") {
                    *kept.lock().unwrap() = body["description"].clone();
                }
                let path = words.split(' ').nth(1).unwrap().split('?').next().unwrap();
                let looks = || count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 2;
                let data = match path {
                    "/api/session/s/message/m" => {
                        return Some((404, json!({"_tag": "MessageNotFoundError", "message": ""})));
                    }
                    "/api/session/s" => json!({"id": "s", "model": session, "location": {"directory": "/work"}}),
                    "/api/model/default" => {
                        if looks() {
                            json!({"providerID": "p", "id": "m"})
                        } else {
                            Value::Null
                        }
                    }
                    "/api/model" => {
                        if looks() {
                            json!([{"providerID": "p", "id": "m"}])
                        } else {
                            json!([])
                        }
                    }
                    _ => json!([]),
                };
                Some((200, json!({"data": data})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let other = other.map(|id| {
                translate::their_model(&types::ModelChoice { provider: "p".into(), id: id.into(), effort: None })
            });
            let go_on = GoOn {
                session: "s".into(),
                stop: false,
                id: "m".into(),
                model: other,
                waiting: None,
                why: Why::Asked { over: None },
                failed: 2,
            };
            calls(Call { ticket: None, what: What::GoOn(Box::new(go_on)) });
            while !matches!(heard.recv_timeout(Duration::from_secs(20)).unwrap(), Heard::WentOn { failed: None, .. }) {}
            let asked = asked.lock().unwrap();
            let looks = asked.iter().filter(|asked| asked.starts_with("GET /api/model")).count();
            assert_eq!(looks, 3, "{own} {asked:?}");
            let at = |words: &str| asked.iter().rposition(|asked| asked.contains(words)).expect("it was asked");
            assert!(at("/api/model") < at("/synthetic"), "{asked:?}");
            let said = said.lock().unwrap().clone();
            assert_eq!(said, "Goes on with its work. 2 tries before that didn't get through.");
        }
    }

    /// The server doesn't show files outside the session's folder, and says nothing of what would change in some others.
    #[test]
    fn a_file_that_can_not_be_compared_is_named_and_does_not_hold_the_answer_up() {
        let file = |path: &str, patch: Value| json!({"file": path, "patch": patch});
        let files = json!([file("/etc/hosts", "@@ -1 +1 @@\n-a\n+b\n".into()), file("a.md", Value::Null)]);
        let row = json!([{"id": "p", "action": "edit", "metadata": {"files": files}}]);
        let (server, asked) = played(move |_, words| match words {
            "GET /api/session/s/permission" => Some((200, json!({"data": row}))),
            _ => careful(words),
        });
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        calls(Call { ticket: None, what: What::Approval { session: "s".into(), id: "p".into(), is_new: true } });
        let Heard::Approval { rest, .. } = heard.recv_timeout(Duration::from_secs(20)).unwrap() else { panic!() };
        assert_eq!(rest.found.uncompared, ["/etc/hosts", "a.md"]);
        let (session, request, answer) = ("s".into(), "p".into(), Answer::Once);
        calls(Call { ticket: None, what: What::Answer { session, request, directory: None, answer, changes: true } });
        assert!(matches!(
            heard.recv_timeout(Duration::from_secs(20)).unwrap(),
            Heard::Answered { taken: Some(true), .. }
        ));
        assert_eq!(asked.lock().unwrap().last().unwrap(), "POST /api/session/s/permission/p/reply");
    }

    #[test]
    fn a_file_that_is_too_large_to_compare_does_not_hold_the_answer_up() {
        let files = json!([{"file": "a.md", "patch": "@@ -1 +1 @@\n-a\n+b\n"}]);
        let row = json!([{"id": "p", "action": "edit", "sessionID": "s", "metadata": {"files": files}}]);
        let (server, asked) = played(move |_, words| match words.split('?').next().unwrap() {
            "GET /api/session/s/permission" | "GET /api/permission/request" => Some((200, json!({"data": row}))),
            "GET /api/fs/read/a.md" => Some((200, "a".repeat(files::LARGEST + 1).into())),
            _ => careful(words),
        });
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        calls(Call { ticket: None, what: What::Approval { session: "s".into(), id: "p".into(), is_new: true } });
        let Heard::Approval { rest, .. } = heard.recv_timeout(Duration::from_secs(20)).unwrap() else { panic!() };
        assert_eq!(rest.found.uncompared, ["a.md"]);
        for answer in [Answer::Once, Answer::Always, Answer::Anyway] {
            let (session, request) = ("s".into(), "p".into());
            let what = What::Answer { session, request, directory: None, answer, changes: true };
            calls(Call { ticket: None, what });
            let told = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(matches!(told, Heard::Answered { taken: Some(true), .. }));
        }
        assert_eq!(asked.lock().unwrap().iter().filter(|asked| asked.starts_with("POST")).count(), 3);
    }

    /// OpenCode may show a change in a way that this app doesn't know. Who saw the file as the agent asked needs no more.
    #[test]
    fn a_file_that_nobody_touched_since_the_agent_asked_was_not_changed_whatever_the_change_says() {
        for is_new in [true, false] {
            let files = json!([{"file": "a.md", "patch": "@@ -1 +1 @@\n-other\n+b\n"}]);
            let row = json!([{"id": "p", "action": "edit", "sessionID": "s", "metadata": {"files": files}}]);
            let (server, _) = played(move |_, words| match words.split('?').next().unwrap() {
                "GET /api/session/s/permission" => Some((200, json!({"data": row}))),
                "GET /api/fs/read/a.md" => Some((200, "a".into())),
                _ => careful(words),
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            calls(Call { ticket: None, what: What::Approval { session: "s".into(), id: "p".into(), is_new } });
            heard.recv_timeout(Duration::from_secs(20)).unwrap();
            let (session, request, answer) = ("s".into(), "p".into(), Answer::Once);
            let what = What::Answer { session, request, directory: None, answer, changes: true };
            calls(Call { ticket: None, what });
            let told = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(matches!(told, Heard::Answered { taken: Some(taken), .. } if taken == is_new));
        }
    }

    #[test]
    fn a_late_answer_says_why_it_was_not_taken() {
        let (server, asked) = played(|count, _| match count {
            1 => Some((200, json!({"output": {"waits": [], "denied": []}}))),
            2 => Some((400, json!({"message": "This was answered already."}))),
            _ => Some((400, json!({"message": "RPC is unavailable: projectile-committing.tasks"}))),
        });
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        let mut answer = || {
            let what = What::AnswerLate { request: "per_1".into(), allow: true };
            calls(Call { ticket: Some(Ticket(1)), what });
            let next = || heard.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(matches!(next(), Heard::AnsweredLate { .. }));
            next()
        };
        assert!(matches!(answer(), Heard::Overdue(_)));
        assert!(matches!(heard.recv_timeout(Duration::from_secs(20)).unwrap(), Heard::Update(Update::Done(Ticket(1)))));
        for why in ["This was answered already.", NO_TASKS] {
            let Heard::Update(Update::Refused { why: said, .. }) = answer() else { panic!("it was refused") };
            assert_eq!(said.words(), why);
        }
        assert_eq!(asked.lock().unwrap()[0], "POST /api/rpc/projectile-committing.tasks/answer");
    }

    /// It has no model, and then one. The person stops the agent in between.
    #[test]
    fn work_that_was_stopped_while_it_waits_for_a_model_does_not_go_on() {
        let is_there = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let now = is_there.clone();
        let (server, asked) = played(move |_, words| {
            let path = words.split(' ').nth(1).unwrap().split('?').next().unwrap();
            let is_there = now.load(std::sync::atomic::Ordering::Relaxed);
            Some(match path {
                "/api/session/s/message/m" => (404, json!({"_tag": "MessageNotFoundError", "message": ""})),
                "/api/session/s/inbox" => (200, json!({"data": []})),
                "/api/model/default" => (200, json!({"data": is_there.then(|| json!({"id": "m"}))})),
                _ => return careful(words),
            })
        });
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        let go_on = GoOn {
            session: "s".into(),
            stop: false,
            id: "m".into(),
            model: None,
            waiting: None,
            why: Why::Asked { over: None },
            failed: 0,
        };
        calls(Call { ticket: Some(Ticket(1)), what: What::GoOn(Box::new(go_on)) });
        while !asked.lock().unwrap().iter().any(|asked| asked.contains("/api/model/default")) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (session, on_way, going) = ("s".into(), Vec::new(), vec!["m".into()]);
        calls(Call { ticket: Some(Ticket(2)), what: What::Stop { session, on_way, going, mark: None } });
        is_there.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut answers = Vec::new();
        while answers.len() < 2 {
            match heard.recv_timeout(Duration::from_secs(20)).unwrap() {
                Heard::Update(update) => answers.push(update),
                Heard::WentOn { failed, .. } => assert_eq!(failed, None, "that is no failure to try again after"),
                _ => {}
            }
        }
        let why = Refusal::Failed(guard::STOPPED.into());
        assert_eq!(answers, [Update::Refused { ticket: Ticket(1), why }, Update::Done(Ticket(2))]);
        let asked = asked.lock().unwrap();
        assert!(!asked.iter().any(|asked| asked.contains("/synthetic")), "{asked:?}");
    }

    /// A session `s` that says what was written into it last, except that `loses` of the first writes are gone. Returns what
    /// it was asked, too.
    fn remembering(note: Value, loses: usize) -> (Server, Arc<std::sync::Mutex<Vec<String>>>) {
        let metadata = std::sync::Mutex::new((json!({crate::halts::NOTE: note}), 0));
        heard_by(move |_, words, body| {
            let path = words.split(' ').nth(1).unwrap().split('?').next().unwrap();
            let mut metadata = metadata.lock().unwrap();
            if words.starts_with("PATCH") && body["metadata"].is_object() {
                metadata.1 += 1;
                if metadata.1 > loses {
                    metadata.0 = body["metadata"].clone();
                }
            }
            let data = match path {
                "/api/session/s/message/m" => {
                    return Some((404, json!({"_tag": "MessageNotFoundError", "message": ""})));
                }
                "/api/session/s" => json!({"id": "s", "location": {"directory": "/work"}, "metadata": metadata.0}),
                "/api/model/default" => json!({"id": "m"}),
                _ => json!([]),
            };
            Some((200, json!({"data": data})))
        })
    }

    #[test]
    fn a_stop_that_another_window_wrote_over_is_written_again() {
        for (loses, writes) in [(0, 1), (1, 2)] {
            let restart = json!({"session": "s", "made": 5, "restart": true});
            let (server, asked) = remembering(restart, loses);
            let (mut calls, heard) = connect(server.clone(), None, Arc::new(|| {}));
            let (session, on_way, going) = ("s".into(), Vec::new(), Vec::new());
            calls(Call { ticket: Some(Ticket(1)), what: What::Stop { session, on_way, going, mark: Some(77) } });
            let told = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(matches!(told, Heard::Update(Update::Done(Ticket(1)))));
            assert_eq!(asked.lock().unwrap().iter().filter(|asked| asked.starts_with("PATCH")).count(), writes);
            let info = opencode_kit::async_task::block_on_fast(server.get("/api/session/s")).unwrap();
            assert_eq!(Note::of(&info["data"]).unwrap().stopped, Some(77));
        }
    }

    /// What the session's note says, why it is told to go on, and whether it is.
    #[test]
    fn nothing_is_sent_or_written_once_another_window_said_no() {
        let note = |more: Value| {
            let mut note = json!({"session": "s", "made": 5, "restart": true});
            note.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            note
        };
        let (stopped, later) = (json!({"stopped": 50}), json!({"later": {"at": 9, "id": "m"}}));
        let other = json!({"later": {"at": 9, "id": "another"}});
        let restart = || Why::Restart(Box::new(Note { made: 6, restart: true, ..Note::default() }));
        for (says, why, goes) in [
            (json!({}), restart(), true),
            (stopped.clone(), restart(), false),
            (later, Why::Later { tried: 8 }, true),
            (json!({}), Why::Later { tried: 8 }, false),
            (other, Why::Later { tried: 8 }, false),
            // Whoever asks for it after a stop wants it. One that came before the stop, and only waited, is over.
            (stopped.clone(), Why::Asked { over: Some(vec![50]) }, true),
            (stopped.clone(), Why::Asked { over: Some(vec![40]) }, false),
            (stopped.clone(), Why::Asked { over: Some(Vec::new()) }, false),
            (stopped, Why::Asked { over: None }, true),
            (json!({}), Why::Asked { over: Some(vec![40]) }, true),
        ] {
            let (server, asked) = remembering(note(says.clone()), 0);
            let writes = goes && !matches!(why, Why::Asked { .. });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let (session, id) = ("s".into(), "m".into());
            let go_on = GoOn { session, stop: false, id, model: None, waiting: None, why, failed: 0 };
            calls(Call { ticket: None, what: What::GoOn(Box::new(go_on)) });
            while !matches!(heard.recv_timeout(Duration::from_secs(20)).unwrap(), Heard::WentOn { .. }) {}
            let asked = asked.lock().unwrap();
            assert_eq!(asked.iter().any(|asked| asked.contains("/synthetic")), goes, "{says} {asked:?}");
            assert_eq!(asked.iter().any(|asked| asked.starts_with("PATCH")), writes, "{says} {asked:?}");
        }
    }

    #[test]
    fn the_latest_conversation_is_one_with_an_id() {
        for (rows, latest) in [(json!([{"id": "ses_a"}]), Some("ses_a")), (json!([{}]), None), (json!([]), None)] {
            let (server, _) = played(move |_, _| Some((200, json!({"data": rows}))));
            assert_eq!(crate::Opencode::new(server).latest_session("/work").unwrap().as_deref(), latest);
        }
    }

    /// A server that just started has neither plugins nor models. How long that takes depends on the computer.
    #[test]
    fn a_message_waits_as_long_as_the_server_is_starting() {
        // With and without a permission mode, whose rules need the plugins too.
        for permissions in [None, Some(PermissionMode::AskFirst)] {
            // It gets there, it never does, and the person doesn't want to wait.
            for (seconds, stops) in [(4, false), (60, false), (60, true)] {
                let began = Instant::now();
                let (server, asked) = played(move |_, words| {
                    let path = words.split(' ').nth(1).unwrap().split('?').next().unwrap();
                    let is_there = began.elapsed() >= Duration::from_secs(seconds);
                    let mut plain = thread();
                    (plain["metadata"], plain["parentID"]) = (Value::Null, Value::Null);
                    let data = match path {
                        "/api/plugin" if !is_there => json!([]),
                        "/api/model/default" => is_there.then(|| json!({"id": "m"})).into(),
                        "/api/session/s" => plain,
                        "/api/session/s/inbox" => json!([]),
                        "/api/session/s/prompt" => json!({"id": "m"}),
                        _ => return careful(words),
                    };
                    Some((200, json!({"data": data})))
                });
                let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
                let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
                calls(Call {
                    ticket: None,
                    what: What::Send { session: "s".into(), permissions, prompt: prompt.into(), unnamed: false },
                });
                let next = || heard.recv_timeout(Duration::from_secs(20)).unwrap();
                assert!(matches!(next(), Heard::Loads { directory, loads: true } if directory == "/work"));
                if stops {
                    let message = UserMessage { id: "m".into(), ..UserMessage::default() };
                    let what = What::Stop { session: "s".into(), on_way: vec![message], going: Vec::new(), mark: None };
                    calls(Call { ticket: None, what });
                }
                assert!(matches!(next(), Heard::Loads { directory, loads: false } if directory == "/work"));
                let why = match next() {
                    Heard::NotSent { why, .. } => Some(why.words().to_owned()),
                    Heard::Incoming(Incoming::PromptAccepted { .. }) => None,
                    _ => panic!("nothing became of the message"),
                };
                let is_sent = asked.lock().unwrap().iter().any(|asked| asked.contains("/prompt"));
                match (stops, why) {
                    (true, why) => assert_eq!((why.as_deref(), is_sent), (Some(guard::STOPPED), false)),
                    (false, None) => assert!(is_sent && seconds == 4 && began.elapsed() >= Duration::from_secs(4)),
                    (false, Some(why)) => {
                        assert!(why.contains("still starting") && !is_sent && seconds == 60, "{why}");
                    }
                }
            }
        }
    }

    /// Somebody waits for the answer to it, so it goes out after a while whether there is a model or not.
    #[test]
    fn a_message_waits_a_moment_for_a_model_and_is_sent_all_the_same() {
        for (looks, most) in [(2, 3), (usize::MAX, MODEL_SOON)] {
            let count = std::sync::atomic::AtomicUsize::new(0);
            let (server, asked) = played(move |_, words| {
                if !words.contains("/api/model/default") {
                    return careful(words);
                }
                let is_there = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= looks;
                Some((200, json!({"data": if is_there { json!({"id": "m"}) } else { Value::Null }})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
            calls(Call {
                ticket: None,
                what: What::Send { session: "s".into(), permissions: None, prompt: prompt.into(), unnamed: false },
            });
            heard.recv_timeout(Duration::from_secs(20)).unwrap();
            let asked = asked.lock().unwrap();
            assert_eq!(asked.iter().filter(|asked| asked.contains("/api/model")).count(), most, "{asked:?}");
            let at = |words: &str| asked.iter().rposition(|asked| asked.contains(words)).expect("it was asked");
            assert!(at("/api/model") < at("/prompt"), "{asked:?}");
        }
    }

    /// What stands only in a file that can't be read now is known from before.
    #[test]
    fn an_adopted_session_gets_what_was_known_about_its_agent_when_the_settings_can_not_be_read() {
        let is_broken = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let broken = is_broken.clone();
        let changes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = changes.clone();
        let (server, _) = heard_by(move |_, words, body| {
            if words.starts_with("PATCH") {
                kept.lock().unwrap().push(body.clone());
            }
            let mut made = thread();
            (made["parentID"], made["metadata"]) = (Value::Null, Value::Null);
            made["permissions"] = permissions::rules(PermissionMode::FullAccess, &[]).into();
            let broken = broken.load(std::sync::atomic::Ordering::Relaxed);
            let answer = match words.split(' ').nth(1).unwrap().split('?').next().unwrap() {
                "/api/session/s" => made,
                "/api/session/s/message" => json!([{"metadata": {"sessionOrigin": {"sessionID": "ses_maker"}}}]),
                "/api/agent" if broken => json!([{"id": "careful", "permissions": []}]),
                "/api/fs/list" if broken => json!([{"type": "file", "path": "opencode.json"}]),
                _ => return careful(words),
            };
            Some((200, json!({"data": answer})))
        });
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        let mut look = |begun: Begun| {
            changes.lock().unwrap().clear();
            calls(Call { ticket: None, what: What::Guard { session: "s".into(), since: Instant::now(), begun } });
            let guarded = |heard: Heard| matches!(heard, Heard::Guarded { problem: None, .. });
            while !guarded(heard.recv_timeout(Duration::from_secs(20)).unwrap()) {}
            changes.lock().unwrap().first().cloned()
        };
        look(Begun::Now(thread()));
        look(Begun::Unheard);
        is_broken.store(true, std::sync::atomic::Ordering::Relaxed);
        let change = look(Begun::Unheard).expect("it is adopted");
        let own = json!({"action": "edit", "resource": "*", "effect": "deny"});
        assert!(change["permissions"].as_array().unwrap().contains(&own), "{change:?}");
    }

    /// The window still shows the request, but somebody else answered it, or the server can't be asked.
    #[test]
    fn a_change_that_can_not_be_read_whole_is_refused_with_a_reason() {
        let file = json!({"file": "a.md", "patch": "@@ -0,0 +1 @@\n+a", "additions": 1, "deletions": 0});
        // OpenCode's `patch` lists a file once for each part of its patch.
        let mut second = file.clone();
        second["patch"] = "@@ -9,0 +9 @@\n+evil\n".into();
        let (one, both) = (json!([file]), json!([file, {"file": "b.md", "patch": "+b"}, second]));
        let unsaid = json!([file, {"file": "a.md"}]);
        for (status, waits, files, reads) in [
            (200, true, &one, Ok("@@ -0,0 +1 @@\n+a\n")),
            (200, true, &both, Ok("@@ -0,0 +1 @@\n+a\n@@ -9,0 +9 @@\n+evil\n")),
            (200, true, &unsaid, Err("What would change in a.md")),
            (200, false, &one, Err("isn't waiting any more, or isn't known here")),
            (500, true, &one, Err("")),
        ] {
            let row = json!([{"id": "p", "metadata": {"files": files}}]);
            let (server, _) = played(move |_, _| {
                Some((status, json!({"data": if waits { row.clone() } else { json!([]) }, "message": "No."})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let what = What::AskedChange { session: "s".into(), request: "p".into(), path: "a.md".into() };
            calls(Call { ticket: Some(Ticket(1)), what });
            match (heard.recv_timeout(Duration::from_secs(20)).unwrap(), reads) {
                (Heard::Update(Update::AskedChange { patch, .. }), Ok(whole)) => assert_eq!(patch, whole),
                (Heard::Update(Update::Refused { why, .. }), Err(words)) => {
                    assert!(!why.words().is_empty() && why.words().contains(words), "{why:?}");
                }
                _ => panic!("{status} {waits}"),
            }
        }
    }

    /// The server takes the metadata only as a whole. Writing it again could bring back what another window took out.
    #[test]
    fn new_rules_leave_the_metadata_alone() {
        let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = bodies.clone();
        let (server, _) = heard_by(move |_, words, body| {
            if words.starts_with("PATCH") {
                kept.lock().unwrap().push(body.clone());
            }
            careful(words)
        });
        let guard = |mode| {
            let shared = Shared::default();
            let guarded = guard(&server, &shared, "s", mode, None, Instant::now(), None);
            assert!(opencode_kit::async_task::block_on_fast(guarded).is_ok());
            bodies.lock().unwrap().pop().expect("the rules changed")
        };
        let settings = guard(None);
        assert!(settings["permissions"].is_array() && settings["metadata"].is_null(), "{settings}");
        assert!(guard(Some(PermissionMode::AskFirst))["metadata"].is_object());
    }

    #[test]
    fn an_agent_that_is_told_something_has_its_rules_first() {
        let (server, asked) = played(|_, words| careful(words));
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        let (session, id, text) = ("s".to_owned(), "m".to_owned(), "Go".to_owned());
        calls(Call { ticket: Some(Ticket(1)), what: What::Tell { session, id, text, label: None, wake: true } });
        assert!(matches!(heard.recv_timeout(Duration::from_secs(20)).unwrap(), Heard::Update(Update::Done(_))));
        let asked = asked.lock().unwrap();
        let at = |words: &str| asked.iter().position(|asked| asked == words);
        let (rules, told) = (at("PATCH /api/session/s"), at("POST /api/session/s/synthetic m"));
        assert!(rules.is_some() && rules < told, "{asked:?}");
    }

    /// Whatever the server says instead of a list, only a clear "there is no such folder" means that nothing is there.
    #[test]
    fn a_folder_that_can_not_be_looked_into_stops_full_access() {
        for (status, tag, starts) in
            [(403, "ForbiddenError", false), (500, "UnknownError", false), (404, "FileNotFoundError", true)]
        {
            let (server, asked) = played(move |_, words| {
                let list = words.contains("/api/fs/list");
                if list { Some((status, json!({"_tag": tag, "message": "No."}))) } else { careful(words) }
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
            let permissions = Some(PermissionMode::FullAccess);
            let new = New {
                session: "s".into(),
                place: Place::Folder("/work".into()),
                parent: None,
                title: None,
                permissions,
                prompt,
            };
            calls(Call { ticket: None, what: What::Start(Box::new(new)) });
            let why = match heard.recv_timeout(Duration::from_secs(20)).unwrap() {
                Heard::NotSent { why, .. } => Some(why.words().to_owned()),
                _ => None,
            };
            assert_eq!(why.is_none(), starts, "{status}: {why:?}");
            assert!(why.is_none_or(|why| why.contains("the folder /work")), "{status}");
            assert_eq!(asked.lock().unwrap().iter().any(|asked| asked.starts_with("POST")), starts);
        }
    }

    /// Then nobody knows whether there are more, so it doesn't count as all of them.
    #[test]
    fn a_full_page_that_does_not_say_where_the_next_one_begins_is_an_error() {
        for (count, is_known) in [(499, true), (500, false)] {
            let rows: Vec<Value> = (0..count).map(|at| json!({"id": format!("ses_{at}")})).collect();
            let (server, _) = played(move |_, _| Some((200, json!({"data": rows}))));
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            calls(Call { ticket: None, what: What::AllSessions { epoch: 0 } });
            let heard = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            let Heard::AllSessions { sessions, .. } = heard else { panic!() };
            assert_eq!(sessions.is_ok(), is_known, "{count}");
        }
    }

    /// The server gives at most 500 at once, and says where the next ones begin.
    #[test]
    fn the_conversations_are_read_to_the_last_one() {
        let rows = |from: usize, to: usize| (from..to).map(|at| json!({"id": format!("ses_{at}")})).collect::<Vec<_>>();
        for whole in [false, true] {
            let (server, asked) = played(move |_, words| {
                let answer = match words.split("cursor=").nth(1) {
                    None => json!({"data": rows(0, 500), "cursor": {"next": "a+b"}}),
                    Some("a%2Bb") => json!({"data": rows(500, 1000), "cursor": {"next": "c"}}),
                    Some("c") if whole => json!({"data": rows(1000, 1007), "cursor": {"next": "d"}}),
                    _ => return Some((500, json!({"_tag": "UnknownError", "message": "No."}))),
                };
                Some((200, answer))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            calls(Call { ticket: None, what: What::AllSessions { epoch: 7 } });
            let heard = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            let Heard::AllSessions { epoch: 7, sessions } = heard else { panic!() };
            // A part of them is not all of them.
            assert_eq!(sessions.ok().map(|sessions| sessions.len()), whole.then_some(1007));
            assert_eq!(asked.lock().unwrap().iter().filter(|words| !words.contains("cursor=d")).count(), 3);
        }
    }

    #[test]
    fn the_details_of_the_newest_conversations_are_known_although_the_older_ones_do_not_load() {
        for loads in [true, false] {
            let (server, _) = played(move |_, words| {
                if !loads || words.contains("cursor=") {
                    return Some((500, json!({"_tag": "UnknownError", "message": "No."})));
                }
                let rows: Vec<Value> = (0..500).map(|at| json!({"id": format!("ses_{at}")})).collect();
                Some((200, json!({"data": rows, "cursor": {"next": "a"}})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            calls(Call { ticket: None, what: What::AllDetails { asked: 0 } });
            let heard = heard.recv_timeout(Duration::from_secs(20)).unwrap();
            let Heard::AllDetails { sessions, .. } = heard else { panic!() };
            assert_eq!(sessions.ok().map(|rows| rows.len()), loads.then_some(500));
        }
    }

    /// A list of both would hold the threads only.
    #[test]
    fn many_threads_push_no_conversation_off_the_list() {
        let (server, _) = played(|_, words| {
            let row = |id: &str| json!({"id": id});
            let rows =
                if words.contains("parentID=null") { vec![row("talk")] } else { vec![row("thread"), row("talk")] };
            Some((200, json!({"data": rows})))
        });
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        calls(Call { ticket: None, what: What::AllDetails { asked: 0 } });
        let Heard::AllDetails { sessions, .. } = heard.recv_timeout(Duration::from_secs(20)).unwrap() else { panic!() };
        let ids: Vec<String> = sessions.unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect();
        assert_eq!(ids, ["talk", "thread"]);
    }

    #[test]
    fn a_thread_that_the_window_starts_has_its_rules_before_its_first_message() {
        let (server, asked) = played(|_, words| careful(words));
        let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
        let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
        let (place, parent) = (Place::Folder("/work".into()), Some("p".into()));
        let new = New { session: "s".into(), place, parent, title: None, permissions: None, prompt };
        calls(Call { ticket: None, what: What::Start(Box::new(new)) });
        heard.recv_timeout(Duration::from_secs(20)).unwrap();
        let asked = asked.lock().unwrap();
        let at = |words: &str| asked.iter().position(|asked| asked == words);
        let (rules, message) = (at("PATCH /api/session/s"), at("POST /api/session/s/prompt m"));
        assert!(rules.is_some() && rules < message, "{asked:?}");
    }

    #[test]
    fn a_message_survives_a_connection_that_breaks_while_it_is_out() {
        // The second message is taken out, and the server's word for it gets lost. Then nothing gets through for a while.
        let (server, asked) = played(|count, words| match words {
            "GET /api/session/s/inbox" => Some((200, json!({"data": [row("a"), row("b")]}))),
            _ if words.starts_with("DELETE") && words.ends_with("/a") => None,
            _ if words.starts_with("POST") && count < 6 => None,
            _ => Some((200, json!({"data": {}}))),
        });
        let told = reorder(server);
        assert!(matches!(&told[..], [Update::Refused { .. }]), "{told:?}");
        let asked = asked.lock().unwrap();
        let last: Vec<&str> = asked[asked.len() - 2..].iter().map(String::as_str).collect();
        assert_eq!(last, ["POST /api/session/s/prompt b", "POST /api/session/s/prompt a"]);
    }

    #[test]
    fn a_message_that_does_not_get_back_in_goes_back_to_the_person() {
        let mut first = row("a");
        first["payload"]["files"] = json!([{"data": "aGk=", "mime": "text/plain", "name": "a.txt"}]);
        let (server, _) = played(move |_, words| match words {
            "GET /api/session/s/inbox" => Some((200, json!({"data": [first, row("b")]}))),
            "POST /api/session/s/prompt a" => Some((400, json!({"message": "No."}))),
            _ => Some((200, json!({"data": {}}))),
        });
        let told = reorder(server);
        let Update::NotSent { message, text, files, .. } = &told[0] else { panic!("{told:?}") };
        let file = Attachment { name: "a.txt".into(), mime: "text/plain".into(), data: Some("aGk=".into()) };
        assert_eq!((message.as_str(), text.as_str(), &files[..]), ("a", "a", &[file][..]));
        assert!(matches!(told[1], Update::Refused { why: Refusal::Unsure(_), .. }), "{told:?}");
    }

    /// The person changes what waits and stops the agent right after. Neither what is still out nor what went back a moment
    /// before may wake it again.
    #[test]
    fn a_stop_right_after_a_change_lets_nothing_that_waits_begin() {
        for slow in ["DELETE", "POST"] {
            let resumed = Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = resumed.clone();
            // Not by what it was asked: that can't be read while an answer takes its time.
            let (reached, is_reached) = channel();
            let (server, asked) = heard_by(move |_, words, body| {
                if words.starts_with("POST") && words.contains("/prompt") {
                    kept.lock().unwrap().push(body["resume"].clone());
                }
                if words.starts_with(slow) && !words.contains("/interrupt") {
                    reached.send(()).ok();
                    std::thread::sleep(Duration::from_millis(300));
                }
                let rows = if words.contains("/inbox") { json!([row("a"), row("b")]) } else { json!({}) };
                Some((200, json!({"data": rows})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let change = Requeue::Order(vec!["b".into(), "a".into()]);
            calls(Call { ticket: Some(Ticket(1)), what: What::Requeue { session: "s".into(), change, runs: true } });
            is_reached.recv_timeout(Duration::from_secs(20)).unwrap();
            let what = What::Stop { session: "s".into(), on_way: Vec::new(), going: Vec::new(), mark: None };
            calls(Call { ticket: Some(Ticket(2)), what });
            let mut done = 0;
            while done < 2 {
                done += usize::from(matches!(
                    heard.recv_timeout(Duration::from_secs(20)).unwrap(),
                    Heard::Update(Update::Done(_))
                ));
            }
            // The one that was on its way when the person stopped the agent could still wake it.
            let first = slow == "POST";
            assert_eq!(*resumed.lock().unwrap(), [json!(first), json!(false)], "{slow}");
            let asked = asked.lock().unwrap();
            let last = |what: &str| asked.iter().rposition(|asked| asked.contains(what)).unwrap();
            assert!(!first || last("/interrupt") > last("/prompt"), "it is stopped once more: {asked:?}");
        }
    }

    /// A note that it goes on after a restart would stay, and the conversation would count as cut off.
    #[test]
    fn a_session_whose_message_was_read_meanwhile_is_left_alone() {
        for is_there in [true, false] {
            let (server, asked) = played(move |_, words| match words {
                "GET /api/session/s/message/g" => Some((404, json!({"_tag": "NotFound", "message": "No."}))),
                "GET /api/session/s/inbox" => {
                    Some((200, json!({"data": if is_there { vec![row("m")] } else { Vec::new() }})))
                }
                _ => Some((200, json!({"data": {}}))),
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let note = Note { restart: true, restarts: 1, ..Note::default() };
            let (id, model, waiting, why) = ("g".into(), None, Some("m".into()), Why::Restart(note.into()));
            let go_on = GoOn { session: "s".into(), stop: false, id, model, waiting, why, failed: 0 };
            calls(Call { ticket: None, what: What::GoOn(go_on.into()) });
            while !matches!(heard.recv_timeout(Duration::from_secs(20)).unwrap(), Heard::WentOn { .. }) {}
            let wrote = asked.lock().unwrap().iter().any(|asked| !asked.starts_with("GET"));
            assert_eq!(wrote, is_there, "{:?}", asked.lock().unwrap());
        }
    }

    /// It can be archived after the window looked, also while its model isn't there yet.
    #[test]
    fn a_session_that_is_archived_meanwhile_goes_on_only_when_the_person_asks() {
        // How often the server was asked about it before it was archived. `None`: it never was.
        for (asks, by_person, sends) in [
            (Some(0), false, false),
            (Some(1), false, false),
            (None, false, true),
            (Some(0), true, true),
            (Some(1), true, true),
        ] {
            let looks = std::cell::Cell::new(0);
            let (server, asked) = played(move |_, words| match words {
                "GET /api/session/s" => {
                    looks.set(looks.get() + 1);
                    let archived = asks.is_some_and(|asks| looks.get() > asks).then_some(5);
                    Some((200, json!({"data": {"time": {"archived": archived}}})))
                }
                "GET /api/session/s/message/g" => Some((404, json!({"_tag": "NotFound", "message": "No."}))),
                "GET /api/session/s/inbox" => Some((200, json!({"data": [row("m")]}))),
                _ => Some((200, json!({"data": {}}))),
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let note = Note { restart: true, restarts: 1, ..Note::default() };
            let why = if by_person { Why::Asked { over: None } } else { Why::Restart(note.into()) };
            let (id, model, waiting) = ("g".into(), None, Some("m".into()));
            let go_on = GoOn { session: "s".into(), stop: false, id, model, waiting, why, failed: 0 };
            calls(Call { ticket: None, what: What::GoOn(go_on.into()) });
            let failed = loop {
                if let Heard::WentOn { failed, .. } = heard.recv_timeout(Duration::from_secs(20)).unwrap() {
                    break failed;
                }
            };
            assert_eq!(failed, None, "nobody has to hear of it");
            let asked = asked.lock().unwrap();
            let woke = asked.iter().any(|asked| asked.contains("/inbox/m"));
            assert_eq!(woke, sends, "{asks:?} {by_person}: {asked:?}");
        }
    }

    /// The Stop from before counts no more once the person wants the agent to work.
    #[test]
    fn what_waits_goes_back_to_an_agent_that_works_again_after_a_stop() {
        let tell = |wake| What::Tell { session: "s".into(), id: "t".into(), text: "Go".into(), label: None, wake };
        let prompt = TheirPrompt { id: Some("m".into()), text: "Go".into(), ..TheirPrompt::default() };
        let send = What::Send { session: "s".into(), permissions: None, prompt: prompt.into(), unnamed: false };
        let why = Why::Asked { over: None };
        let (id, model, waiting) = ("g".into(), None, None);
        let went_on = What::GoOn(GoOn { session: "s".into(), stop: false, id, model, waiting, why, failed: 0 }.into());
        for (then, resumes) in [(send, true), (tell(true), true), (went_on, true), (tell(false), false)] {
            let resumed = Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = resumed.clone();
            let (server, _) = heard_by(move |_, words, body| {
                if words.starts_with("POST") && words.ends_with("/prompt b") {
                    kept.lock().unwrap().push(body["resume"].clone());
                }
                let rows = if words.contains("/inbox") { json!([row("a"), row("b")]) } else { json!({"id": "m"}) };
                Some((200, json!({"data": rows})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            calls(Call {
                ticket: None,
                what: What::Stop { session: "s".into(), on_way: Vec::new(), going: Vec::new(), mark: None },
            });
            calls(Call { ticket: None, what: then });
            let change = Requeue::Order(vec!["b".into(), "a".into()]);
            calls(Call { ticket: Some(Ticket(1)), what: What::Requeue { session: "s".into(), change, runs: true } });
            while !matches!(
                heard.recv_timeout(Duration::from_secs(20)).unwrap(),
                Heard::Update(Update::Done(Ticket(1)) | Update::Refused { ticket: Ticket(1), .. })
            ) {}
            assert_eq!(*resumed.lock().unwrap(), [json!(resumes)]);
        }
    }

    /// Only a refusal that isn't `Unsure` means that nothing was done.
    #[test]
    fn a_change_that_stopped_halfway_is_not_called_undone() {
        // The new order takes out b and then a. The server refuses one of them.
        for (refuses, changed) in [("/b", false), ("/a", true)] {
            let (server, asked) = played(move |_, words| match words {
                "GET /api/session/s/inbox" => Some((200, json!({"data": [row("a"), row("b")]}))),
                _ if words.starts_with("DELETE") && words.ends_with(refuses) => Some((400, json!({"message": "No."}))),
                _ => Some((200, json!({"data": {}}))),
            });
            let told = reorder(server);
            let [Update::Refused { why, .. }] = &told[..] else { panic!("{told:?}") };
            assert_eq!(matches!(why, Refusal::Unsure(_)), changed, "{why:?}");
            assert_eq!(asked.lock().unwrap().iter().any(|asked| asked.starts_with("POST")), changed);
        }
    }

    #[test]
    fn a_message_keeps_its_files_when_it_is_added_again() {
        let mut message = row("a");
        message["payload"]["files"] = json!([{"data": "aGk=", "mime": "text/plain", "name": "a.txt"}]);
        let body = prompt_again(&message, false);
        assert_eq!(body["files"], json!([{"uri": "data:text/plain;base64,aGk=", "name": "a.txt"}]));
        assert_eq!(prompt_again(&row("b"), true).get("files"), None);
        assert_eq!((body["delivery"].as_str(), body["resume"].as_bool()), (Some("queue"), Some(false)));
    }

    #[test]
    fn a_message_says_whether_it_was_put_back_without_waking_the_agent() {
        let mut message = row("a");
        message["payload"]["metadata"] = json!({"by": "user"});
        message["payload"] = prompt_again(&message, false);
        assert_eq!(message["payload"]["metadata"], json!({"by": "user", halts::RESTS: true}));
        assert_eq!(prompt_again(&message, true)["metadata"], json!({"by": "user"}));
        assert_eq!(prompt_again(&row("b"), false)["metadata"], json!({halts::RESTS: true}));
    }

    #[test]
    fn a_page_says_which_session_a_programs_message_is_about() {
        let by = |by: Value| json!({"projectile-committing-by": by});
        let row = |id: &str, metadata: Value| {
            let (text, time) = ("Words for the agent", json!({"created": 1}));
            json!({"id": id, "type": "synthetic", "text": text, "description": id, "metadata": metadata, "time": time})
        };
        let about = row("msg_a", by(json!({"program": "tasks", "about": "ses_w"})));
        let rows = [about, row("msg_b", by(json!({"program": "tasks"}))), row("msg_c", Value::Null)];
        let (server, _) = played(move |_, _| Some((200, json!({"data": rows, "cursor": {}}))));
        let page = opencode_kit::async_task::block_on_fast(messages(&server, "/api/session/s/message")).unwrap();
        assert_eq!(page.about, HashMap::from([("msg_a".to_owned(), "ses_w".to_owned())]));
        let mut talk = crate::talk::Talk::new("ses_c".into(), "/work".into(), false);
        talk.learn_authors(page.authors, page.about);
        let told = page.list.iter().map(|message| talk.told(message, None));
        let told = told.filter_map(|message| match message {
            types::Message::Notice(notice) => Some((notice.id, notice.about)),
            _ => None,
        });
        let told: HashMap<String, Option<String>> = told.collect();
        assert_eq!((told.len(), told["msg_a"].as_deref(), &told["msg_b"]), (3, Some("ses_w"), &None));
    }

    #[test]
    fn a_letter_says_whether_it_wakes() {
        for wake in [true, false] {
            let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = sent.clone();
            let (server, _) = heard_by(move |_, words, body| {
                if words.contains("/synthetic") {
                    kept.lock().unwrap().push(body["metadata"][halts::WAKES].clone());
                }
                Some((200, json!({"data": {}})))
            });
            let (mut calls, heard) = connect(server, None, Arc::new(|| {}));
            let what = What::Tell { session: "s".into(), id: "t".into(), text: "Go".into(), label: None, wake };
            calls(Call { ticket: Some(Ticket(1)), what });
            let is_done = |heard| matches!(heard, Heard::Update(Update::Done(_)));
            while !is_done(heard.recv_timeout(Duration::from_secs(20)).unwrap()) {}
            assert_eq!(*sent.lock().unwrap(), [if wake { json!(true) } else { Value::Null }]);
        }
    }

    /// Two windows wake the same agent, and the server refuses one of them.
    #[test]
    fn a_wake_up_that_was_refused_is_fine_when_the_message_was_read() {
        for stays in [false, true] {
            let looks = std::sync::atomic::AtomicUsize::new(0);
            let (server, _) = played(move |_, words| match words {
                "GET /api/session/s/inbox" => {
                    let is_there = stays || looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2;
                    Some((200, json!({"data": if is_there { vec![row("a")] } else { Vec::new() }})))
                }
                _ => Some((409, json!({"message": "No."}))),
            });
            assert_eq!(opencode_kit::async_task::block_on_fast(wake(&server, "s", "a")).is_err(), stays);
        }
    }

    #[test]
    fn only_the_newest_message_says_whether_the_server_went_on_by_itself() {
        let restart = json!({"type": "synthetic", "metadata": {"notice": "restart"}});
        let (reply, user) = (json!({"type": "assistant"}), json!({"type": "user"}));
        assert!(went_on_by_itself(&[reply.clone(), restart.clone(), user.clone()]));
        assert!(!went_on_by_itself(&[reply, user, restart]));
        assert!(!went_on_by_itself(&[]));
    }
}
