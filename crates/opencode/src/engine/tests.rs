use std::ops::ControlFlow;
use std::time::Duration;

use opencode_kit::async_task::async_queue;
use opencode_kit::client::{Request as Read, SESSION_INDEX_PATH};
use opencode_kit::wire_error::WireKind;
use serde_json::json;
use types::{Message, Reply, State, StepState, Store};

use super::*;
use crate::testing::{Asked, DeltaKind, StreamDelta, approval, opencode, parse_project, refused, session};

const ROOT: &str = "ses_root";

/// The adapter with a new conversation open in it, and what it asks of the server.
fn asking() -> (Opencode, Asked) {
    let (mut code, asked) = opencode();
    code.send(Command::Open { session: ROOT.into(), directory: "/work".into() });
    asked.take(&code);
    (code, asked)
}

fn new() -> Opencode {
    asking().0
}

/// Makes the open conversation one that exists on the server.
fn exists(code: &mut Opencode) {
    code.hear_info(session(ROOT, None, "/work", 1));
}

/// Shows a session that the server has.
fn open(code: &mut Opencode, session: &str, directory: &str) {
    code.send(Command::Open { session: session.into(), directory: directory.into() });
}

fn say(code: &mut Opencode, text: &str) -> String {
    let id = code.message_id();
    let prompt = Prompt { id: id.clone(), text: text.into(), ..Prompt::default() };
    let place = Place::Folder("/work".into());
    code.send(Command::Start(Box::new(Start { session: ROOT.into(), place, parent: None, permissions: None, prompt })));
    id
}

fn event(code: &mut Opencode, ty: &str, mut data: Value) {
    data["sessionID"] = data.get("sessionID").cloned().unwrap_or(json!(ROOT));
    code.hear_event(ty, &data);
}

fn step(code: &mut Opencode, reply: &str) {
    let model = json!({"id": "m", "providerID": "p"});
    event(code, "session.step.started", json!({"assistantMessageID": reply, "agent": "build", "model": model}));
}

/// What the window knows after everything that was told so far.
#[derive(Default)]
struct Window(Store);

impl Window {
    fn hear(&mut self, code: &mut Opencode) -> &Store {
        code.poll().into_iter().for_each(|update| self.0.apply(update));
        &self.0
    }
}

fn store(code: &mut Opencode) -> Store {
    let mut window = Window::default();
    window.hear(code);
    window.0
}

fn requests_of(code: &mut Opencode, session: &str, directory: &str, epoch: u64) {
    let (permissions, forms) = (Ok(Vec::new()), Ok(Vec::new()));
    let (session, directory) = (session.to_owned(), Some(directory.to_owned()));
    code.hear(Incoming::Pending { session, directory, epoch, permissions, forms });
}

// Runs

#[test]
fn a_run_goes_on_between_its_steps() {
    let (mut code, mut window) = (new(), Window::default());
    say(&mut code, "hello");
    assert!(window.hear(&mut code).works(ROOT), "a run is expected");
    event(&mut code, "session.execution.started", json!({}));
    step(&mut code, "msg_2");
    event(&mut code, "session.step.ended", json!({"assistantMessageID": "msg_2", "finish": "tool-calls"}));
    assert!(window.hear(&mut code).works(ROOT));
    event(&mut code, "session.execution.succeeded", json!({}));
    assert!(!window.hear(&mut code).works(ROOT));
}

#[test]
fn a_run_that_fails_before_its_first_step_is_over() {
    let mut code = new();
    say(&mut code, "hello");
    event(&mut code, "session.execution.started", json!({}));
    event(&mut code, "session.execution.failed", json!({"error": {"type": "auth", "message": "no model"}}));
    assert!(!store(&mut code).works(ROOT));
}

#[test]
fn a_run_survives_the_servers_restart_until_the_server_says_otherwise() {
    let (mut code, mut window) = (new(), Window::default());
    event(&mut code, "session.execution.started", json!({}));
    event(&mut code, "session.execution.interrupted", json!({"reason": "shutdown"}));
    assert!(window.hear(&mut code).works(ROOT));
    code.hear_running(&[]);
    assert!(!window.hear(&mut code).works(ROOT));
}

#[test]
fn a_message_that_starts_no_run_does_not_look_busy_forever() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    let id = say(&mut code, "hello");
    assert!(window.hear(&mut code).works(ROOT));
    code.ask_again();
    assert!(!asked.has(&code, "running"), "the message is still on its way");
    code.hear(Incoming::PromptAccepted { session: ROOT.into(), id });
    assert!(code.outstanding());
    code.ask_again();
    assert!(asked.has(&code, "running"));
    code.hear_running(&[]);
    assert!(!window.hear(&mut code).works(ROOT) && !code.outstanding());
}

// Reading and asking again

#[test]
fn a_stopped_run_asks_again_for_its_approvals() {
    let (mut code, asked) = asking();
    event(&mut code, "permission.asked", approval(ROOT));
    asked.take(&code);
    event(&mut code, "session.execution.interrupted", json!({"reason": "user"}));
    assert!(asked.has(&code, "requests ses_root"));
}

#[test]
fn a_message_written_elsewhere_reads_the_conversation_again() {
    let (mut code, asked) = asking();
    event(&mut code, "session.inbox.delivered", json!({"sessionID": "ses_other"}));
    assert_eq!(asked.take(&code), Vec::<String>::new(), "a conversation that was never opened isn't read");
    event(&mut code, "session.inbox.delivered", json!({}));
    assert_eq!(asked.take(&code), ["page ses_root"]);
}

#[test]
fn a_new_connection_reads_everything_that_may_have_changed() {
    let (mut code, asked) = asking();
    exists(&mut code);
    code.hear_info(session("ses_thread", Some(ROOT), "/work", 2));
    open(&mut code, "ses_thread", "/work");
    code.family.learn("ses_waits", Some(ROOT));
    event(&mut code, "permission.asked", approval("ses_waits"));
    code.unread.insert(("ses_unread".into(), String::new()));
    code.hear(Incoming::Messages { session: "ses_thread".into(), messages: Vec::new() });
    asked.take(&code);
    code.hear(Incoming::Reconnected);
    let all = [
        "conversations",
        "page ses_root",
        "page ses_thread",
        "projects",
        "requests in /work",
        "requests ses_root",
        "requests ses_thread",
        "requests ses_unread",
        "requests ses_waits",
        "running",
        "threads ses_root",
    ];
    assert_eq!(asked.take(&code), all);
}

#[test]
fn what_the_server_did_not_answer_is_asked_again() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    code.unread.insert((ROOT.into(), String::new()));
    code.hear(Incoming::ActiveFailed(refused()));
    for path in ["/api/project", SESSION_INDEX_PATH, "/api/session/ses_root/message?limit=80&order=desc"] {
        code.hear(Incoming::Failed(WireError::new("GET", path, WireKind::TimedOut)));
    }
    let news = code.poll();
    assert!(!news.iter().any(|news| matches!(news, Update::Problem(_))), "it's said for as long as it lasts instead");
    news.into_iter().for_each(|update| window.0.apply(update));
    assert_eq!((window.0.trouble.len(), window.0.waits), (3, Waits::Unsure));
    assert!(code.outstanding());
    asked.take(&code);
    code.ask_again();
    assert_eq!(asked.take(&code), ["conversations", "page ses_root", "projects", "requests ses_root", "running"]);
    code.hear_lists(Vec::new());
    code.hear(Incoming::Messages { session: ROOT.into(), messages: Vec::new() });
    code.unread.clear();
    assert!(window.hear(&mut code).trouble.is_empty() && !code.outstanding());
}

#[test]
fn a_slow_server_is_not_asked_twice_at_once() {
    let (mut code, asked) = asking();
    code.hear(Incoming::Failed(WireError::new("GET", "/api/project", WireKind::TimedOut)));
    code.unread.insert((ROOT.into(), String::new()));
    for _ in 0..5 {
        code.ask_again();
    }
    assert_eq!(asked.take(&code), ["projects", "requests ses_root"]);
    event(&mut code, "project.updated", json!({}));
    assert_eq!(asked.take(&code), Vec::<String>::new());
    code.hear(Incoming::Projects(Vec::new()));
    assert_eq!(asked.take(&code), ["projects"], "they changed after the question");
}

#[test]
fn the_list_after_a_lost_connection_counts_as_newer_than_the_one_before() {
    let mut code = new();
    let (sender, epochs) = channel();
    code.link.as_mut().expect("attached").reads = async_queue("reads", move |request: Read| {
        if let Read::Sessions { epoch } = request {
            sender.send(epoch).ok();
        }
        std::future::ready(ControlFlow::Continue(()))
    });
    code.hear(Incoming::Opened);
    code.hear(Incoming::Reconnected);
    for name in ["old", "new"] {
        let mut info = session("ses_a", None, "/a", 1);
        info.title = name.into();
        let epoch = epochs.recv_timeout(Duration::from_secs(10)).expect("a list is asked for");
        code.hear(Incoming::Sessions { sessions: vec![info], epoch });
    }
    assert_eq!(store(&mut code).session("ses_a").unwrap().title, "new");
}

#[test]
fn what_waits_is_known_after_a_first_try_that_failed() {
    let (mut code, mut window) = (new(), Window::default());
    code.hear(Incoming::Opened);
    code.hear(Incoming::ActiveFailed(refused()));
    for (session, directory) in code.asking.clone() {
        let epoch = code.requests.next_read();
        requests_of(&mut code, &session, &directory, epoch);
    }
    assert_ne!(window.hear(&mut code).waits, Waits::Known);
    code.hear_running(&[]);
    assert_eq!(window.hear(&mut code).waits, Waits::Known);
}

#[test]
fn an_unknown_session_is_asked_about_until_it_is_known() {
    let (mut code, asked) = asking();
    event(&mut code, "permission.asked", approval("ses_new"));
    assert!(code.outstanding());
    assert_eq!(asked.take(&code), ["lookup ses_new"]);
    code.ask_again();
    assert_eq!(asked.take(&code), Vec::<String>::new(), "the first question may still be on its way");
    code.questions_grow_old();
    code.ask_again();
    assert!(asked.has(&code, "lookup ses_new"));
}

#[test]
fn a_session_that_changes_while_it_is_asked_about_is_asked_about_once_more() {
    let (mut code, asked) = asking();
    for _ in 0..3 {
        event(&mut code, "session.renamed", json!({"sessionID": "ses_other"}));
    }
    assert_eq!(asked.take(&code), ["lookup ses_other"]);
    code.hear(Incoming::Info(session("ses_other", None, "/work", 1)));
    assert_eq!(asked.take(&code), ["lookup ses_other"]);
    code.hear(Incoming::Info(session("ses_other", None, "/work", 1)));
    assert_eq!(asked.take(&code), Vec::<String>::new());
}

#[test]
fn a_failed_read_is_said_until_it_works() {
    let (mut code, mut window) = (new(), Window::default());
    let epoch = 0;
    let (session, directory) = (ROOT.to_owned(), Some(String::new()));
    code.hear(Incoming::Pending { session, directory, epoch, permissions: Err(refused()), forms: Ok(Vec::new()) });
    code.hear(Incoming::ActiveFailed(refused()));
    assert_eq!(window.hear(&mut code).trouble.len(), 2);
    requests_of(&mut code, ROOT, "", epoch);
    assert_eq!(window.hear(&mut code).trouble.len(), 1, "the running sessions are still unknown");
    code.hear_running(&[]);
    assert!(window.hear(&mut code).trouble.is_empty());
}

/// The server answers a read of the messages with the same ones as before, so there's no other news.
#[test]
fn messages_that_did_not_load_are_said_until_they_do() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    let page = |code: &mut Opencode| code.hear(Incoming::Messages { session: ROOT.into(), messages: Vec::new() });
    page(&mut code);
    assert_eq!(window.hear(&mut code).talk(ROOT).unwrap().problem, None);
    let path = format!("/api/session/{ROOT}/message");
    code.hear(Incoming::Failed(WireError::new("GET", &path, WireKind::TimedOut)));
    let problem = window.hear(&mut code).talk(ROOT).unwrap().problem.clone();
    assert!(problem.unwrap().contains("didn't load"));
    page(&mut code);
    assert_eq!(window.hear(&mut code).talk(ROOT).unwrap().problem, None);
}

#[test]
fn nothing_is_said_to_wait_before_everything_that_runs_was_asked() {
    let (mut code, mut window) = (new(), Window::default());
    requests_of(&mut code, GLOBAL, "/work", 0);
    code.hear_running(&["ses_other"]);
    assert_ne!(window.hear(&mut code).waits, Waits::Known);
    let epoch = code.requests.next_read();
    requests_of(&mut code, "ses_other", "", epoch);
    assert_eq!(window.hear(&mut code).waits, Waits::Known);
}

#[test]
fn questions_of_tools_are_read_wherever_an_agent_runs() {
    let (mut code, asked) = asking();
    code.hear_running(&["ses_a"]);
    assert!(!asked.has(&code, "requests in /a"), "where it runs isn't known yet");
    code.hear(Incoming::Info(session("ses_a", None, "/a", 1)));
    assert!(asked.has(&code, "requests in /a"));
    code.hear_info(session("ses_a", None, "/a", 1));
    assert!(!asked.has(&code, "requests in /a"), "events tell from then on");
}

// Threads

#[test]
fn a_fork_is_heard_of() {
    let (mut code, asked) = asking();
    event(&mut code, "session.forked", json!({"sessionID": "ses_fork", "parentID": ROOT}));
    assert_eq!(asked.take(&code), ["lookup ses_fork"]);
}

#[test]
fn threads_that_are_gone_are_asked_about() {
    let (mut code, asked) = asking();
    exists(&mut code);
    for id in ["ses_kept", "ses_gone"] {
        code.hear_info(session(id, Some(ROOT), "/work", 2));
    }
    let kept = vec![session("ses_kept", Some(ROOT), "/work", 2)];
    code.hear(Incoming::Children { parent: ROOT.into(), sessions: kept });
    assert_eq!(asked.take(&code), ["lookup ses_gone"]);
    code.hear(Incoming::LookupMissing("ses_gone".into()));
    assert_eq!(store(&mut code).threads(ROOT).len(), 1);
}

#[test]
fn threads_that_do_not_arrive_are_said_to_be_missing() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    assert_eq!(window.hear(&mut code).threads_note(ROOT), None);
    code.read_threads(ROOT.into());
    assert_eq!(window.hear(&mut code).threads_note(ROOT), Some(ThreadsNote::Loading));
    code.questions_grow_old();
    code.ask_again();
    assert_eq!(window.hear(&mut code).threads_note(ROOT), Some(ThreadsNote::Late));
    code.hear(Incoming::Children { parent: ROOT.into(), sessions: Vec::new() });
    assert_eq!(window.hear(&mut code).threads_note(ROOT), None);
}

// Text as it's written

fn delta(text: &str) -> Incoming {
    Incoming::Delta(StreamDelta {
        kind: DeltaKind::Text,
        session_id: ROOT.into(),
        assistant_message_id: "msg_2".into(),
        ordinal: Some(0),
        part_id: None,
        delta: text.into(),
        location: None,
        hub_at_us: None,
    })
}

fn reply(store: &Store) -> &Reply {
    let Some(Message::Reply(reply)) = store.talk(ROOT).unwrap().messages.last() else { panic!("no reply") };
    reply
}

#[test]
fn text_that_streams_on_after_a_lost_connection_waits_for_the_whole() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    step(&mut code, "msg_2");
    event(&mut code, "session.text.started", json!({"assistantMessageID": "msg_2", "ordinal": 0}));
    code.hear(delta("Hello, "));
    code.hear(Incoming::StreamDown(refused()));
    assert!(window.hear(&mut code).offline.is_some());
    code.hear(Incoming::Reconnected);
    code.hear(delta("there"));
    assert_eq!(reply(window.hear(&mut code)).text(), "Hello, ");
    assert_eq!(window.0.offline, None);
    let whole = json!({"assistantMessageID": "msg_2", "ordinal": 0, "text": "Hello, you there"});
    event(&mut code, "session.text.ended", whole);
    assert_eq!(reply(window.hear(&mut code)).text(), "Hello, you there");
}

#[test]
fn a_text_that_grows_is_told_piece_by_piece() {
    let (mut code, mut window) = (new(), Window::default());
    step(&mut code, "msg_2");
    event(&mut code, "session.text.started", json!({"assistantMessageID": "msg_2", "ordinal": 0}));
    code.hear(delta("Hello, "));
    window.hear(&mut code);
    code.hear(delta("there"));
    let news = code.poll();
    let piece = Update::Text { session: ROOT.into(), message: "msg_2".into(), part: 0, text: "there".into() };
    assert_eq!(news, [piece]);
}

/// Whatever comes in, and whenever the window listens, it ends up with the messages that the adapter has.
#[test]
fn the_window_ends_with_the_messages_of_the_server() {
    // A small deterministic generator: no seed to report, the same cases on every run.
    let mut state = 0x9e37_79b9_u32;
    let mut pick = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize % n
    };
    for _ in 0..200 {
        let (mut code, mut window) = (new(), Window::default());
        let mut replies = 0;
        for _ in 0..40 {
            let id = format!("msg_{replies}");
            match pick(8) {
                0 => {
                    replies += 1;
                    step(&mut code, &format!("msg_{replies}"));
                }
                1 if replies > 0 => {
                    event(&mut code, "session.text.started", json!({"assistantMessageID": id, "ordinal": 0}));
                }
                2 | 3 if replies > 0 => {
                    let Incoming::Delta(mut piece) = delta("more ") else { unreachable!() };
                    piece.assistant_message_id = id;
                    code.hear(Incoming::Delta(piece));
                }
                4 if replies > 0 => {
                    event(&mut code, "session.step.ended", json!({"assistantMessageID": id, "finish": "stop"}));
                }
                5 => {
                    say(&mut code, "hello");
                }
                6 => {
                    window.hear(&mut code);
                }
                _ => {
                    let id = say(&mut code, "lost");
                    code.hear(Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
                }
            }
        }
        let whole: Vec<Message> = code.talks[ROOT].talk.messages.iter().map(translate::message).collect();
        assert_eq!(window.hear(&mut code).talk(ROOT).unwrap().messages, whole);
    }
}

// Messages and answers on their way

#[test]
fn a_message_that_was_not_sent_comes_back() {
    let mut code = new();
    let id = say(&mut code, "hello");
    assert_eq!(store(&mut code).talk(ROOT).unwrap().messages.len(), 1);
    code.hear(Incoming::SendFailed { session: ROOT.into(), id: id.clone(), error: refused() });
    let news = code.poll();
    let back = news.iter().find_map(|news| match news {
        Update::NotSent { message, text, why, .. } => Some((message.clone(), text.clone(), why.clone())),
        _ => None,
    });
    let (message, text, why) = back.expect("it comes back");
    assert_eq!((message, &*text), (id.clone(), "hello"));
    assert!(matches!(why, Refusal::Failed(_)));
    assert!(news.contains(&Update::MessageGone { session: ROOT.into(), message: id }));
}

#[test]
fn an_answer_goes_out_once_and_can_be_given_again_when_it_got_lost() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    event(&mut code, "permission.asked", approval(ROOT));
    let answer = || Command::Answer { request: "per_ses_root".into(), answer: Answer::Once };
    code.send(Command::Answer { request: "per_ses_root".into(), answer: Answer::Dismiss });
    assert!(!asked.has(&code, "answer ses_root"), "that is no answer to an approval");
    code.send(answer());
    let twice = code.send(answer());
    assert_eq!(asked.take(&code).iter().filter(|asked| *asked == "answer ses_root").count(), 1);
    let news = code.poll();
    assert!(news.iter().any(|news| matches!(news, Update::Refused { ticket, .. } if *ticket == twice)));
    news.into_iter().for_each(|update| window.0.apply(update));
    assert!(window.0.answering("per_ses_root"));
    let path = "/api/session/ses_root/permission/per_ses_root/reply";
    code.hear(Incoming::Failed(WireError::new("POST", path, WireKind::TimedOut)));
    assert!(!window.hear(&mut code).answering("per_ses_root"));
    code.send(answer());
    event(&mut code, "permission.replied", json!({"requestID": "per_ses_root"}));
    let store = window.hear(&mut code);
    assert!(store.requests().is_empty() && !store.answering("per_ses_root"));
}

#[test]
fn what_can_not_be_done_is_refused_and_not_dropped() {
    let mut code = new();
    let ticket = code.send(Command::Archive { session: ROOT.into(), archived: true });
    let news = code.poll();
    let refused = news.iter().any(
        |news| matches!(news, Update::Refused { ticket: about, why: Refusal::NotSupported(_) } if *about == ticket),
    );
    assert!(refused, "{news:?}");
}

#[test]
fn a_project_outside_a_repository_is_not_told() {
    let mut code = new();
    let entry = |id: &str| parse_project(&json!({"id": id, "canonical": "/", "vcs": "git", "time": {}})).unwrap();
    code.hear(Incoming::Projects(vec![entry("global"), entry("p")]));
    let news = code.poll();
    assert!(news.iter().any(|news| matches!(news, Update::Projects(projects) if projects.len() == 1)));
}

#[test]
fn a_step_is_told_with_its_state() {
    let (mut code, mut window) = (new(), Window::default());
    step(&mut code, "msg_2");
    event(
        &mut code,
        "session.tool.input.started",
        json!({"assistantMessageID": "msg_2", "id": "call", "name": "shell"}),
    );
    let states = |store: &Store| reply(store).steps().map(|step| (step.tool.clone(), step.state)).collect::<Vec<_>>();
    assert_eq!(states(window.hear(&mut code)), [("shell".to_owned(), StepState::Waiting)]);
    assert_eq!(window.0.state(ROOT, None), State::Idle, "the server didn't say that anything runs");
}
