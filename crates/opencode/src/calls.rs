//! What this adapter asks of OpenCode by itself, because OpenCode's client can't or doesn't say who asked: each call
//! carries the ticket of its command, and its answer says what became of it.
//!
//! What changes a session goes out in the order it was asked for, one after the other for each session. Everything else
//! goes at once.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use opencode_kit::async_task::{AsyncQueue, async_queue, sleep_async, spawn_async};
use opencode_kit::client::{Incoming, Prompt as TheirPrompt, Server};
use opencode_kit::integration::location_query;
use opencode_kit::model::{self as theirs, Delivery, Message, ModelRef, StepError, parse_session};
use opencode_kit::wire_error::{WireError, WireKind};
use rune::Waker;
use serde_json::{Value, json};
use types::agents::{PermissionMode, Place, Refusal, Update, Waiting};
use types::{Context, Ticket, Time, UsageOf};

use crate::computer::Computer;
use crate::engine::{PAGE, plain};
use crate::files;
use crate::halts::{Details, Note};
use crate::permissions;
use crate::server::encode;
use crate::translate;
use crate::usage;

/// What tells an agent to go on, and what the conversation shows in its place.
const GO_ON: &str = "Your work was interrupted. Continue from where you left off, without repeating what is done.";
const GOES_ON: &str = "Goes on where it stopped.";
/// How many of the last messages are looked through for the notice of a restart.
const RECENT: usize = 20;

pub(crate) struct Call {
    /// The command that it carries out. `None`: the adapter wants it by itself.
    pub ticket: Option<Ticket>,
    pub what: What,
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
    Context {
        session: String,
    },
    Details {
        session: String,
    },
    /// The newest sessions, threads too, with their details.
    AllDetails {
        asked: u64,
    },
    /// Why the last run of a session failed.
    Failure {
        session: String,
    },
    /// What the approvals that a session waits for would allow from then on.
    Always {
        session: String,
    },
    /// Puts what a session's agent may not do behind the session's permission mode, if it has one.
    Guard {
        session: String,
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

    // Changing
    Start(Box<New>),
    Send {
        session: String,
        permissions: Option<PermissionMode>,
        prompt: Box<TheirPrompt>,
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
    Stop {
        session: String,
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
    },
    Rewind {
        session: String,
        to: String,
        files: bool,
    },
    UndoRewind {
        session: String,
    },
    Compact {
        session: String,
        id: String,
    },
    Update {
        session: String,
        change: Value,
    },
    Delete {
        session: String,
    },
}

/// A session that doesn't exist yet, and its first message.
pub(crate) struct New {
    pub session: String,
    pub place: Place,
    pub parent: Option<String>,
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
    /// The id of the message that says so.
    pub id: String,
    pub model: Option<ModelRef>,
    /// The message that waits longest, when it is what the session goes on with.
    pub waiting: Option<String>,
    /// What to keep in the session from now on.
    pub note: Option<Note>,
}

/// What came back.
pub(crate) enum Heard {
    Update(Update),
    /// The message `id` wasn't sent.
    NotSent {
        session: String,
        id: String,
        why: Refusal,
    },
    /// In the words of OpenCode's client, for what it could have said as well.
    Incoming(Incoming),
    Page {
        session: String,
        asked: u64,
        messages: Vec<Message>,
        cursor: Option<String>,
    },
    Older {
        ticket: Ticket,
        session: String,
        answer: Result<(Vec<Message>, Option<String>), WireError>,
    },
    Queue {
        session: String,
        asked: u64,
        waiting: Result<Vec<Waiting>, WireError>,
    },
    Context {
        session: String,
        context: Result<Context, WireError>,
    },
    Details {
        session: String,
        details: Details,
    },
    AllDetails {
        asked: u64,
        sessions: Result<Vec<Value>, WireError>,
    },
    /// By the id of the approval. One that isn't named couldn't be read.
    Always {
        session: String,
        patterns: HashMap<String, Vec<String>>,
    },
    Failure {
        session: String,
        provider: String,
        failure: Option<(StepError, Time)>,
    },
    Resumed {
        session: String,
    },
    /// A session was told to go on, or why that failed. `asked_for`: by a command, which was answered.
    WentOn {
        session: String,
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
            What::Send { session, .. }
            | What::Move { session, .. }
            | What::Requeue { session, .. }
            | What::Withdraw { session, .. }
            | What::Tell { session, .. }
            | What::Keep { session, .. }
            | What::Fork { session, .. }
            | What::Rewind { session, .. }
            | What::UndoRewind { session }
            | What::Guard { session }
            | What::Compact { session, .. }
            | What::Update { session, .. }
            | What::Delete { session } => Some(session),
            // A stop doesn't wait for anything.
            _ => None,
        }
    }
}

/// `computer` is the one that the window runs on, when it can be asked.
pub(crate) fn connect(server: Server, computer: Option<Arc<dyn Computer>>, waker: Waker) -> (Calls, Receiver<Heard>) {
    let (sender, inbox) = channel();
    let mut lanes: HashMap<String, AsyncQueue<Call>> = HashMap::new();
    let calls = move |call: Call| {
        let (server, computer, sender, waker) = (server.clone(), computer.clone(), sender.clone(), waker.clone());
        let Some(lane) = call.what.lane().map(str::to_owned) else {
            let done = async move {
                // One call has nothing after it to break off.
                let _ = tell(&sender, &waker, answer(&server, computer.as_deref(), call).await);
            };
            return spawn_async("call", done).expect("no thread for a call");
        };
        let lane = lanes.entry(lane).or_insert_with(|| {
            async_queue("session", move |call: Call| {
                let (server, computer) = (server.clone(), computer.clone());
                let (sender, waker) = (sender.clone(), waker.clone());
                async move { tell(&sender, &waker, answer(&server, computer.as_deref(), call).await) }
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

pub(crate) fn refusal(error: &WireError) -> Refusal {
    if error.failed_for_sure() { Refusal::Failed(plain(error)) } else { Refusal::Unsure(plain(error)) }
}

pub(crate) fn refused(ticket: Option<Ticket>, why: Refusal) -> Heard {
    Heard::Update(match ticket {
        Some(ticket) => Update::Refused { ticket, why },
        None => Update::Problem(why.words().to_owned()),
    })
}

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

async fn answer(server: &Server, computer: Option<&dyn Computer>, call: Call) -> Vec<Heard> {
    let Call { ticket, what } = call;
    let asked_by = || ticket.expect("only a command asks for this");
    match what {
        What::Page { session, asked, whole } => page(server, session, asked, whole).await,
        What::Older { session, cursor } => {
            let path = at(&session, &format!("/message?limit={PAGE}&cursor={}", encode(&cursor)));
            let answer = messages(server, &path).await;
            vec![Heard::Older { ticket: asked_by(), session, answer }]
        }
        What::Queue { session, asked } => {
            let waiting = waiting(server, &session).await;
            vec![Heard::Queue { session, asked, waiting }]
        }
        What::Context { session } => vec![fullness(server, session).await],
        What::Details { session } => details(server, session).await.into_iter().collect(),
        What::AllDetails { asked } => {
            let answer = server.get("/api/session?archived=false&order=desc&limit=500").await;
            let sessions = answer.map(|mut answer| match answer["data"].take() {
                Value::Array(rows) => rows,
                _ => Vec::new(),
            });
            vec![Heard::AllDetails { asked, sessions }]
        }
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
        What::Guard { session } => match guard(server, &session, None, None).await {
            Ok(()) => Vec::new(),
            // It was deleted since.
            Err(Stopped::Wire(error)) if error.is_session_not_found() => Vec::new(),
            Err(stopped) => vec![refused(ticket, stopped.why())],
        },
        What::Always { session } => {
            let answer = server.get(&at(&session, "/permission")).await.unwrap_or_default();
            let rows = answer["data"].as_array().into_iter().flatten();
            let patterns = rows.filter_map(|row| Some((row["id"].as_str()?.to_owned(), always(row)))).collect();
            vec![Heard::Always { session, patterns }]
        }
        What::Resumed { session } => {
            let last = server.get(&at(&session, &format!("/message?order=desc&limit={RECENT}"))).await;
            let resumed = last.is_ok_and(|last| went_on_by_itself(last["data"].as_array().map_or(&[], Vec::as_slice)));
            resumed.then_some(Heard::Resumed { session }).into_iter().collect()
        }
        What::File(what) => files::answer(server, ticket, what).await,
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

        What::Start(new) => start(server, *new).await,
        What::Send { session, permissions, prompt } => {
            let id = prompt.id.clone().expect("every message has one");
            vec![Heard::Incoming(match send(server, &session, permissions, &prompt).await {
                Ok(()) => Incoming::PromptAccepted { session, id },
                Err(Stopped::Wire(error)) => Incoming::SendFailed { session, id, error },
                Err(stopped) => return vec![Heard::NotSent { session, id, why: stopped.why() }],
            })]
        }
        What::Move { session, message, delivery } => {
            if let Some(why) = read_already(server, &session, &message).await {
                return vec![refused(ticket, why)];
            }
            done(ticket, server.set_delivery(&session, &message, delivery).await)
        }
        What::Withdraw { session, message } => {
            if let Some(why) = read_already(server, &session, &message).await {
                return vec![refused(ticket, why)];
            }
            done(ticket, server.cancel_inbox(&session, &message).await)
        }
        What::Requeue { session, change, runs } => requeue(server, ticket, session, change, runs).await,
        What::Tell { session, id, text, label, wake } => {
            let body = json!({"id": id, "text": text, "resume": wake});
            done(ticket, server.write("POST", &at(&session, "/synthetic"), Some(labelled(body, label))).await)
        }
        What::Stop { session } => done(ticket, server.interrupt(&session).await),
        What::GoOn(go_on) => {
            let result = self::go_on(server, &go_on).await;
            let failed = result.as_ref().err().map(plain);
            let mut heard = if ticket.is_some() { done(ticket, result) } else { Vec::new() };
            heard.extend(details(server, go_on.session.clone()).await);
            heard.push(Heard::WentOn { session: go_on.session, failed, asked_for: ticket.is_some() });
            heard
        }
        What::Keep { session, note, stop } => {
            let mut heard = done(ticket, keep(server, &session, note.as_ref(), stop).await);
            heard.extend(details(server, session).await);
            heard
        }
        What::Fork { session, before } => match server.fork_session(&session, before.as_deref()).await {
            Ok(info) => {
                let session = info.id.to_string();
                let forked = Update::Forked { ticket: asked_by(), session };
                vec![Heard::Incoming(Incoming::Info(info)), Heard::Update(forked)]
            }
            Err(error) => vec![refused(ticket, refusal(&error))],
        },
        What::Rewind { session, to, files } => done(ticket, rewind(server, &session, &to, files).await),
        What::UndoRewind { session } => done(ticket, server.revert_clear(&session).await),
        What::Compact { session, id } => done(ticket, server.compact(&session, &id, None).await),
        What::Update { session, change } => done(ticket, server.write("PATCH", &at(&session, ""), Some(change)).await),
        What::Delete { session } => done(ticket, server.delete_session(&session).await),
    }
}

// Reading

async fn fullness(server: &Server, session: String) -> Heard {
    let path = format!("/api/experimental/session/{session}/context/usage?topItems=1");
    let context = server.get(&path).await.map(|answer| context(&answer["data"]["window"]));
    Heard::Context { session, context }
}

async fn page(server: &Server, session: String, asked: u64, whole: bool) -> Vec<Heard> {
    // Before the messages: one that the agent reads in between stands among both then, and in neither the other way.
    let waiting = waiting(server, &session).await;
    let details = if whole { details(server, session.clone()).await } else { None };
    let path = at(&session, &format!("/message?limit={PAGE}&order=desc"));
    let page = match messages(server, &path).await {
        Ok((messages, cursor)) => Heard::Page { session: session.clone(), asked, messages, cursor },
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
async fn messages(server: &Server, path: &str) -> Result<(Vec<Message>, Option<String>), WireError> {
    let (page, _) = server.read_message_page(path, true, false).await?;
    // The server names a next page behind the last one too.
    let full = page.messages.len().max(page.stubs.len()) >= PAGE;
    Ok((page.messages, page.next_cursor.filter(|_| full)))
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
async fn details(server: &Server, session: String) -> Option<Heard> {
    let info = server.get(&at(&session, "")).await.ok()?;
    Some(Heard::Details { session, details: Details::of(&info["data"]) })
}

/// What an approval would allow from then on, from the server's words for it.
pub(crate) fn always(approval: &Value) -> Vec<String> {
    let patterns = approval["save"].as_array().into_iter().flatten();
    patterns.filter_map(Value::as_str).map(str::to_owned).collect()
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

/// Why nothing can be done with a message that isn't in the queue any more.
async fn read_already(server: &Server, session: &str, message: &str) -> Option<Refusal> {
    match inbox(server, session).await {
        Ok(rows) if rows.iter().any(|row| row["id"] == *message) => None,
        Ok(_) => Some(Refusal::Changed("The agent has read this message already, or it was taken back.".into())),
        Err(error) => Some(refusal(&error)),
    }
}

// Changing

async fn start(server: &Server, new: New) -> Vec<Heard> {
    let (session, id) = (new.session.clone(), new.prompt.id.clone().expect("every message has one"));
    match create(server, new).await {
        Ok(info) => vec![
            Heard::Incoming(Incoming::Created(info, None)),
            Heard::Incoming(Incoming::PromptAccepted { session, id }),
        ],
        Err(Stopped::Wire(error)) => vec![Heard::Incoming(Incoming::SendFailed { session, id, error })],
        Err(stopped) => vec![Heard::NotSent { session, id, why: stopped.why() }],
    }
}

/// Why something wasn't done.
enum Stopped {
    Wire(WireError),
    /// What the agent may not do couldn't be read, so its permission mode can't be set safely.
    Rules(String),
}

impl From<WireError> for Stopped {
    fn from(error: WireError) -> Stopped {
        Stopped::Wire(error)
    }
}

impl Stopped {
    fn why(&self) -> Refusal {
        match self {
            Stopped::Wire(error) => refusal(error),
            Stopped::Rules(why) => Refusal::Failed(format!(
                "Nothing was started, because what the settings forbid the agent isn't known for sure: {why}."
            )),
        }
    }
}

/// How often, and how far apart, a server that has just started is asked for its settings.
const TRIES: usize = 10;
const TRY_AGAIN: Duration = Duration::from_millis(300);

/// The rules that `agent` has in `directory`, those of the server's settings among them.
async fn agents_rules(server: &Server, directory: &str, agent: Option<&str>) -> Result<Vec<Value>, Stopped> {
    let query = location_query(Some(directory));
    let mut why = String::new();
    for again in 0..TRIES {
        if again > 0 {
            sleep_async(TRY_AGAIN).await;
        }
        let read = async |what: &str| server.get_ready(&format!("/api/{what}{query}")).await;
        let found = match (read("agent").await, read("config").await) {
            (Ok(agents), Ok(settings)) => permissions::of_agent(&agents["data"], &settings, agent),
            (Err(error), _) | (_, Err(error)) => Err(plain(&error)),
        };
        match found {
            Ok(rules) => return Ok(rules),
            Err(error) => why = error,
        }
    }
    Err(Stopped::Rules(why))
}

/// Gives `session` the rules of `mode`, or of the one it has, together with what `agent`, or the one it has, may not do. A
/// session without a mode keeps what it has.
async fn guard(
    server: &Server,
    session: &str,
    mode: Option<PermissionMode>,
    agent: Option<&str>,
) -> Result<(), Stopped> {
    let info = server.get(&at(session, "")).await?["data"].take();
    let Some(mode) = mode.or(permissions::mode(&info)) else { return Ok(()) };
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    let agents = agents_rules(server, directory, agent.or(info["agent"].as_str())).await?;
    let rules = Value::from(permissions::replaced(&info, mode, &agents));
    if rules != info["permissions"] {
        server.write("PATCH", &at(session, ""), Some(json!({"permissions": rules}))).await?;
    }
    Ok(())
}

async fn create(server: &Server, new: New) -> Result<theirs::SessionInfo, Stopped> {
    let New { session, place, parent, permissions, mut prompt } = new;
    let directory = match place {
        Place::Folder(directory) => directory,
        Place::NewWorktree { of, branch } => {
            if permissions.is_some() {
                // Before anything is made, because a worktree isn't taken back.
                agents_rules(server, &of, prompt.agent.as_deref()).await?;
            }
            let place = server.resolve_location(&of).await?;
            server.create_worktree(&place.project_id, &of, branch.as_deref()).await?
        }
    };
    let mut body = json!({"id": session, "location": {"directory": directory}});
    if let Some(parent) = &parent {
        body["parentID"] = parent.as_str().into();
    }
    if let Some(mode) = permissions {
        let agents = agents_rules(server, &directory, prompt.agent.as_deref()).await?;
        body["permissions"] = permissions::rules(mode, &agents).into();
    }
    if let Some(agent) = prompt.agent.take() {
        body["agent"] = agent.into();
    }
    if let Some(model) = prompt.model.take() {
        body["model"] = translate::model_body(&model);
    }
    let created = server.write("POST", "/api/session", Some(body)).await?;
    let first = async {
        if created["data"]["location"]["directory"] != *directory {
            // A session with a parent begins in its parent's folder.
            server.move_session(&session, &directory).await?;
        }
        if permissions.is_none() && parent.is_some() {
            // It has its parent's rules, but not its parent's agent.
            guard(server, &session, None, None).await?;
        }
        server.send(&session, &prompt).await?;
        Ok(server.get(&at(&session, "")).await?)
    };
    match first.await {
        Ok(info) => Ok(parse_session(&info["data"])),
        Err(stopped) => {
            // Nothing was said in it. When the answer got lost, the message may be there, so it stays.
            if !matches!(&stopped, Stopped::Wire(error) if !error.failed_for_sure()) {
                server.delete_session(&session).await.ok();
            }
            Err(stopped)
        }
    }
}

async fn send(
    server: &Server,
    session: &str,
    permissions: Option<PermissionMode>,
    prompt: &TheirPrompt,
) -> Result<(), Stopped> {
    // Also without a new mode: the settings may have changed since, and another agent may do other things.
    guard(server, session, permissions, prompt.agent.as_deref()).await?;
    // Before the message, because OpenCode's client leaves them out for one that waits.
    if let Some(agent) = &prompt.agent {
        server.switch_agent(session, agent).await?;
    }
    if let Some(model) = &prompt.model {
        server.switch_model(session, model).await?;
    }
    server.send(session, &TheirPrompt { agent: None, model: None, ..prompt.clone() }).await?;
    Ok(())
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

async fn rewind(server: &Server, session: &str, to: &str, files: bool) -> Result<(), WireError> {
    halt(server, session).await?;
    let body = json!({"messageID": to, "files": files});
    server.write("POST", &at(session, "/revert/stage"), Some(body)).await.map(|_| ())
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

async fn go_on(server: &Server, go_on: &GoOn) -> Result<(), WireError> {
    let GoOn { session, id, model, waiting, note } = go_on;
    // OpenCode may still be trying the limit again and again.
    halt(server, session).await?;
    if let Some(model) = model {
        server.switch_model(session, model).await?;
    }
    keep(server, session, note.as_ref(), false).await?;
    match waiting {
        Some(first) => server.set_delivery(session, first, Delivery::Steer).await,
        None => {
            let body = json!({"id": id, "text": GO_ON, "description": GOES_ON});
            server.write("POST", &at(session, "/synthetic"), Some(body)).await.map(|_| ())
        }
    }
}

async fn requeue(server: &Server, ticket: Option<Ticket>, session: String, change: Requeue, runs: bool) -> Vec<Heard> {
    let rows = match inbox(server, &session).await {
        Ok(rows) => rows,
        Err(error) => return vec![refused(ticket, refusal(&error))],
    };
    let rows: Vec<Value> = rows.into_iter().filter(|row| row["type"] == "user").collect();
    let Some(again) = requeued(rows, change) else {
        let why = "The messages that wait have changed since: the agent may have read one.";
        return vec![refused(ticket, Refusal::Changed(why.into()))];
    };
    // All are taken out before the first goes back in, so the agent can't read them in the wrong order. One that it read
    // in between isn't added a second time, because the server knows its id.
    let mut out = Vec::new();
    let mut failed = None;
    for row in again {
        match server.cancel_inbox(&session, row["id"].as_str().unwrap_or_default()).await {
            Ok(()) => out.push(row),
            Err(error) => {
                failed = Some(error);
                break;
            }
        }
    }
    let mut heard = Vec::new();
    for row in &out {
        let body = Some(prompt_again(row, runs));
        if let Err(error) = server.write("POST", &at(&session, "/prompt"), body).await {
            // It's nowhere now, so its text goes back to the person.
            let (id, text) =
                (row["id"].as_str().unwrap_or_default(), row["payload"]["text"].as_str().unwrap_or_default());
            let (message, text, why) = (id.to_owned(), text.to_owned(), refusal(&error));
            heard.push(Heard::Update(Update::NotSent { session: session.clone(), message, text, why }));
            failed = Some(error);
        }
    }
    heard.extend(done(ticket, failed.map_or(Ok(()), Err)));
    heard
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
mod tests {
    use super::*;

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
    fn only_the_newest_message_says_whether_the_server_went_on_by_itself() {
        let restart = json!({"type": "synthetic", "metadata": {"notice": "restart"}});
        let (reply, user) = (json!({"type": "assistant"}), json!({"type": "user"}));
        assert!(went_on_by_itself(&[reply.clone(), restart.clone(), user.clone()]));
        assert!(!went_on_by_itself(&[reply, user, restart]));
        assert!(!went_on_by_itself(&[]));
    }
}
