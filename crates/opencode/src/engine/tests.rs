use std::ops::ControlFlow;
use std::time::Duration;

use opencode_kit::async_task::async_queue;
use opencode_kit::client::{Request as Read, SESSION_INDEX_PATH};
use opencode_kit::wire_error::WireKind;
use serde_json::json;
use types::{Fits, Message, Reply, State, StepState, Store};

use super::*;
use crate::kinds::Kinds;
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

/// Makes the open conversation one that exists on the server, with nothing in it yet.
fn exists(code: &mut Opencode) {
    code.hear_info(session(ROOT, None, "/work", 1));
    code.hear(Incoming::Messages { session: ROOT.into(), messages: Vec::new() });
    code.hear(Incoming::Children { parent: ROOT.into(), sessions: Vec::new() });
}

fn page_of(list: Vec<theirs::Message>, older: Option<String>) -> Messages {
    Messages { list, authors: HashMap::new(), about: HashMap::new(), kinds: Kinds::default(), older }
}

/// Shows a session that the server has.
fn open(code: &mut Opencode, session: &str, directory: &str) {
    code.send(Command::Open { session: session.into(), directory: directory.into() });
}

fn say(code: &mut Opencode, text: &str) -> String {
    let id = code.message_id();
    let prompt = Prompt { id: id.clone(), text: text.into(), ..Prompt::default() };
    let place = Place::Folder("/work".into());
    code.send(Command::Start(Box::new(Start {
        session: ROOT.into(),
        place,
        parent: None,
        title: None,
        permissions: None,
        prompt,
    })));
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

// Requests that nobody answers

#[test]
fn what_becomes_of_requests_is_told_when_it_changes_and_asked_for_as_long_as_the_window_is_open() {
    let (mut code, asked) = opencode();
    let attend = |code: &mut Opencode, answer: Value| code.hear_call(Heard::Attended(Ok(answer)));
    code.send(Command::Attend);
    assert!(asked.has(&code, "attend after 0"));
    let told = |until: i64| json!({"waits": [{"id": "per_1", "until": until}], "denied": []});
    attend(&mut code, told(1_000_000));
    assert!(asked.has(&code, "attend after 10"));
    let mut window = Window::default();
    assert_eq!(window.hear(&mut code).denied_at("per_1"), Some(1_000_000));
    // It is worked out anew each time.
    attend(&mut code, told(1_000_900));
    assert!(!code.poll().iter().any(|update| matches!(update, Update::Overdue(_))));
    attend(&mut code, told(1_100_000));
    assert_eq!(window.hear(&mut code).denied_at("per_1"), Some(1_100_000));
    let example: Value = serde_json::from_str(include_str!("../../../../format/tasks/requests.json")).unwrap();
    code.hear_event("rpc.projectile-committing.tasks.requests", &example["told"]);
    assert_eq!(window.hear(&mut code).denied()[0].id, "per_push");

    // The server is away, and then it runs without the plugin. Neither is a new problem.
    asked.take(&code);
    code.hear_call(Heard::Attended(Err(refused())));
    assert!(asked.has(&code, "attend after 10"));
    assert_eq!(window.hear(&mut code).denied().len(), 1);
    let mut missing = refused();
    let message = Some("RPC is unavailable: projectile-committing.tasks".to_owned());
    missing.kind = WireKind::Status { status: 400, message, tag: None };
    code.hear_call(Heard::Attended(Err(missing)));
    let news = code.poll();
    assert_eq!(news, [Update::Overdue(types::Overdue::default())]);

    // What can't be read is said, once.
    for _ in 0..2 {
        attend(&mut code, json!({"waits": 1}));
    }
    assert_eq!(code.poll().iter().filter(|update| matches!(update, Update::Problem(_))).count(), 1);
}

#[test]
fn a_late_answer_is_on_its_way_until_the_server_took_it_or_not() {
    let (mut code, asked) = opencode();
    let mut window = Window::default();
    code.send(Command::AnswerLate { request: "per_push".into(), allow: true });
    assert!(asked.has(&code, "answer late per_push true"));
    assert!(window.hear(&mut code).answering("per_push"));
    code.hear_call(Heard::AnsweredLate { request: "per_push".into() });
    assert!(!window.hear(&mut code).answering("per_push"));
}

// Runs

#[test]
fn only_a_conversation_that_rests_without_an_agent_may_get_one() {
    let mut code = new();
    exists(&mut code);
    assert!(code.is_unnamed(ROOT));
    event(&mut code, "session.execution.started", json!({}));
    assert!(!code.is_unnamed(ROOT), "the agent would change in the middle of its work");
    event(&mut code, "session.execution.succeeded", json!({}));
    assert!(code.is_unnamed(ROOT));
    code.hear_info(session("ses_thread", Some(ROOT), "/work", 2));
    assert!(!code.is_unnamed("ses_thread"));
}

#[test]
fn a_run_goes_on_between_its_steps() {
    let (mut code, mut window) = (new(), Window::default());
    let id = say(&mut code, "hello");
    assert!(window.hear(&mut code).works(ROOT), "a run is expected");
    event(&mut code, "session.inbox.enqueued", json!({"inboxID": id}));
    event(&mut code, "session.execution.started", json!({}));
    step(&mut code, "msg_2");
    event(&mut code, "session.step.ended", json!({"assistantMessageID": "msg_2", "finish": "tool-calls"}));
    assert!(window.hear(&mut code).works(ROOT));
    event(&mut code, "session.execution.succeeded", json!({}));
    // One answer to the question at the start, and one to that at the end.
    code.hear(Incoming::Info(session(ROOT, None, "/work", 1)));
    code.hear(Incoming::Info(session(ROOT, None, "/work", 1)));
    assert!(!window.hear(&mut code).works(ROOT));
}

/// Whoever sends something when the agent is done has to know by then how it ended.
#[test]
fn the_end_of_a_run_is_told_with_how_it_ended() {
    let (mut code, mut window) = (new(), Window::default());
    let info = |busy, idle, outcome: &str| theirs::parse_session(&ran(ROOT, busy, idle, json!({"outcome": outcome})));
    code.hear(Incoming::Info(info(1, Some(2), "succeeded")));
    event(&mut code, "session.execution.started", json!({}));
    assert!(window.hear(&mut code).works(ROOT));
    // Somebody asked before the end, and the answer lands after it.
    code.refresh(ROOT);
    event(&mut code, "session.execution.interrupted", json!({"reason": "user"}));
    assert!(window.hear(&mut code).works(ROOT), "nobody knows yet how it ended");
    code.hear(Incoming::Info(info(3, None, "succeeded")));
    let store = window.hear(&mut code);
    assert_eq!((store.works(ROOT), store.session(ROOT).unwrap().outcome), (true, None), "that was the run before");
    code.hear(Incoming::Info(info(3, Some(4), "interrupted")));
    let news = code.poll();
    let ends = Update::Works { session: ROOT.into(), works: false };
    let end = news.iter().position(|news| *news == ends).expect("the end");
    let known = news[..end].iter().any(|news| {
        matches!(news, Update::Session(info) if info.outcome == Some(types::Outcome::Stopped) && (info.began, info.idle) == (Some(3), Some(4)))
    });
    assert!(known, "{news:?}");
    // One that begins meanwhile isn't over.
    for ty in ["started", "succeeded", "started"] {
        event(&mut code, &format!("session.execution.{ty}"), json!({}));
    }
    code.hear(Incoming::Info(info(5, None, "succeeded")));
    assert!(window.hear(&mut code).works(ROOT));
}

/// A program names the session that its own is shown under. That may be wrong, or written by an agent.
#[test]
fn a_session_is_shown_under_the_one_that_its_metadata_names() {
    let under = |id: &str, parent: &str, more: Value| {
        let mut info = ran(id, 1, Some(2), json!({"metadata": {"projectile-committing-parent": parent}}));
        info.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        info
    };
    let plain = |id: &str| ran(id, 1, Some(2), json!({}));
    let shown = |rows: Vec<Value>, id: &str| {
        let (mut code, mut window) = (new(), Window::default());
        code.hear_call(Heard::AllDetails { asked: code.sessions.now(), look: 1, sessions: Ok(rows) });
        let store = window.hear(&mut code);
        let info = store.session(id).unwrap();
        assert_eq!(store.family.parent(id), info.parent.as_deref());
        assert_eq!(info.permissions, None, "it says nothing about rights");
        (info.parent.clone(), store.family.root(id).map(str::to_owned))
    };
    let (own, below) = ((None, Some("ses_w".to_owned())), (Some("ses_c".to_owned()), Some("ses_c".to_owned())));
    let worker = |more| under("ses_w", "ses_c", more);
    assert_eq!(shown(vec![worker(json!({})), plain("ses_c")], "ses_w"), below);
    assert_eq!(shown(vec![plain("ses_c"), worker(json!({}))], "ses_w"), below);
    assert_eq!(shown(vec![worker(json!({}))], "ses_w"), own, "nobody knows that one");
    assert_eq!(shown(vec![plain("ses_c"), worker(json!({"projectID": "other"}))], "ses_w"), own);
    assert_eq!(shown(vec![under("ses_w", "ses_w", json!({}))], "ses_w"), own);
    assert_eq!(shown(vec![under("ses_w", "../ses_c", json!({})), plain("ses_c")], "ses_w"), own);
    let real = worker(json!({"parentID": "ses_p"}));
    assert_eq!(shown(vec![plain("ses_p"), plain("ses_c"), real], "ses_w").0.as_deref(), Some("ses_p"));
    // In a circle, also with one that really started the other, somebody is on top.
    for more in [json!({}), json!({"parentID": "ses_w"})] {
        for turned in [false, true] {
            let mut rows = vec![worker(json!({})), under("ses_c", "ses_w", more.clone())];
            if turned {
                rows.reverse();
            }
            let (_, top) = shown(rows, "ses_w");
            assert!(top.is_some(), "{more} {turned}");
        }
    }
}

/// A is shown under X, X was started by M, and M by A. Whatever arrives first, a list of conversations has one of them.
#[test]
fn a_circle_that_closes_with_a_real_parent_has_somebody_on_top() {
    let row = |id: &str, more: Value| ran(id, 1, Some(2), more);
    let a = row("ses_a", json!({"metadata": {"projectile-committing-parent": "ses_x"}}));
    let all = [a, row("ses_x", json!({"parentID": "ses_m"})), row("ses_m", json!({"parentID": "ses_a"}))];
    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let (mut code, mut window) = (new(), Window::default());
        for (look, at) in (1..).zip(order) {
            let details = crate::halts::Details::of(&all[at]);
            let session = all[at]["id"].as_str().unwrap().to_owned();
            code.hear_call(Heard::Details { session, look, details });
            code.hear_info(theirs::parse_session(&all[at]));
        }
        let store = window.hear(&mut code);
        for id in ["ses_a", "ses_x", "ses_m"] {
            assert_eq!(store.family.root(id), Some("ses_a"), "{order:?}: only what the metadata says gives way");
            assert_eq!(store.session(id).unwrap().parent.is_none(), id == "ses_a", "{order:?} {id}");
        }
    }
}

/// When it began nobody knew who works with which mode, and its first message wasn't there yet.
#[test]
fn a_session_that_an_agent_may_have_made_is_looked_at_once_at_its_next_step() {
    let (mut code, asked) = asking();
    let rules = crate::permissions::rules(PermissionMode::FullAccess, &[]);
    for (id, rules) in [("ses_made", json!(rules)), ("ses_theirs", json!([rules[0]]))] {
        event(&mut code, "session.created", json!({"sessionID": id, "permissions": rules}));
        assert!(!asked.has(&code, &format!("guard {id}")));
        let step = |code: &mut Opencode| {
            let model = json!({"id": "m", "providerID": "p"});
            event(
                code,
                "session.step.started",
                json!({"sessionID": id, "assistantMessageID": "msg_1", "model": model}),
            );
            asked.has(code, &format!("guard {id}"))
        };
        assert_eq!(step(&mut code), id == "ses_made", "{id}");
        // The server couldn't answer, so the next step tries again.
        for times in [1, 0] {
            let problem = Some(Stopped::Rules("not ready".into()));
            code.poll();
            code.hear_call(Heard::Guarded { session: id.into(), problem });
            let said = code.poll().iter().filter(|news| matches!(news, Update::Problem(_))).count();
            assert_eq!(said, if id == "ses_made" { times } else { 1 }, "{id}: it isn't said at every step");
            assert_eq!(step(&mut code), id == "ses_made", "{id}");
        }
        code.hear_call(Heard::Guarded { session: id.into(), problem: None });
        assert!(!step(&mut code), "{id}: its first message was there by then");
    }
}

#[test]
fn what_a_session_asks_shows_where_it_is_shown_until_that_one_is_gone() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    exists(&mut code);
    let metadata = json!({"projectile-committing-parent": ROOT});
    event(&mut code, "session.created", json!({"sessionID": "ses_w", "metadata": metadata}));
    assert!(asked.has(&code, "details ses_w"), "OpenCode's client leaves the metadata out");
    code.hear_info(session("ses_w", None, "/work", 1));
    let details = crate::halts::Details::of(&json!({"metadata": metadata}));
    code.hear_call(Heard::Details { session: "ses_w".into(), look: 1, details });
    assert_eq!(window.hear(&mut code).family.root("ses_w"), Some(ROOT));
    event(&mut code, "session.deleted", json!({}));
    assert_eq!(window.hear(&mut code).family.root("ses_w"), Some("ses_w"));
}

#[test]
fn a_run_that_fails_before_its_first_step_is_over() {
    let mut code = new();
    let id = say(&mut code, "hello");
    event(&mut code, "session.inbox.enqueued", json!({"inboxID": id}));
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
    // One answer to the question at the start, and one to that at the end.
    code.hear(Incoming::Info(session(ROOT, None, "/work", 1)));
    code.hear(Incoming::Info(session(ROOT, None, "/work", 1)));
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
        "background",
        "conversations",
        "details",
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

/// The client's list ends after the newest 500. They are shown at once, but only the rest makes it all of them.
#[test]
fn older_conversations_follow_the_newest_500() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    let row = |at: usize| session(&format!("ses_{at}"), None, "/a", 1);
    code.hear_lists((0..3).map(row).collect());
    window.hear(&mut code);
    asked.take(&code);
    let epoch = code.sessions.now();
    // Another 500 are newer now, so that none of the three is among them.
    code.hear(Incoming::Sessions { sessions: (10..510).map(row).collect(), epoch });
    assert_eq!(asked.take(&code), ["older conversations"], "the three aren't gone because they are old");
    let news = code.poll();
    assert_eq!(news.last(), Some(&Update::NewestSessions), "after the conversations themselves");
    assert!(!news.contains(&Update::AllSessions));
    news.into_iter().for_each(|update| window.0.apply(update));
    assert!(window.0.session("ses_509").is_some() && window.0.session("ses_2").is_some());

    code.hear_call(Heard::AllSessions { epoch, sessions: Err(refused()) });
    let trouble = &window.hear(&mut code).trouble;
    assert!(trouble.iter().any(|why| why.starts_with("The older conversations didn't load: ")), "{trouble:?}");
    code.ask_again();
    assert!(asked.take(&code).contains(&"conversations".to_owned()));

    let all = (1..3).chain(10..700).map(row).collect();
    code.hear_call(Heard::AllSessions { epoch, sessions: Ok(all) });
    let news = code.poll();
    assert!(news.iter().any(|news| matches!(news, Update::AllSessions)));
    news.into_iter().for_each(|update| window.0.apply(update));
    assert!(window.0.trouble.is_empty() && window.0.session("ses_699").is_some());
    assert_eq!(asked.take(&code), ["details", "lookup ses_0"], "only what isn't on the whole list may be gone");
}

/// Whatever fails and wherever the person reads of it.
#[test]
fn no_reason_shows_the_method_the_address_or_the_status_of_a_call() {
    use crate::reasons::tests::{all, assert_plain};
    for error in all() {
        let failed = |method, path: &str| Incoming::Failed(WireError::new(method, path, error.kind.clone()));
        let (mut code, _asked) = asking();
        exists(&mut code);
        let id = say(&mut code, "Go");
        for heard in [
            failed("GET", "/api/project"),
            failed("GET", SESSION_INDEX_PATH),
            failed("GET", "/api/session/ses_root/message?limit=80&order=desc"),
            failed("POST", "/api/session/ses_root/view?location%5Bdirectory%5D=%2Fwork"),
            Incoming::ActiveFailed(error.clone()),
            Incoming::SendFailed { session: ROOT.into(), id, error: error.clone() },
            Incoming::StreamDown(error.clone()),
        ] {
            code.hear(heard);
        }
        let stopped = calls::refusal(&error);
        code.hear_call(calls::refused(Some(Ticket(7)), stopped.clone()));
        code.hear_call(calls::refused(None, stopped));
        let mut reasons = Vec::new();
        for update in code.poll() {
            match update {
                Update::Problem(why) | Update::MessagesFailed { why, .. } => reasons.push(why),
                Update::Refused { why, .. } | Update::NotSent { why, .. } => reasons.push(why.words().to_owned()),
                // The address of the server says which one it is.
                Update::Offline(why) => reasons.push(why.replace("http://127.0.0.1:9", "")),
                Update::Trouble(trouble) => reasons.extend(trouble),
                _ => {}
            }
        }
        assert!(reasons.len() >= 7, "{reasons:?}");
        reasons.iter().for_each(|reason| assert_plain(reason));
    }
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

/// OpenCode's client makes a session without an id of an answer that has none in it.
#[test]
fn an_answer_without_a_session_is_none_and_the_question_stays_open() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    code.hear_lists(Vec::new());
    window.hear(&mut code);
    asked.take(&code);
    code.send(Command::LookUp { session: ROOT.into() });
    assert!(asked.has(&code, "lookup ses_root"));
    code.hear(Incoming::Info(theirs::parse_session(&Value::Null)));
    window.hear(&mut code);
    assert!(window.0.session("").is_none());
    code.questions_grow_old();
    code.alarm_rings();
    let again = asked.take(&code);
    assert!(again.contains(&"lookup ses_root".to_owned()) && !again.contains(&"lookup ".to_owned()), "{again:?}");
    // Nor when everything is read again after a lost connection.
    for _ in 0..2 {
        code.hear(Incoming::Reconnected);
        code.hear_lists(vec![theirs::parse_session(&Value::Null)]);
        let again = asked.take(&code);
        assert!(!again.iter().any(|asked| asked.ends_with(' ')), "{again:?}");
    }
    assert!(window.hear(&mut code).session("").is_none());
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
    asked.take(&code);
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
fn a_server_with_another_password_is_said_in_plain_words() {
    let mut code = new();
    let mut error = refused();
    error.kind = crate::testing::WireKind::Status { status: 401, tag: None, message: Some("Authentication".into()) };
    code.hear(Incoming::StreamDown(error));
    let news = code.poll();
    let why = news.iter().find_map(|update| if let Update::Offline(why) = update { Some(why) } else { None });
    let why = why.expect("it is said");
    assert!(
        why.contains("another password. Close the app")
            && why.starts_with("The agents can't be reached right now")
            && !why.contains("401"),
        "{why}"
    );
}

#[test]
fn a_server_that_stays_away_is_said_once() {
    let offline = |code: &mut Opencode| -> usize {
        code.poll().iter().filter(|update| matches!(update, Update::Offline(_))).count()
    };
    let mut code = new();
    code.hear(Incoming::StreamDown(refused()));
    assert_eq!(offline(&mut code), 1);
    code.hear(Incoming::StreamDown(refused()));
    assert!(code.poll().is_empty(), "each try to connect again would draw the window");
    let mut other = refused();
    other.kind = crate::testing::WireKind::Status { status: 401, tag: None, message: None };
    code.hear(Incoming::StreamDown(other));
    assert_eq!(offline(&mut code), 1, "another reason is news");
    code.hear(Incoming::Reconnected);
    code.poll();
    code.hear(Incoming::StreamDown(refused()));
    assert_eq!(offline(&mut code), 1, "it was there in between");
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
        let talk = window.hear(&mut code).talk(ROOT).unwrap();
        let waits = |message: &Message| talk.waiting.iter().any(|waiting| waiting.message.id == message.id());
        let whole = code.talks[ROOT].talk.messages.iter().map(|message| code.talks[ROOT].told(message, None));
        let whole = whole.filter(|message| !waits(message));
        assert_eq!(talk.messages, whole.collect::<Vec<_>>());
    }
}

/// With a comparison of each message with all others, a window that was open for a day drew six pictures a second.
#[test]
fn a_new_piece_of_text_costs_little_in_a_long_conversation() {
    let mut costs = Vec::new();
    for messages in [100, 3_000] {
        let mut code = new();
        exists(&mut code);
        let user = |at: usize| theirs::Message::User { id: format!("msg_1{at:05}"), text: "Light it.".into() };
        code.hear(Incoming::Messages { session: ROOT.into(), messages: (0..messages).map(user).collect() });
        code.poll();
        step(&mut code, "msg_2");
        event(&mut code, "session.text.started", json!({"assistantMessageID": "msg_2", "ordinal": 0}));
        code.hear(delta("The "));
        code.poll();
        _ = ["compared", "translated"].map(work::count);
        code.hear(delta("lamp"));
        assert!(code.poll().iter().any(|news| matches!(news, Update::Text { text, .. } if text == "lamp")));
        assert_eq!(work::count("translated"), 1, "only the one that is being written");
        costs.push(work::count("compared"));
    }
    assert!(costs[1] <= 2 * 3_001, "each message is looked at once or twice: {costs:?}");
}

#[test]
fn a_step_far_back_finds_what_is_gone_without_comparing_all_with_all() {
    let mut code = new();
    exists(&mut code);
    let user = |at: usize| theirs::Message::User { id: format!("msg_1{at:05}"), text: "Light it.".into() };
    code.hear(Incoming::Messages { session: ROOT.into(), messages: (0..3_000).map(user).collect() });
    code.poll();
    work::count("compared");
    event(&mut code, "session.revert.committed", json!({"to": "msg_101500"}));
    let news = code.poll();
    let gone = news.iter().filter(|news| matches!(news, Update::MessageGone { .. })).count();
    assert_eq!(gone, 1_500);
    assert!(work::count("compared") <= 4 * 3_000);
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
    code.hear_call(Heard::Answered { request: "per_ses_root".into(), taken: Some(false) });
    assert!(!window.hear(&mut code).answering("per_ses_root"));
    code.send(answer());
    event(&mut code, "permission.replied", json!({"requestID": "per_ses_root"}));
    code.hear_call(Heard::Answered { request: "per_ses_root".into(), taken: Some(true) });
    let store = window.hear(&mut code);
    assert!(store.requests().is_empty() && !store.answering("per_ses_root"));
}

fn send(code: &mut Opencode, prompt: Prompt, when: When) -> Vec<Update> {
    code.send(Command::Send { session: ROOT.into(), prompt, when });
    code.poll()
}

/// How the approval `id` ended, as far as was told now.
fn ended(news: &[Update], id: &str) -> Option<Ended> {
    let at = news.iter().position(|news| *news == Update::Answered(id.into()))?;
    match &news[at.checked_sub(1).expect("the way it ended comes first")] {
        Update::Ended { request, how } if request == id => Some(*how),
        other => panic!("{other:?}"),
    }
}

#[test]
fn it_is_told_how_a_request_ended() {
    let asked = |ids: &[&str]| {
        let (mut code, _asked) = asking();
        exists(&mut code);
        for id in ids {
            let data = json!({"id": id, "sessionID": ROOT, "action": "shell", "resources": ["ls"], "save": ["ls *"]});
            event(&mut code, "permission.asked", data);
        }
        assert!(!code.poll().is_empty());
        code
    };
    let send = |code: &mut Opencode, id: &str, answer| code.send(Command::Answer { request: id.into(), answer });
    let replied = |code: &mut Opencode, id: &str, reply: &str| {
        event(code, "permission.replied", json!({"requestID": id, "reply": reply}));
    };
    let taken = |code: &mut Opencode, id: &str, taken| code.hear_call(Heard::Answered { request: id.into(), taken });
    let list = |code: &mut Opencode| {
        code.read_requests(ROOT.into(), String::new());
        let epoch = code.requests_read();
        requests_of(code, ROOT, "", epoch);
    };

    // The server's event comes before its word for the answer, and a list that lacks it too.
    let mut code = asked(&["a"]);
    send(&mut code, "a", Answer::Once);
    replied(&mut code, "a", "once");
    list(&mut code);
    assert_eq!(ended(&code.poll(), "a"), None, "whose answer it was isn't known yet");
    taken(&mut code, "a", Some(true));
    assert_eq!(ended(&code.poll(), "a"), Some(Ended::Here));

    // Somebody else was faster, and the answer from here came too late or got lost.
    for (word, how) in [(Some(false), Ended::Elsewhere), (None, Ended::Unknown)] {
        let mut code = asked(&["a"]);
        send(&mut code, "a", Answer::Once);
        replied(&mut code, "a", "once");
        taken(&mut code, "a", word);
        assert_eq!(ended(&code.poll(), "a"), Some(how));
    }
    let mut code = asked(&["a"]);
    replied(&mut code, "a", "reject");
    assert_eq!(ended(&code.poll(), "a"), Some(Ended::Elsewhere));

    // One answer decides others too, but not those that were answered otherwise.
    for (answer, reply) in [(Answer::Reject, "reject"), (Answer::Always, "always")] {
        let mut code = asked(&["a", "b", "c"]);
        send(&mut code, "a", answer.clone());
        replied(&mut code, "a", reply);
        replied(&mut code, "b", reply);
        replied(&mut code, "c", "once");
        let news = code.poll();
        assert_eq!((ended(&news, "b"), ended(&news, "c")), (None, Some(Ended::Elsewhere)), "whose it was isn't known");
        taken(&mut code, "a", Some(true));
        assert_eq!(ended(&code.poll(), "b"), Some(Ended::Here), "{reply}");
        // One that was asked for after that was answered by somebody else, however soon.
        let data = json!({"id": "d", "sessionID": ROOT, "action": "shell", "resources": ["ls"], "save": ["ls *"]});
        event(&mut code, "permission.asked", data);
        code.poll();
        replied(&mut code, "d", reply);
        assert_eq!(ended(&code.poll(), "d"), Some(Ended::Elsewhere), "{reply}");

        // Somebody else was faster with the first one, so the others are theirs too.
        let mut code = asked(&["a", "b"]);
        send(&mut code, "a", answer);
        replied(&mut code, "a", reply);
        replied(&mut code, "b", reply);
        taken(&mut code, "a", Some(false));
        assert_eq!(ended(&code.poll(), "b"), Some(Ended::Elsewhere), "{reply}");
    }

    // The agent was stopped: the server drops it without a word.
    let mut code = asked(&["a"]);
    list(&mut code);
    assert_eq!(ended(&code.poll(), "a"), Some(Ended::Unanswered));
    // That can also mean that the answer was missed.
    let mut code = asked(&["a"]);
    code.hear(Incoming::StreamDown(refused()));
    code.hear(Incoming::Reconnected);
    list(&mut code);
    assert_eq!(ended(&code.poll(), "a"), Some(Ended::Unknown));
}

/// The next message makes a step back final. The server cuts the conversation there, and names the message only later.
#[test]
fn a_message_after_a_step_back_stays_when_the_hidden_ones_go() {
    let texts = |window: &Window| {
        let talk = window.0.talk(ROOT).unwrap();
        let text = |message: &Message| match message {
            Message::User(message) => message.text.clone(),
            Message::Reply(reply) => reply.text(),
            other => panic!("{other:?}"),
        };
        talk.messages.iter().map(text).collect::<Vec<_>>()
    };
    let user = |id: &str| theirs::Message::User { id: id.into(), text: id.to_owned().into() };
    let page = |code: &mut Opencode, asked, ids: &[&str]| {
        let messages = page_of(ids.iter().map(|id| user(id)).collect(), None);
        code.hear_call(Heard::Page { session: ROOT.into(), asked, messages });
    };
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    page(&mut code, 1, &["msg_1", "msg_2", "msg_3"]);
    code.reload(ROOT, false);
    let early = code.talks[ROOT].asked();
    code.send(Command::Rewind { session: ROOT.into(), to: "msg_2".into(), files: false, overwrite: false });
    // The person writes before the word about the step back is there.
    let prompt = Prompt { id: code.message_id(), text: "Instead".into(), ..Prompt::default() };
    let id = prompt.id.clone();
    code.send(Command::Send { session: ROOT.into(), prompt, when: When::Now });
    event(&mut code, "session.revert.staged", json!({"revert": {"messageID": "msg_2"}}));
    code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
    event(&mut code, "session.revert.committed", json!({"to": "msg_2"}));
    window.hear(&mut code);
    assert_eq!(texts(&window), ["msg_1", "Instead"]);
    // What was asked for before that still has them.
    page(&mut code, early, &["msg_1", "msg_2", "msg_3"]);
    window.hear(&mut code);
    assert_eq!(texts(&window), ["msg_1", "Instead"]);

    // Another window goes back, and the message goes too: the server has named it, so it's no new one.
    code.reload(ROOT, false);
    let asked = code.talks[ROOT].asked();
    page(&mut code, asked, &["msg_1", &id]);
    event(&mut code, "session.revert.committed", json!({"to": "msg_1"}));
    window.hear(&mut code);
    assert!(texts(&window).is_empty(), "{:?}", texts(&window));
}

/// The adapter changes the model before it sends the message, so the line that says so stands before it from the start, in
/// the window that sent it too.
#[test]
fn what_the_server_puts_before_a_message_stands_before_it_while_it_is_on_its_way() {
    let model = |id: &str| json!({"id": id, "providerID": "p"});
    let line = json!({"id": "msg_switch", "type": "model-switched", "model": model("new"), "previous": model("old"),
        "time": {"created": 5}});
    let user = |id: &str| theirs::Message::User { id: id.into(), text: id.to_owned().into() };
    // It comes as an event, or in a page that was asked for before the message was there.
    for (by_event, is_taken) in [(true, false), (true, true), (false, false), (false, true)] {
        let (mut code, mut window) = (new(), Window::default());
        exists(&mut code);
        code.hear_call(Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(vec![user("msg_1")], None) });
        let prompt = Prompt { id: code.message_id(), text: "Go".into(), ..Prompt::default() };
        let id = prompt.id.clone();
        code.send(Command::Send { session: ROOT.into(), prompt, when: When::Now });
        if is_taken {
            code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
        }
        if by_event {
            let data = json!({"model": model("new"), "previous": model("old"), "eventID": "evt_switch"});
            event(&mut code, "session.model.selected", data);
        } else {
            let row = theirs::parse_message(&line).unwrap();
            let asked = code.talks[ROOT].asked();
            let messages = page_of(vec![user("msg_1"), row], None);
            code.hear_call(Heard::Page { session: ROOT.into(), asked, messages });
        }
        event(&mut code, "session.inbox.enqueued", json!({"inboxID": id}));
        step(&mut code, "msg_reply");
        window.hear(&mut code);
        let talk = window.0.talk(ROOT).unwrap();
        let kinds = talk.messages.iter().map(|message| match message {
            Message::User(message) => message.text.as_str(),
            Message::Notice(notice) => &notice.text,
            Message::Reply(_) => "the reply",
            other => panic!("{other:?}"),
        });
        let kinds: Vec<&str> = kinds.collect();
        assert_eq!(kinds.len(), 4, "{by_event} {is_taken}: {kinds:?}");
        assert!(kinds[1].starts_with("The model is"), "{by_event} {is_taken}: {kinds:?}");
        assert_eq!((kinds[0], kinds[2], kinds[3]), ("msg_1", "Go", "the reply"), "{by_event} {is_taken}");
    }
}

/// Whoever took it back, in whichever window.
#[test]
fn a_message_that_was_taken_back_goes_from_the_conversation() {
    // It is heard, or it happened while the connection was gone. The last one still waits, and one that the server took only
    // after it was asked can be missing in both answers.
    for (heard, waits, late) in
        [(true, false, false), (false, false, false), (false, true, false), (false, false, true)]
    {
        let (mut code, mut window) = (new(), Window::default());
        exists(&mut code);
        code.hear_call(Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(Vec::new(), None) });
        event(&mut code, "session.execution.started", json!({}));
        let prompt = Prompt { id: code.message_id(), text: "Go".into(), ..Prompt::default() };
        let id = prompt.id.clone();
        code.send(Command::Send { session: ROOT.into(), prompt, when: When::Now });
        let accept = |code: &mut Opencode| code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
        if !late {
            accept(&mut code);
        }
        window.hear(&mut code);
        let asked = code.talks.get_mut(ROOT).unwrap().ask();
        if late {
            accept(&mut code);
        }
        if heard {
            event(&mut code, "session.inbox.cancelled", json!({"inboxID": id}));
        }
        let message = types::UserMessage { id: id.clone(), text: "Go".into(), ..types::UserMessage::default() };
        let waiting = if waits { vec![Waiting { message, when: When::Now }] } else { Vec::new() };
        code.hear_call(Heard::Page { session: ROOT.into(), asked, messages: page_of(Vec::new(), None) });
        code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting: Ok(waiting) });
        // The run ends, so nothing hides what is in the conversation.
        event(&mut code, "session.execution.succeeded", json!({}));
        let talk = window.hear(&mut code).talk(ROOT).unwrap();
        let there = talk.messages.iter().any(|message| message.id() == id)
            || talk.waiting.iter().any(|waiting| waiting.message.id == id);
        assert_eq!(there, waits || late, "{heard} {waits} {late}");
    }
}

/// The notice stands while it is true and helps, in the folder that it is about.
#[test]
fn why_nobody_is_known_to_answer_is_told_until_it_is_over() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    let file = || Answers::Unreadable(vec!["/home/me/opencode.json".into()]);
    let new = |answers| Heard::Answers { directory: "/work".into(), answers };
    let now = |answers| Heard::AnswersNow { directory: "/work".into(), answers };
    let lead = || Answers::Agent("lead".into());
    for (why, words) in [
        (file(), "/home/me/opencode.json can't be read, so it isn't known who answers in /work."),
        (Answers::Unfit, "The settings name an agent for /work that isn't there"),
        (
            Answers::Nobody(vec!["/a.json".into()]),
            "No agent can answer in /work: all of them are switched off in the settings (/a.json).",
        ),
        (Answers::Unknown, "It isn't known who answers in this conversation, because that couldn't be read in time."),
    ] {
        // What ends it: a new conversation that has an agent, a folder that is gone, and a new connection.
        for end in 0..3 {
            code.hear_call(new(why.clone()));
            let store = window.hear(&mut code);
            let told = store.unanswered("/work").cloned().unwrap();
            assert!(told.why.len() == 1 && told.why[0].starts_with(words), "{told:?}");
            assert_eq!(told.begun, why == Answers::Unknown);
            assert!(store.unanswered("/other").is_none() && store.trouble.is_empty());
            // No answer says nothing new.
            code.hear_call(now(Answers::Unknown));
            assert_eq!(window.hear(&mut code).unanswered("/work"), Some(&told));
            match end {
                0 => code.hear_call(new(lead())),
                1 => code.hear_call(now(Answers::NoFolder)),
                _ => code.hear(Incoming::Reconnected),
            }
            assert!(window.hear(&mut code).unanswered("/work").is_none(), "{words} {end}");
        }
        // Mended. But a conversation that has no agent because the server was slow still has none.
        let is_unknown = why == Answers::Unknown;
        code.hear_call(new(why));
        code.hear_call(now(lead()));
        assert_eq!(window.hear(&mut code).unanswered("/work").is_some(), is_unknown, "{words}");
        code.hear_call(new(lead()));
    }
    // Another window knows of it. This one asks when a conversation without an agent is opened, once.
    let looks =
        |asked: &Asked, code: &Opencode| asked.take(code).iter().filter(|a| *a == "who answers in /work").count();
    let page = || Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(Vec::new(), None) };
    asked.take(&code);
    exists(&mut code);
    code.hear_call(page());
    code.hear_call(page());
    assert_eq!(looks(&asked, &code), 1);
    code.hear_call(now(Answers::Unknown));
    assert!(window.hear(&mut code).unanswered("/work").is_none(), "nobody can tell that later");
    open(&mut code, ROOT, "/work");
    code.hear_call(page());
    code.hear_call(now(Answers::Unfit));
    assert!(window.hear(&mut code).unanswered("/work").is_some());
    code.hear_call(new(lead()));
    let led = json!({"id": "ses_led", "agent": "lead", "location": {"directory": "/work"}, "time": {"created": 1, "updated": 1}});
    code.hear_info(theirs::parse_session(&led));
    open(&mut code, "ses_led", "/work");
    code.hear_call(Heard::Page { session: "ses_led".into(), asked: 1, messages: page_of(Vec::new(), None) });
    asked.take(&code);
    code.hear_call(now(Answers::Unfit));
    assert!(window.hear(&mut code).unanswered("/work").is_none(), "that one has its agent");
    // It is looked at again from time to time, and a late answer brings nothing back.
    code.hear_call(new(file()));
    code.hear_call(Heard::Picked { session: "ses_a".into() });
    assert_eq!(window.hear(&mut code).unanswered("/work").unwrap().except, ["ses_a"]);
    asked.take(&code);
    code.nameless_asked.clear();
    assert!(code.outstanding());
    code.ask_again();
    code.ask_again();
    assert_eq!(asked.take(&code).iter().filter(|asked| *asked == "who answers in /work").count(), 1);
    code.hear_call(new(lead()));
    code.hear_call(now(file()));
    assert!(window.hear(&mut code).unanswered("/work").is_none());
}

/// The adapter takes it out of the server's queue for that and puts it back. A list from in between doesn't name it.
#[test]
fn a_waiting_message_that_is_changed_never_looks_read_with_its_old_text() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    code.hear_call(Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(Vec::new(), None) });
    event(&mut code, "session.execution.started", json!({}));
    let id = code.message_id();
    let prompt = Prompt { id: id.clone(), text: "Old".into(), ..Prompt::default() };
    code.send(Command::Send { session: ROOT.into(), prompt, when: When::Now });
    code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
    window.hear(&mut code);
    code.send(Command::Rewrite { session: ROOT.into(), message: id.clone(), text: "New".into() });
    let asked = code.talks.get_mut(ROOT).unwrap().ask();
    code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting: Ok(Vec::new()) });
    let talk = window.hear(&mut code).talk(ROOT).unwrap();
    assert!(!talk.messages.iter().any(|message| message.id() == id), "the agent hasn't read it");
    assert_eq!(talk.waiting.iter().map(|waiting| &*waiting.message.text).collect::<Vec<_>>(), ["New"]);
}

/// The agent can read a message before the server has said that it took it. Every list was asked for before that then, so none of
/// them can tell, and none comes after.
#[test]
fn a_message_that_is_read_as_soon_as_it_is_sent_does_not_wait_for_good() {
    for list_comes_last in [false, true] {
        let (mut code, mut window) = (new(), Window::default());
        exists(&mut code);
        code.hear_call(Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(Vec::new(), None) });
        event(&mut code, "session.execution.started", json!({}));
        let id = code.message_id();
        let prompt = Prompt { id: id.clone(), text: "Second".into(), ..Prompt::default() };
        code.send(Command::Send { session: ROOT.into(), prompt, when: When::Now });
        let waits = |window: &Window| window.0.talk(ROOT).unwrap().waiting.len();
        window.hear(&mut code);
        assert_eq!(waits(&window), 1);
        event(&mut code, "session.inbox.enqueued", json!({"inboxID": id}));
        let asked = code.talks.get_mut(ROOT).unwrap().ask();
        let row = Waiting {
            message: UserMessage { id: id.clone(), text: "Second".into(), ..UserMessage::default() },
            when: When::Now,
        };
        let list = |code: &mut Opencode| {
            code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting: Ok(vec![row.clone()]) });
        };
        if !list_comes_last {
            list(&mut code);
        }
        event(&mut code, "session.inbox.delivered", json!({"inboxID": id}));
        if list_comes_last {
            list(&mut code);
        }
        code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
        window.hear(&mut code);
        assert_eq!(waits(&window), 0, "the list comes last: {list_comes_last}");
    }
}

/// The server is down, or stopped the message: it is in the text box again, and nowhere else.
#[test]
fn a_changed_message_that_comes_back_to_the_person_does_not_wait_any_more() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    code.hear_call(Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(Vec::new(), None) });
    event(&mut code, "session.execution.started", json!({}));
    let id = code.message_id();
    let prompt = Prompt { id: id.clone(), text: "Old".into(), ..Prompt::default() };
    code.send(Command::Send { session: ROOT.into(), prompt, when: When::Queued });
    code.send(Command::Rewrite { session: ROOT.into(), message: id.clone(), text: "New".into() });
    assert_eq!(window.hear(&mut code).talk(ROOT).unwrap().waiting.len(), 1);
    code.hear(Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
    assert_eq!(window.hear(&mut code).talk(ROOT).unwrap().waiting, []);
}

/// What the person saw at once wasn't done, and another window took one back meanwhile.
#[test]
fn a_change_that_was_refused_gives_way_to_what_the_server_says() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    code.hear_call(Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(Vec::new(), None) });
    event(&mut code, "session.execution.started", json!({}));
    let row = |id: &str| Waiting {
        message: UserMessage { id: id.into(), text: id.into(), ..UserMessage::default() },
        when: When::Queued,
    };
    let list = |code: &mut Opencode, ids: &[&str]| {
        let asked = code.talks.get_mut(ROOT).unwrap().asked();
        let waiting = ids.iter().map(|id| row(id)).collect();
        code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting: Ok(waiting) });
    };
    let shown = |window: &mut Window, code: &mut Opencode| -> Vec<String> {
        let waiting = &window.hear(code).talk(ROOT).unwrap().waiting;
        waiting.iter().map(|waiting| waiting.message.id.clone()).collect()
    };
    list(&mut code, &["a", "b", "c"]);
    assert_eq!(shown(&mut window, &mut code), ["a", "b", "c"]);
    code.send(Command::Order { session: ROOT.into(), messages: ["c", "b", "a"].map(str::to_owned).into() });
    assert_eq!(shown(&mut window, &mut code), ["c", "b", "a"], "it shows at once");
    code.hear_call(Heard::Requeued { session: ROOT.into(), touched: true });
    list(&mut code, &["a", "c"]);
    assert_eq!(shown(&mut window, &mut code), ["a", "c"]);
}

/// Several messages in a row, each with a model of its own.
#[test]
fn what_the_server_puts_before_a_message_stands_behind_those_that_the_agent_has() {
    let model = |id: &str| json!({"id": id, "providerID": "p"});
    for is_delivered in [true, false] {
        let (mut code, mut window) = (new(), Window::default());
        exists(&mut code);
        code.hear_call(Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(Vec::new(), None) });
        let first = say(&mut code, "One");
        if is_delivered {
            event(&mut code, "session.inbox.delivered", json!({"inboxID": first}));
        }
        say(&mut code, "Two");
        let data = json!({"model": model("new"), "previous": model("old"), "eventID": "evt_switch"});
        event(&mut code, "session.model.selected", data);
        window.hear(&mut code);
        let messages = window.0.talk(ROOT).unwrap().messages.iter();
        let at = messages.clone().position(|message| matches!(message, Message::Notice(_))).unwrap();
        // The second one waits, so it doesn't stand there yet.
        assert_eq!((messages.count(), at), (2, usize::from(is_delivered)));
    }
}

/// Nobody had to read the messages between a message and the step back to it.
#[test]
fn a_message_that_the_step_back_hides_goes_even_when_no_page_named_it() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    let id = say(&mut code, "Hello");
    code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
    event(&mut code, "session.inbox.enqueued", json!({"inboxID": id}));
    event(&mut code, "session.execution.started", json!({}));
    event(&mut code, "session.execution.succeeded", json!({}));
    let prompt = Prompt { id: code.message_id(), text: "And".into(), ..Prompt::default() };
    code.send(Command::Send { session: ROOT.into(), prompt, when: When::Now });
    assert_eq!(window.hear(&mut code).talk(ROOT).unwrap().messages.len(), 2);
    code.send(Command::Rewind { session: ROOT.into(), to: id.clone(), files: false, overwrite: false });
    event(&mut code, "session.revert.committed", json!({"to": id}));
    assert!(window.hear(&mut code).talk(ROOT).unwrap().messages.is_empty());
}

/// On a busy computer the server's events come up to seconds late, so the end of the run before can come after a message was
/// sent, and after the server has begun with it.
#[test]
fn the_late_end_of_a_run_before_does_not_end_the_one_of_a_new_message() {
    let mut code = new();
    let mut window = Window::default();
    exists(&mut code);
    let post = |code: &mut Opencode, text: &str| {
        let id = code.message_id();
        let prompt = Prompt { id: id.clone(), text: text.into(), ..Prompt::default() };
        code.send(Command::Send { session: ROOT.into(), prompt, when: When::Now });
        code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
        id
    };
    let heard = |code: &mut Opencode, ty: &str, id: &str| event(code, ty, json!({"inboxID": id}));
    let nothing_waits = |code: &mut Opencode| {
        let asked = code.talks.get_mut(ROOT).unwrap().ask();
        code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting: Ok(Vec::new()) });
    };
    let reply = |code: &mut Opencode, reply: &str| {
        step(code, reply);
        event(code, "session.step.ended", json!({"assistantMessageID": reply, "finish": "stop"}));
    };
    let one = post(&mut code, "one");
    heard(&mut code, "session.inbox.enqueued", &one);
    event(&mut code, "session.execution.started", json!({}));
    heard(&mut code, "session.inbox.delivered", &one);
    let two = post(&mut code, "two");
    reply(&mut code, "msg_r1");
    event(&mut code, "session.execution.succeeded", json!({}));
    let works = |code: &Opencode| code.talks[ROOT].busy(&code.runs);
    assert!(works(&code), "the server has the second message");
    let three = post(&mut code, "three");
    heard(&mut code, "session.inbox.enqueued", &two);
    event(&mut code, "session.execution.started", json!({}));
    heard(&mut code, "session.inbox.delivered", &two);
    reply(&mut code, "msg_r2");
    heard(&mut code, "session.inbox.enqueued", &three);
    heard(&mut code, "session.inbox.delivered", &three);
    reply(&mut code, "msg_r3");
    nothing_waits(&mut code);
    let ids: Vec<String> =
        window.hear(&mut code).talk(ROOT).unwrap().messages.iter().map(|m| m.id().to_owned()).collect();
    assert_eq!(ids, [&one, "msg_r1", &two, "msg_r2", &three, "msg_r3"]);
    event(&mut code, "session.execution.succeeded", json!({}));
    assert!(!works(&code), "all of them are read");
}

/// The agent worked for somebody else in between, and the window thought that it rests.
#[test]
fn what_is_told_before_a_message_arrived_stands_before_it() {
    let mut code = new();
    exists(&mut code);
    let id = code.message_id();
    let prompt = Prompt { id: id.clone(), text: "Go".into(), ..Prompt::default() };
    code.send(Command::Send { session: ROOT.into(), prompt, when: When::Now });
    event(&mut code, "session.execution.started", json!({}));
    step(&mut code, "msg_before");
    event(&mut code, "session.execution.succeeded", json!({}));
    let works = |code: &Opencode| code.talks[ROOT].busy(&code.runs);
    assert!(works(&code));
    event(&mut code, "session.inbox.enqueued", json!({"inboxID": id}));
    assert!(works(&code), "its own run is still to come");
    event(&mut code, "session.execution.started", json!({}));
    event(&mut code, "session.inbox.delivered", json!({"inboxID": id}));
    step(&mut code, "msg_reply");
    let ids: Vec<&str> = code.talks[ROOT].talk.messages.iter().map(|message| message.id()).collect();
    assert_eq!(ids, ["msg_before", &id, "msg_reply"]);
    event(&mut code, "session.execution.succeeded", json!({}));
    assert!(!works(&code));
}

/// The server has it under another id, so only a list without any message that could be it says that it was read.
#[test]
fn a_shortcut_comes_back_unless_it_was_read_for_sure() {
    for (by, comes_back) in [
        (vec![Author::Unknown], true),
        (vec![Author::User, Author::Unknown], true),
        (vec![], false),
        // The user's own message, and one of an agent.
        (vec![Author::User, Author::Agent("ses_a".into())], false),
    ] {
        let mut code = new();
        exists(&mut code);
        event(&mut code, "session.execution.started", json!({}));
        let shortcut = Some("command:say".into());
        let prompt = Prompt { id: "msg_a".into(), text: "the sea".into(), shortcut, ..Prompt::default() };
        code.send(Command::Send { session: ROOT.into(), prompt, when: When::Queued });
        code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: "msg_a".into() });
        let row = |(at, by): (usize, &Author)| Waiting {
            message: UserMessage {
                id: format!("msg_{at}"),
                text: "Say it of the sea".into(),
                by: by.clone(),
                ..UserMessage::default()
            },
            when: When::Queued,
        };
        let asked = code.talks.get_mut(ROOT).unwrap().ask();
        let waiting = Ok(by.iter().enumerate().map(row).collect());
        code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting });
        // Somebody else's, which begins to wait later.
        let asked = code.talks.get_mut(ROOT).unwrap().ask();
        let waiting = Ok(vec![row((9, &Author::Unknown))]);
        code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting });
        code.poll();
        event(&mut code, "session.deleted", json!({}));
        let news = code.poll();
        let back: Vec<_> = news
            .iter()
            .filter_map(|news| match news {
                Update::NotSent { message, text, why: Refusal::Unsure(_), .. } => Some((&**message, &**text)),
                _ => None,
            })
            .collect();
        assert_eq!(back, [("msg_a", "the sea")][..usize::from(comes_back)], "{by:?}");
    }
}

/// Nobody waits for an event that can't come any more, or that nobody can tell from others.
#[test]
fn a_run_ends_also_when_no_event_told_that_its_message_arrived() {
    for case in 0..4 {
        let mut runs = Runs::default();
        let mut talk = Talk::new(ROOT.into(), "/work".into(), true);
        let message = |id: &str| UserMessage { id: id.into(), ..UserMessage::default() };
        match case {
            0 | 1 => _ = talk.post(message("a"), When::Now, &mut runs),
            2 => {
                talk.post(message("a"), When::Now, &mut runs);
                talk.post(message("b"), When::Now, &mut runs);
                talk.give_back("a");
                talk.arrived("b", &mut runs);
            }
            _ => _ = talk.post_shortcut(message("a"), &mut runs),
        }
        match case {
            0 => talk.gap(),
            1 => talk.listen(true),
            _ => {}
        }
        assert!(talk.busy(&runs), "{case}");
        runs.changed(ROOT, true);
        runs.changed(ROOT, false);
        assert!(!talk.busy(&runs), "{case}");
    }
}

/// Whatever the events said, a page has the messages in their order.
#[test]
fn a_page_puts_messages_right_that_stand_in_another_order() {
    let mut runs = Runs::default();
    let mut talk = Talk::new(ROOT.into(), "/work".into(), true);
    let user = |id: &str| theirs::Message::User { id: id.into(), text: id.into() };
    for ids in [["a", "b", "c"], ["a", "c", "b"]] {
        let asked = talk.ask_page();
        talk.messages(ids.map(user).into(), None, asked);
        assert_eq!(talk.talk.messages.iter().map(|message| message.id()).collect::<Vec<_>>(), ids);
    }
    talk.post(UserMessage { id: "d".into(), ..UserMessage::default() }, When::Now, &mut runs);
    let asked = talk.ask_page();
    talk.messages(["b", "a", "c"].map(user).into(), None, asked);
    assert_eq!(talk.talk.messages.iter().map(|message| message.id()).collect::<Vec<_>>(), ["b", "a", "c", "d"]);
}

/// When the server's disk is full, a run ends without an event, and a message that the server took is nowhere.
#[test]
fn what_a_server_loses_without_a_word_comes_back() {
    let (mut code, asked) = asking();
    code.hear_lists(vec![session(ROOT, None, "/work", 1)]);
    exists(&mut code);
    let ids = [When::Now, When::Queued].map(|when| {
        let id = code.message_id();
        send(&mut code, Prompt { id: id.clone(), text: "Paint it".into(), ..Prompt::default() }, when);
        code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
        event(&mut code, "session.inbox.enqueued", json!({"inboxID": id}));
        event(&mut code, "session.execution.started", json!({}));
        id
    });
    code.poll();
    asked.take(&code);
    code.alarm_rings();
    assert!(!asked.take(&code).iter().any(|asked| asked.starts_with("running")), "it was asked just now");
    code.runs_asked -= STILL_RUNS;
    code.alarm_rings();
    assert!(asked.take(&code).iter().any(|asked| asked.starts_with("running")));
    let epoch = code.runs.now();
    code.hear(Incoming::Active { ids: Vec::new(), epoch });
    assert!(!code.runs.on(ROOT));

    let lists = |code: &mut Opencode, page: Vec<theirs::Message>, older: Option<&str>| {
        let number = code.talks.get_mut(ROOT).unwrap().ask_page();
        let messages = page_of(page, older.map(str::to_owned));
        code.hear_call(Heard::Page { session: ROOT.into(), asked: number, messages });
        code.hear_call(Heard::Queue { session: ROOT.into(), asked: number, waiting: Ok(Vec::new()) });
        let asked = asked.take(code).into_iter().filter(|asked| asked.starts_with("lost"));
        asked.collect::<Vec<_>>()
    };
    let user = |id: &str| theirs::Message::User { id: id.into(), text: "x".into() };
    // The first one is in the conversation. The other one can stand further up, so the server is asked, once.
    let page = vec![user("msg_far"), user(&ids[0])];
    assert_eq!(lists(&mut code, page.clone(), Some("more")), [format!("lost {}", ids[1])]);
    assert_eq!(lists(&mut code, page, Some("more")), [""; 0]);
    let message = UserMessage { id: ids[1].clone(), text: "Paint it".into(), ..UserMessage::default() };
    code.hear_call(Heard::Lost { session: ROOT.into(), message, why: Refusal::Failed("Gone.".into()) });
    let back = |news: &Update| matches!(news, Update::NotSent { message, text, .. } if *message == ids[1] && text == "Paint it");
    assert!(code.poll().iter().any(back));
}

/// Another window can delete it at any time, and only this one knows what was written here.
#[test]
fn what_nobody_read_comes_back_before_its_conversation_goes() {
    let mut code = new();
    exists(&mut code);
    let post = |code: &mut Opencode, text: &str, when| {
        let id = code.message_id();
        send(code, Prompt { id: id.clone(), text: text.into(), ..Prompt::default() }, when);
        id
    };
    let accept = |code: &mut Opencode, id: &str| {
        code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.into() });
    };
    let list = |code: &mut Opencode, waiting: &[(&str, &str)]| {
        let row = |(id, text): &(&str, &str)| Waiting {
            message: UserMessage { id: (*id).into(), text: (*text).into(), ..UserMessage::default() },
            when: When::Queued,
        };
        let asked = code.talks.get_mut(ROOT).unwrap().ask();
        let waiting = Ok(waiting.iter().map(row).collect());
        code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting });
    };
    event(&mut code, "session.execution.started", json!({}));
    let texts = ["unheard", "waits", "old", "moved", "read", "in a page", "withdrawn", "stopped", "first words"];
    let ids = texts.map(|text| post(&mut code, text, When::Queued));
    ids.iter().for_each(|id| accept(&mut code, id));
    let [_, waits, changed, moved, read, paged, withdrawn, stopped, rewritten] = ids;
    event(&mut code, "session.inbox.cancelled", json!({"inboxID": moved}));
    // Another window put one of them elsewhere and changed another. One was read while nobody listened, and one is by
    // somebody else.
    let others = [&read, &paged, &withdrawn, &stopped, &rewritten].map(|id| (id.as_str(), "as before"));
    let known = [(&*moved, "moved"), (&waits, "waits"), (&changed, "new"), ("msg_other", "other")];
    list(&mut code, &[&known[..], &others].concat());
    event(&mut code, "session.inbox.delivered", json!({"inboxID": read}));
    event(&mut code, "session.inbox.cancelled", json!({"inboxID": withdrawn}));
    let page = page_of(vec![theirs::Message::User { id: paged, text: "in a page".into() }], None);
    let asked = code.talks.get_mut(ROOT).unwrap().ask_page();
    code.hear_call(Heard::Page { session: ROOT.into(), asked, messages: page });
    let taken_back = |id: &str| Heard::TakenBack {
        session: ROOT.into(),
        message: UserMessage { id: id.into(), ..UserMessage::default() },
        why: Refusal::Failed("Stopped.".into()),
    };
    code.hear_call(taken_back(&stopped));
    let change = Requeue::Text { message: rewritten.clone(), text: "last words".into() };
    code.talks.get_mut(ROOT).unwrap().change(&change, &code.runs);
    let on_way = post(&mut code, "on its way", When::Queued);
    code.poll();
    event(&mut code, "session.deleted", json!({}));
    let news = code.poll();
    let back: Vec<_> = news
        .iter()
        .filter_map(|news| match news {
            Update::NotSent { message, text, why, .. } => Some((message.as_str(), text.as_str(), why.words())),
            _ => None,
        })
        .collect();
    let why = "The conversation was deleted before the agent read it.";
    let expected =
        [(&waits, "waits"), (&changed, "new"), (&moved, "moved"), (&rewritten, "last words"), (&on_way, "on its way")];
    assert_eq!(back, expected.map(|(id, text)| (id.as_str(), text, why)));
    assert_eq!(news.last(), Some(&Update::Gone(ROOT.into())), "{news:?}");

    // What the calls that were on their way say comes too late.
    code.hear(Incoming::SendFailed { session: ROOT.into(), id: on_way, error: refused() });
    code.hear_call(taken_back(&waits));
    let news = code.poll();
    assert!(!news.iter().any(|news| matches!(news, Update::NotSent { .. })), "{news:?}");
}

/// The adapter takes away a conversation whose first message was refused, and the window can hear of both at once.
#[test]
fn a_refused_first_message_says_why_although_its_conversation_goes() {
    for is_first in [true, false] {
        let mut code = new();
        let (events, inbox) = channel();
        let (answers, calls_inbox) = channel();
        let link = code.link.as_mut().expect("attached");
        (link.inbox, link.calls_inbox) = (inbox, calls_inbox);
        let id = say(&mut code, "Look at this");
        exists(&mut code);
        code.poll();
        let error = WireError::new("POST", "/api/session/ses_root/prompt", WireKind::TimedOut);
        let failed =
            || Heard::Incoming(Incoming::SendFailed { session: ROOT.into(), id: id.clone(), error: error.clone() });
        let refused =
            || Heard::NotSent { session: ROOT.into(), id: id.clone(), why: Refusal::Failed("Too large.".into()) };
        let (answer, expected) = if is_first {
            (failed(), calls::refusal(&error))
        } else {
            (refused(), Refusal::Failed("Too large.".into()))
        };
        answers.send(answer).unwrap();
        let data = json!({"sessionID": ROOT});
        events.send(Incoming::Event { ty: "session.deleted".into(), data }).unwrap();
        let news = code.poll();
        let back: Vec<&Refusal> = news
            .iter()
            .filter_map(|news| if let Update::NotSent { why, .. } = news { Some(why) } else { None })
            .collect();
        assert_eq!(back, [&expected]);
        let at = |wanted: fn(&Update) -> bool| news.iter().position(wanted);
        let (back, gone) =
            (at(|news| matches!(news, Update::NotSent { .. })), at(|news| matches!(news, Update::Gone(_))));
        assert!(back < gone && gone.is_some(), "{news:?}");
    }
}

/// Another window can delete a new conversation before its details are here.
#[test]
fn a_first_message_comes_back_although_its_conversation_goes_before_anything_is_known_of_it() {
    let mut code = new();
    let id = say(&mut code, "Look at this");
    event(&mut code, "session.created", json!({}));
    code.poll();
    event(&mut code, "session.deleted", json!({}));
    let news = code.poll();
    let back = |update: &Update| matches!(update, Update::NotSent { message, .. } if *message == id);
    assert!(news.iter().any(back), "{news:?}");
}

/// The server may only have been asked about it before it was made.
#[test]
fn a_first_message_stays_on_its_way_when_a_question_finds_no_conversation() {
    let mut code = new();
    let id = say(&mut code, "Look at this");
    code.poll();
    code.hear(Incoming::LookupMissing(ROOT.into()));
    let news = code.poll();
    assert!(!news.iter().any(|news| matches!(news, Update::NotSent { .. })), "{news:?}");
    exists(&mut code);
    code.hear(Incoming::PromptAccepted { session: ROOT.into(), id: id.clone() });
    let sent = |update: &Update| matches!(update, Update::Sent { message, .. } if *message == id);
    assert!(code.poll().iter().any(sent));
}

#[test]
fn a_message_that_waits_can_not_bring_another_model_and_comes_back() {
    let (mut code, asked) = asking();
    exists(&mut code);
    event(&mut code, "session.execution.started", json!({}));
    asked.take(&code);
    let model = Some(types::ModelChoice { provider: "p".into(), id: "m".into(), effort: None });
    let prompt = || Prompt { id: "msg_a".into(), text: "later".into(), model: model.clone(), ..Prompt::default() };
    let news = send(&mut code, prompt(), When::Queued);
    let back =
        |news: &Update| matches!(news, Update::NotSent { text, why: Refusal::NotSupported(_), .. } if text == "later");
    assert!(news.iter().any(back), "{news:?}");
    assert_eq!(asked.take(&code), [""; 0]);
    send(&mut code, prompt(), When::Now);
    assert_eq!(asked.take(&code), ["send ses_root"]);
}

// Older messages

fn page(ids: std::ops::Range<u32>) -> Vec<theirs::Message> {
    ids.map(|n| theirs::Message::User { id: format!("msg_{n:03}"), text: "x".to_owned().into() }).collect()
}

#[test]
fn older_messages_come_before_the_others_and_stay() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    exists(&mut code);
    let newest = |code: &mut Opencode, ids, cursor: &str| {
        let (messages, cursor) = (page(ids), Some(cursor.to_owned()));
        code.hear_call(Heard::Page { session: ROOT.into(), asked: 1, messages: page_of(messages, cursor) });
    };
    newest(&mut code, 100..180, "c1");
    assert!(window.hear(&mut code).talk(ROOT).unwrap().older);
    asked.take(&code);
    let ticket = code.send(Command::Older { session: ROOT.into() });
    assert_eq!(asked.take(&code), ["older ses_root c1"]);
    // Something new comes in before the answer, and is told only with it.
    step(&mut code, "msg_200");
    let answer = Ok((page(60..100), None));
    code.hear_call(Heard::Older {
        ticket,
        session: ROOT.into(),
        answer: answer.map(|(list, older)| page_of(list, older)),
    });
    newest(&mut code, 110..190, "c2");
    let talk = window.hear(&mut code).talk(ROOT).unwrap().clone();
    let ids: Vec<&str> = talk.messages.iter().map(Message::id).collect();
    assert_eq!((ids.len(), ids[0], ids[130 - 1], talk.older), (131, "msg_060", "msg_189", false));
    code.send(Command::Older { session: ROOT.into() });
    assert_eq!(asked.take(&code), [""; 0], "there are no more");
    let ticket = code.send(Command::Older { session: "ses_closed".into() });
    assert!(code.poll().iter().any(|news| matches!(news, Update::Refused { ticket: about, .. } if *about == ticket)));
}

// Sessions that stand still

/// A session as the server describes it whose last run began at `busy` and ended at `idle`.
fn ran(id: &str, busy: Time, idle: Option<Time>, more: Value) -> Value {
    let mut info = json!({
        "id": id, "title": id, "projectID": "global", "location": {"directory": "/work"},
        "time": {"created": 1, "updated": busy, "busy": busy, "idle": idle},
    });
    info.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    info
}

/// The server is back and has `rows`. Nothing runs, also not after a while.
fn comes_back(code: &mut Opencode, rows: Vec<Value>) {
    code.hear(Incoming::Reconnected);
    code.hear_call(Heard::AllDetails { asked: code.sessions.now(), look: 1, sessions: Ok(rows) });
    code.hear_running(&[]);
}

fn a_while_later(code: &mut Opencode, running: &[&str]) {
    code.questions_grow_old();
    code.ask_again();
    code.hear_running(running);
}

fn halt(store: &Store, session: &str) -> Option<types::Halt> {
    store.session(session).unwrap().halted.clone().map(|halted| halted.why)
}

#[test]
fn only_a_run_that_nobody_goes_on_with_was_cut_off() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    let at = now();
    let rows = || {
        let none = || json!({});
        vec![
            ran("ses_cut", at, Some(at - 5), none()),
            ran("ses_resumed", at, None, none()),
            ran("ses_done", at - 5, Some(at), none()),
        ]
    };
    code.send(Command::GoOnAfterRestart(true));
    comes_back(&mut code, rows());
    assert_eq!(halt(window.hear(&mut code), "ses_cut"), None, "the server may be about to go on with it");
    asked.take(&code);
    a_while_later(&mut code, &["ses_resumed"]);
    let store = window.hear(&mut code);
    assert_eq!(halt(store, "ses_cut"), Some(types::Halt::Restart));
    assert_eq!((halt(store, "ses_resumed"), halt(store, "ses_done")), (None, None));
    let told = asked.take(&code);
    assert!(told.contains(&"go on ses_cut".into()), "{told:?}");
    assert_eq!(told.iter().filter(|asked| asked.starts_with("go on")).count(), 1);
    event(&mut code, "session.execution.started", json!({"sessionID": "ses_cut"}));
    assert_eq!(halt(window.hear(&mut code), "ses_cut"), None);
}

#[test]
fn what_was_cut_off_waits_when_the_person_wants_that_or_when_it_is_old_or_fails_again_and_again() {
    let at = now();
    let note = |restarts: u32| json!({"metadata": {"projectile-committing": {"session": "ses_a", "made": at - 1, "restarts": restarts}}});
    let day = 24 * 60 * 60 * 1000;
    for (go_on, busy, more, goes) in [
        (None, at, json!({}), false),
        (Some(false), at, json!({}), false),
        (Some(true), at, json!({}), true),
        (Some(true), at - 2 * day, json!({}), false),
        (Some(true), at, note(9), true),
        (Some(true), at, note(10), false),
    ] {
        let (mut code, asked) = asking();
        let mut window = Window::default();
        go_on.into_iter().for_each(|go_on| {
            code.send(Command::GoOnAfterRestart(go_on));
        });
        comes_back(&mut code, vec![ran("ses_a", busy, None, more.clone())]);
        a_while_later(&mut code, &[]);
        assert_eq!(asked.has(&code, "go on ses_a"), goes, "{go_on:?} {more}");
        assert_eq!(halt(window.hear(&mut code), "ses_a"), Some(types::Halt::Restart));
    }
}

#[test]
fn an_archived_conversation_does_not_go_on_when_the_person_wants_that_later() {
    let at = now();
    for archived in [false, true] {
        let (mut code, asked) = asking();
        code.send(Command::GoOnAfterRestart(false));
        let rows = vec![ran("ses_cut", at, None, json!({})), ran("ses_left", at - 9, Some(at - 5), json!({}))];
        comes_back(&mut code, rows);
        a_while_later(&mut code, &[]);
        code.hear_call(Heard::Unread { left: vec![("ses_left".into(), "msg_a".into())] });
        if archived {
            for session in ["ses_cut", "ses_left"] {
                let mut row = ran(session, at - 9, Some(at - 5), json!({}));
                row["time"]["archived"] = at.into();
                code.hear_info(theirs::parse_session(&row));
            }
        }
        asked.take(&code);
        code.send(Command::GoOnAfterRestart(true));
        let went = asked.take(&code).iter().filter(|asked| asked.starts_with("go on")).count();
        assert_eq!(went, if archived { 0 } else { 2 });
    }
}

#[test]
fn a_message_that_another_window_took_back_or_had_read_is_not_waited_for() {
    let at = now();
    for (ty, message, waits) in [
        ("session.inbox.cancelled", "msg_a", false),
        ("session.inbox.delivered", "msg_a", false),
        ("session.inbox.cancelled", "msg_b", true),
        ("session.inbox.delivery.changed", "msg_a", true),
    ] {
        let (mut code, _asked) = asking();
        let mut window = Window::default();
        code.send(Command::GoOnAfterRestart(false));
        comes_back(&mut code, vec![ran("ses_a", at - 9, Some(at - 5), json!({}))]);
        code.hear_call(Heard::Unread { left: vec![("ses_a".into(), "msg_a".into())] });
        assert_eq!(halt(window.hear(&mut code), "ses_a"), Some(types::Halt::Restart));
        event(&mut code, ty, json!({"sessionID": "ses_a", "inboxID": message}));
        assert_eq!(halt(window.hear(&mut code), "ses_a").is_some(), waits, "{ty} {message}");
    }
}

/// Which messages were left is asked of one conversation after the other, so the answer can be older than an event.
#[test]
fn a_message_that_was_read_before_the_answer_about_it_came_is_not_waited_for() {
    let at = now();
    for (message, waits) in [("msg_a", false), ("msg_b", true)] {
        let (mut code, asked) = asking();
        let mut window = Window::default();
        code.send(Command::GoOnAfterRestart(true));
        comes_back(&mut code, vec![ran("ses_a", at - 9, Some(at - 5), json!({}))]);
        event(&mut code, "session.inbox.delivered", json!({"sessionID": "ses_a", "inboxID": message}));
        event(&mut code, "session.execution.started", json!({"sessionID": "ses_a"}));
        event(&mut code, "session.execution.succeeded", json!({"sessionID": "ses_a"}));
        code.hear_info(theirs::parse_session(&ran("ses_a", at - 3, Some(at - 2), json!({}))));
        asked.take(&code);
        code.hear_call(Heard::Unread { left: vec![("ses_a".into(), "msg_a".into())] });
        assert_eq!(halt(window.hear(&mut code), "ses_a").is_some(), waits, "{message}");
        assert_eq!(asked.has(&code, "go on ses_a"), waits, "{message}");
    }
}

#[test]
fn a_server_that_goes_on_by_itself_is_stopped_when_the_person_does_not_want_that() {
    for go_on in [true, false] {
        let (mut code, asked) = asking();
        exists(&mut code);
        code.send(Command::GoOnAfterRestart(go_on));
        event(&mut code, "session.synthetic", json!({"metadata": {"notice": "restart"}}));
        event(&mut code, "session.execution.started", json!({}));
        assert_eq!(asked.has(&code, "stop and keep ses_root"), !go_on);
    }
}

#[test]
fn a_run_whose_model_cannot_be_reached_says_so_until_it_answers() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    let waits = |window: &mut Window, code: &mut Opencode| window.hear(code).session(ROOT).unwrap().no_network;
    let retry = |kind: &str| json!({"attempt": 2, "at": 5, "error": {"type": kind, "message": "Unable to connect"}});
    let words = "API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)";
    let claudes = json!({"attempt": 2, "at": 5, "error": {"type": "provider.unknown", "message": words}});
    event(&mut code, "session.execution.started", json!({}));
    event(&mut code, "session.retry.scheduled", claudes);
    assert!(waits(&mut window, &mut code), "Claude Code's own program");
    for (ty, data) in [
        ("session.text.started", json!({})),
        ("session.tool.input.started", json!({})),
        ("session.execution.interrupted", json!({"reason": "user"})),
        ("session.retry.scheduled", retry("provider.rate-limit")),
    ] {
        event(&mut code, "session.execution.started", json!({}));
        event(&mut code, "session.retry.scheduled", retry("provider.transport"));
        assert!(waits(&mut window, &mut code), "{ty}");
        event(&mut code, "session.usage.updated", json!({}));
        assert!(waits(&mut window, &mut code), "{ty}: that says nothing about it");
        event(&mut code, ty, data);
        assert!(!waits(&mut window, &mut code), "{ty}");
    }
}

#[test]
fn a_used_up_limit_waits_for_the_person_and_goes_on_when_its_time_has_come() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    let limit = json!({"error": {"type": "provider.quota", "message": "Usage limit reached", "status": 429}});
    let at = now();
    let model = json!({"model": {"providerID": "p", "id": "m"}});
    comes_back(&mut code, vec![ran(ROOT, at - 9, Some(at - 5), model.clone())]);
    event(&mut code, "session.execution.failed", json!({"error": {"type": "provider.auth", "message": "no"}}));
    assert_eq!(halt(window.hear(&mut code), ROOT), None);
    event(&mut code, "session.execution.failed", limit);
    let Some(types::Halt::UsedUp(limit)) = halt(window.hear(&mut code), ROOT) else { panic!("it isn't said") };
    assert_eq!(limit.provider, "p");
    asked.take(&code);

    let go_on = |code: &mut Opencode, id: &str, at| {
        let model = Some(types::ModelChoice { provider: "q".into(), id: id.into(), effort: None });
        code.send(Command::GoOn { session: ROOT.into(), model, at });
    };
    go_on(&mut code, "other", Some(at + 60_000));
    assert_eq!(asked.take(&code), ["keep ses_root"]);
    let later = |at: Time| {
        let model = json!({"provider": "q", "id": "other"});
        let later = json!({"at": at, "id": "msg_later", "model": model});
        let mut info = ran(ROOT, 1, Some(2), json!({}));
        info["metadata"][crate::halts::NOTE] = json!({"session": ROOT, "made": 5, "limit": limit, "later": later});
        crate::halts::Details::of(&info)
    };
    let mut look = 1;
    let mut details = |code: &mut Opencode, at| {
        code.hear_info(theirs::parse_session(&ran(ROOT, 1, Some(2), json!({}))));
        look += 1;
        code.hear_call(Heard::Details { session: ROOT.into(), look, details: later(at) });
    };
    details(&mut code, at + 60_000);
    assert_eq!(window.hear(&mut code).session(ROOT).unwrap().halted.as_ref().unwrap().until, Some(at + 60_000));
    assert!(!asked.has(&code, "go on ses_root with other"), "its time hasn't come");
    // The clock would ring only then.
    code.halts.forget_clock();
    details(&mut code, at - 1);
    window.hear(&mut code);
    assert!(asked.has(&code, "go on ses_root with other"));
    code.halts.forget_clock();
    window.hear(&mut code);
    assert!(!asked.has(&code, "go on ses_root with other"), "it was told already");

    // It doesn't get through. That is said once, and the conversation hears how often when it does.
    for times in 1..=3 {
        let failed = Some("OpenCode doesn't have any model at the moment.".into());
        code.hear_call(Heard::WentOn { session: ROOT.into(), id: "msg_later".into(), failed, asked_for: false });
        let problem = |news: Update| if let Update::Problem(why) = news { Some(why) } else { None };
        let said: Vec<String> = code.poll().into_iter().filter_map(problem).collect();
        assert_eq!(said.len(), usize::from(times == 1), "{said:?}");
        assert!(
            said.iter().all(|why| why.contains("doesn't have any model") && why.contains("tried again")),
            "{said:?}"
        );
        code.halts.told_ago(1);
        code.poll();
        assert!(asked.has(&code, &format!("go on ses_root with other after {times}")));
    }

    // The person can stop it before the server knows of it.
    code.send(Command::Stop { session: ROOT.into() });
    let stops = asked.take(&code);
    assert!(stops.contains(&"stop ses_root going on everywhere".to_owned()), "{stops:?}");
    code.hear_call(Heard::WentOn { session: ROOT.into(), id: "msg_later".into(), failed: None, asked_for: false });
    code.send(Command::Stop { session: ROOT.into() });
    assert_eq!(asked.take(&code), ["stop ses_root everywhere"], "that one is over, but another window may have one");
}

/// Its limit renews, but whoever archived it is done with it. Once it comes back, it goes on.
#[test]
fn an_archived_conversation_does_not_go_on_when_its_time_has_come() {
    let (mut code, asked) = asking();
    let at = now();
    let row = |archived: bool| {
        let mut row = ran(ROOT, at - 9000, Some(at - 8000), json!({}));
        row["time"]["archived"] = if archived { json!(at - 500) } else { Value::Null };
        theirs::parse_session(&row)
    };
    code.hear_info(row(true));
    let mut info = ran(ROOT, at - 9000, Some(at - 8000), json!({}));
    let limit = json!({"provider": "p", "renews": at - 100});
    let later = json!({"at": at - 100, "id": "msg_later"});
    info["metadata"][crate::halts::NOTE] = json!({"session": ROOT, "made": at - 7000, "limit": limit, "later": later});
    code.hear_call(Heard::Details { session: ROOT.into(), look: 1, details: crate::halts::Details::of(&info) });
    let goes = |code: &mut Opencode| {
        code.halts.forget_clock();
        code.poll();
        asked.take(code).iter().any(|asked| asked.starts_with("go on"))
    };
    assert!(!goes(&mut code));
    code.hear_info(row(false));
    assert!(goes(&mut code));
}

/// A model can be gone for good.
#[test]
fn what_never_gets_through_is_tried_less_often_and_then_waits_for_the_person() {
    let hour = 60 * 60 * 1000;
    // Since when it has been tried, when the last time was, and whether it is told again.
    for (tried, minutes, again) in [
        (None, 1, true),
        (Some(hour / 2), 1, true),
        (Some(2 * hour), 1, false),
        (Some(2 * hour), 9, false),
        (Some(2 * hour), 10, true),
        (Some(30 * hour), 10, true),
    ] {
        let (mut code, asked) = asking();
        let at = now();
        let later = json!({"at": at - 40 * hour, "id": "msg_later", "model": null, "tried": tried.map(|ago| at - ago)});
        let mut info = ran(ROOT, 1, Some(2), json!({}));
        info["metadata"][crate::halts::NOTE] = json!({"session": ROOT, "made": 5, "restart": true, "later": later});
        code.hear_info(theirs::parse_session(&info));
        let details = crate::halts::Details::of(&info);
        code.hear_call(Heard::Details { session: ROOT.into(), look: 1, details });
        code.poll();
        assert!(asked.has(&code, "go on ses_root"), "a window that just came tries it at once");
        let kept = |code: &Opencode| code.halts.details[ROOT].note.as_ref()?.later.as_ref()?.tried;
        assert_eq!(kept(&code).map(|since| since < at), Some(tried.is_some()), "the next window knows it");
        code.halts.told_ago(minutes);
        code.poll();
        assert_eq!(asked.has(&code, "go on ses_root"), again, "{tried:?} {minutes}");

        let failed = Some("OpenCode doesn't have it.".into());
        code.hear_call(Heard::WentOn { session: ROOT.into(), id: "msg_later".into(), failed, asked_for: false });
        let news = code.poll();
        let said = news.iter().find_map(|news| if let Update::Problem(why) = news { Some(why) } else { None }).unwrap();
        let ends = tried == Some(30 * hour);
        let words = if ends { "needs you" } else { "tried again" };
        assert!(said.contains(words) && said.contains("doesn't have it"), "{said}");
        assert_eq!(asked.has(&code, "forget ses_root"), ends);
        code.halts.told_ago(20);
        code.poll();
        assert_eq!(asked.has(&code, "go on ses_root after 1"), !ends, "{tried:?}");
    }
}

#[test]
fn the_window_says_that_the_server_is_starting_while_a_message_waits_for_it() {
    let mut code = new();
    let mut window = Window::default();
    let mut said = |code: &mut Opencode| window.hear(code).trouble.join(" ");
    for (loads, says) in [(true, true), (true, true), (false, true), (false, false)] {
        code.hear_call(Heard::Loads { directory: "/work".into(), loads });
        assert_eq!(said(&mut code).contains("still starting in /work"), says);
    }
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

/// The messages were read while a reply was being written, and the answer lands after its end.
#[test]
fn a_page_from_before_a_failure_does_not_take_the_failure_back() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    code.send(Command::Reload { session: ROOT.into() });
    step(&mut code, "msg_2");
    let error = json!({"type": "provider.quota", "message": "Usage limit reached"});
    event(&mut code, "session.step.failed", json!({"assistantMessageID": "msg_2", "error": error}));
    assert!(reply(window.hear(&mut code)).failure.is_some());
    // Opening it asked first, and the command was the second.
    let before = code.talks.get_mut(ROOT).unwrap().ask() - 1;
    let model = json!({"id": "m", "providerID": "p"});
    let open = json!({"id": "msg_2", "type": "assistant", "agent": "build", "model": model, "content": [],
        "time": {"created": 1}});
    let page = |asked| {
        let messages = vec![theirs::parse_message(&open).unwrap()];
        Heard::Page { session: ROOT.into(), asked, messages: page_of(messages, None) }
    };
    code.hear_call(page(before));
    assert!(reply(window.hear(&mut code)).failure.is_some());
    code.hear_call(page(before + 1));
    assert!(reply(window.hear(&mut code)).failure.is_none(), "one that was asked for later knows better");
}

/// The agent is told two things and answers. The window learns of them from pages, which overtake events and are overtaken,
/// and it ends with the order of the server every time.
#[test]
fn what_was_told_stands_in_the_order_of_the_server_whatever_arrives_first() {
    let id = |n: u32| format!("msg_1a2b3c4d5{n:03x}AAAAAAAAAAAAAA");
    let note = |n: u32| {
        let time = json!({"created": n});
        json!({"id": id(n), "type": "synthetic", "text": "It was liked.", "description": "Liked", "time": time})
    };
    let model = json!({"id": "m", "providerID": "p"});
    let content = json!([{"type": "text", "text": "Yes."}]);
    let answer = json!({"id": id(4), "type": "assistant", "agent": "build", "model": model, "content": content,
        "time": {"created": 4, "completed": 5}});
    let hello = json!({"id": id(1), "type": "user", "text": "Hello", "time": {"created": 1}});
    let log = [hello, note(2), note(3), answer];
    // What the server says, each with how many messages it has by then.
    let events: Vec<(usize, &str, Value)> = vec![
        (2, "session.inbox.delivered", json!({})),
        (3, "session.inbox.delivered", json!({})),
        (4, "session.step.started", json!({"assistantMessageID": id(4), "agent": "build", "model": model})),
        (4, "session.step.ended", json!({"assistantMessageID": id(4), "finish": "stop"})),
    ];
    let truth: Vec<String> = (1..=4).map(id).collect();
    let mut wrong = Vec::new();
    for case in 0..5_usize.pow(4) {
        // For each of two pages: how much is in it, and before which event it lands.
        let [size_a, land_a, size_b, land_b] = [0, 1, 2, 3].map(|at| case / 5_usize.pow(at) % 5);
        if size_a < 2 || size_b < size_a || land_a == 0 || land_b < land_a {
            continue;
        }
        let mut code = new();
        exists(&mut code);
        let page = |code: &mut Opencode, size: usize| {
            let messages: Vec<_> = log[..size].iter().map(|row| theirs::parse_message(row).unwrap()).collect();
            let asked = code.talks.get_mut(ROOT).unwrap().ask();
            code.hear_call(Heard::Page { session: ROOT.into(), asked, messages: page_of(messages, None) });
        };
        for at in 0..=events.len() {
            if land_a == at {
                page(&mut code, size_a);
            }
            if land_b == at {
                page(&mut code, size_b);
            }
            if let Some((_, ty, data)) = events.get(at) {
                event(&mut code, ty, data.clone());
            }
        }
        let store = store(&mut code);
        let order: Vec<&str> = store.talk(ROOT).unwrap().messages.iter().map(Message::id).collect();
        let expected: Vec<&String> = truth.iter().filter(|id| order.contains(&id.as_str())).collect();
        if order != expected {
            wrong.push(format!("pages with {size_a} before event {land_a} and {size_b} before {land_b}: {order:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {:#?}", wrong.len(), &wrong[..wrong.len().min(5)]);
}

/// Several looks at a session are on their way at once. Whatever the order in which they land, the newest counts, and work
/// that the person stopped never begins again.
#[test]
fn an_old_look_at_a_session_changes_nothing() {
    use types::agents::PermissionMode::{AskFirst, FullAccess};
    let limit = types::UsedUp { provider: "q".into(), ..Default::default() };
    let later = |id: &str| json!({"at": now() - 1, "id": id});
    let details = |mode, later: Value| {
        let note = json!({"session": ROOT, "made": 5, "limit": limit, "later": later});
        let mut metadata = crate::permissions::keep(&Value::Null, mode);
        metadata[crate::halts::NOTE] = note;
        crate::halts::Details::of(&ran_with(metadata))
    };
    // The first two saw what was to go on, the last two came after the person's word.
    let looks = [
        (1, details(FullAccess, later("msg_later"))),
        (2, details(FullAccess, later("msg_later"))),
        (3, details(FullAccess, Value::Null)),
        (4, details(AskFirst, Value::Null)),
    ];
    let orders = (0..4_usize.pow(4)).map(|case| [0, 1, 2, 3].map(|at| case / 4_usize.pow(at) % 4));
    let orders = orders.filter(|order| (0..4).all(|look| order.contains(&look)));
    for order in orders {
        for stopped_after in 0..=4 {
            let (mut code, asked) = asking();
            let mut window = Window::default();
            code.hear_info(theirs::parse_session(&ran_with(json!({}))));
            let mut begins = false;
            for step in 0..=4 {
                if step == stopped_after {
                    code.send(Command::Stop { session: ROOT.into() });
                    asked.take(&code);
                }
                if let Some(at) = order.get(step) {
                    let (look, details) = looks[*at].clone();
                    code.hear_call(Heard::Details { session: ROOT.into(), look, details });
                }
                code.halts.forget_clock();
                window.hear(&mut code);
                let told = asked.take(&code).iter().any(|asked| asked.starts_with("go on"));
                begins |= told && step >= stopped_after;
            }
            assert!(!begins, "{order:?}, stopped after {stopped_after}");
            let info = window.0.session(ROOT).unwrap();
            assert_eq!(info.permissions, Some(AskFirst), "{order:?}");
            assert_eq!(info.halted.as_ref().and_then(|halted| halted.until), None, "{order:?}");
        }
    }
    // What another window plans after that does begin.
    let (mut code, asked) = asking();
    code.hear_info(theirs::parse_session(&ran_with(json!({}))));
    code.hear_call(Heard::Details { session: ROOT.into(), look: 1, details: looks[0].1.clone() });
    code.send(Command::Stop { session: ROOT.into() });
    code.hear_call(Heard::Details { session: ROOT.into(), look: 2, details: details(FullAccess, later("msg_new")) });
    code.halts.forget_clock();
    code.poll();
    assert!(asked.take(&code).iter().any(|asked| asked.starts_with("go on")));
}

fn ran_with(metadata: Value) -> Value {
    let mut info = ran(ROOT, 1, Some(2), json!({}));
    info["metadata"] = metadata;
    info
}

#[test]
fn an_old_list_shows_neither_a_terminal_nor_a_message_again() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    let terminal =
        |id: &str| types::agents::Terminal { id: id.into(), name: "sh".into(), runs: true, ..Default::default() };
    let list = |look, ids: &[&str]| {
        let terminals = ids.iter().map(|id| terminal(id)).collect();
        Heard::Terminals { session: ROOT.into(), look, terminals }
    };
    code.hear_call(list(2, &["b"]));
    code.hear_call(list(1, &["a", "b"]));
    assert_eq!(window.hear(&mut code).talk(ROOT).unwrap().terminals, [terminal("b")]);

    event(&mut code, "session.execution.started", json!({}));
    let id = code.message_id();
    let prompt = Prompt { id: id.clone(), text: "Wait".into(), ..Prompt::default() };
    code.send(Command::Send { session: ROOT.into(), prompt, when: When::Queued });
    let message = UserMessage { id: id.clone(), text: "Wait".into(), ..UserMessage::default() };
    let waiting = vec![Waiting { message: message.clone(), when: When::Queued }];
    let asked = code.talks.get_mut(ROOT).unwrap().ask();
    let why = Refusal::Failed("You stopped it.".into());
    code.hear_call(Heard::TakenBack { session: ROOT.into(), message, why });
    code.hear_call(Heard::Queue { session: ROOT.into(), asked, waiting: Ok(waiting) });
    assert!(window.hear(&mut code).talk(ROOT).unwrap().waiting.is_empty());
}

/// What it would change may have been changed by hand before this window listened.
#[test]
fn an_approval_of_before_is_told_from_one_that_is_asked_for_now() {
    let (mut code, asked) = asking();
    exists(&mut code);
    let approval = |id: &str| {
        let source = json!({"type": "tool", "messageID": "msg_a", "id": "call_1"});
        json!({"id": id, "sessionID": ROOT, "action": "edit", "resources": ["a"], "source": source})
    };
    asked.take(&code);
    let epoch = code.requests_read();
    let permissions = Ok(parse_permission(&approval("per_a")).into_iter().collect());
    let (session, directory) = (ROOT.to_owned(), Some(String::new()));
    code.hear(Incoming::Pending { session, directory, epoch, permissions, forms: Ok(Vec::new()) });
    code.poll();
    event(&mut code, "permission.asked", approval("per_b"));
    code.poll();
    let of = |asked: Vec<String>| asked.into_iter().filter(|asked| asked.starts_with("approval")).collect::<Vec<_>>();
    assert_eq!(of(asked.take(&code)), ["approval per_a of before", "approval per_b"]);
}

#[test]
fn an_approval_is_told_when_it_is_known_whole_or_its_time_is_up() {
    let (mut code, asked) = asking();
    let mut window = Window::default();
    exists(&mut code);
    asked.take(&code);
    let source = json!({"type": "tool", "messageID": "msg_a", "id": "call_1"});
    let approval = |id: &str| json!({"id": id, "sessionID": ROOT, "action": "shell", "resources": ["ls"], "save": ["ls *"], "source": source});
    event(&mut code, "permission.asked", approval("per_a"));
    assert!(window.hear(&mut code).requests().is_empty(), "the call that asks isn't here yet");
    // None waits for another's call.
    event(&mut code, "permission.asked", approval("per_b"));
    window.hear(&mut code);
    assert_eq!(asked.take(&code), ["approval per_a", "approval per_b"]);
    let call = |command: &str| {
        let input = json!({"command": command});
        let step = types::Step { id: "call_1".into(), tool: "shell".into(), input, ..types::Step::default() };
        Rest {
            always: vec!["ls *".into()],
            step: Some(Box::new(step)),
            folder: Some("/work".into()),
            ..Rest::default()
        }
    };
    let told = |store: &Store, id: &str| match &store.request(id).unwrap().ask {
        Ask::Approval(approval) => approval.clone(),
        Ask::Questions(_) => panic!("a question"),
    };
    code.hear_call(Heard::Approval { id: "per_a".into(), rest: call("cd . && ls") });
    let approval = told(window.hear(&mut code), "per_a");
    assert_eq!((approval.always.len(), approval.folder.as_deref()), (1, Some("/work")));
    assert!(approval.step.is_some() && approval.fits() == Fits::Yes);
    assert!(window.0.request("per_b").is_none());
    // The server doesn't answer. The person hears of it all the same, with what is known.
    code.approvals_grow_old();
    let approval = told(window.hear(&mut code), "per_b");
    assert_eq!((approval.step, approval.always), (None, vec!["ls *".to_owned()]));
    // The call comes later, and a hook has changed it since: the folder may be wrong too.
    code.hear_call(Heard::Approval { id: "per_b".into(), rest: call("echo lamps") });
    let approval = told(window.hear(&mut code), "per_b");
    assert!(approval.step.is_some() && approval.fits() == Fits::No);
    assert_eq!((approval.folder, window.0.requests().len()), (None, 2));
    assert!(code.poll().is_empty(), "nothing is told twice");
}

#[test]
fn a_question_about_a_setup_goes_to_its_own_plugin() {
    let (mut code, asked) = asking();
    asked.take(&code);
    code.send(Command::Setups { directory: "/work".into(), method: "look".into(), input: json!({}) });
    assert_eq!(asked.take(&code), ["setups /work look"]);
}

#[test]
fn a_conversation_that_was_opened_too_early_is_read_once_the_server_names_it() {
    let (mut code, asked) = asking();
    open(&mut code, "ses_old", "/work");
    assert!(!asked.has(&code, "page ses_old"), "it may be a new one");
    code.hear_info(session("ses_old", None, "/work", 1));
    assert!(asked.has(&code, "page ses_old"));
    let old = json!({"id": "msg_1", "type": "user", "text": "Hello", "time": {"created": 1}});
    let messages = vec![theirs::parse_message(&old).unwrap()];
    code.hear(Incoming::Messages { session: "ses_old".into(), messages });
    assert_eq!(store(&mut code).talk("ses_old").unwrap().messages.len(), 1);
    code.hear_info(session("ses_old", None, "/work", 1));
    assert!(!asked.has(&code, "page ses_old"), "once is enough");
    // One that begins here has nothing to read.
    say(&mut code, "Hello");
    asked.take(&code);
    exists(&mut code);
    assert!(!asked.has(&code, "page ses_root"));
}

#[test]
fn a_conversation_that_is_not_on_the_list_is_looked_up() {
    let (mut code, asked) = asking();
    open(&mut code, "ses_old", "/work");
    asked.take(&code);
    code.send(Command::LookUp { session: "ses_old".into() });
    assert_eq!(asked.take(&code), ["lookup ses_old"]);
    code.hear(Incoming::Info(session("ses_old", None, "/work", 1)));
    assert!(asked.has(&code, "page ses_old"));
    code.send(Command::LookUp { session: "ses_old".into() });
    assert!(!asked.has(&code, "lookup ses_old"), "it's known");
    code.send(Command::LookUp { session: "ses_gone".into() });
    code.hear(Incoming::LookupMissing("ses_gone".into()));
    assert!(code.poll().contains(&Update::Gone("ses_gone".into())));
    // Without a connection it's asked once there is one.
    code.hear(Incoming::StreamDown(refused()));
    code.send(Command::LookUp { session: "ses_older".into() });
    assert!(!asked.has(&code, "lookup ses_older"));
    code.hear(Incoming::Reconnected);
    assert!(asked.has(&code, "lookup ses_older"));
}

/// The server forgets the questions of a folder when it starts Git there.
#[test]
fn git_does_not_start_while_an_agent_waits_there() {
    let mut code = new();
    exists(&mut code);
    code.hear_info(session("ses_waits", None, "/other", 2));
    event(&mut code, "permission.asked", approval("ses_waits"));
    code.poll();
    let ticket = code.send(Command::StartGit { directory: "/other".into() });
    let refused = |update: &Update| matches!(update, Update::Refused { ticket: about, .. } if *about == ticket);
    assert!(code.poll().iter().any(refused));
    let elsewhere = code.send(Command::StartGit { directory: "/work".into() });
    let refused = |update: &Update| matches!(update, Update::Refused { ticket, .. } if *ticket == elsewhere);
    assert!(!code.poll().iter().any(refused));
}

/// The window asks for it when it opens it, and for a draft in it too.
#[test]
fn one_that_is_gone_is_gone_at_the_first_answer_also_when_it_was_asked_about_twice() {
    let (mut code, asked) = asking();
    for _ in 0..2 {
        code.send(Command::LookUp { session: "ses_gone".into() });
    }
    assert_eq!(asked.take(&code), ["lookup ses_gone"]);
    code.hear(Incoming::LookupMissing("ses_gone".into()));
    assert!(code.poll().contains(&Update::Gone("ses_gone".into())));
}

/// The question about a new conversation can be on its way when its first message is sent.
#[test]
fn an_answer_from_before_a_conversation_was_made_does_not_take_it_away() {
    let (mut code, asked) = asking();
    code.send(Command::LookUp { session: ROOT.into() });
    say(&mut code, "Hello");
    asked.take(&code);
    code.hear(Incoming::Created(session(ROOT, None, "/work", 1), None));
    code.hear(Incoming::LookupMissing(ROOT.into()));
    let news = code.poll();
    let lost = |update: &Update| matches!(update, Update::Gone(_) | Update::NotSent { .. });
    assert!(!news.iter().any(lost), "{news:?}");
    assert!(asked.has(&code, "lookup ses_root"), "the server is asked again");
    // The newer answer counts.
    code.hear(Incoming::LookupMissing(ROOT.into()));
    assert!(code.poll().contains(&Update::Gone(ROOT.into())));
}

/// Hundreds can rest, and each look takes a while.
#[test]
fn a_new_thread_does_not_wait_behind_those_that_rest() {
    let (mut code, asked) = asking();
    let resting = |id: usize| {
        let metadata = crate::permissions::keep(&Value::Null, PermissionMode::FullAccess);
        ran(&format!("ses_{id:03}"), now() - 10, Some(now() - 5), json!({"metadata": metadata}))
    };
    let rows: Vec<Value> = (0..50).map(resting).collect();
    code.hear_call(Heard::AllDetails { asked: code.sessions.now(), look: 1, sessions: Ok(rows) });
    let looks = |asked: Vec<String>| asked.into_iter().filter(|asked| asked.starts_with("guard")).collect::<Vec<_>>();
    let first = looks(asked.take(&code));
    assert!(!first.is_empty() && first.len() < 10, "a few at a time: {first:?}");
    event(&mut code, "session.created", json!({"sessionID": "ses_thread", "parentID": "ses_000"}));
    assert_eq!(looks(asked.take(&code)), ["guard ses_thread"]);
}

#[test]
fn rules_that_can_not_be_brought_up_to_date_are_not_called_a_refused_start() {
    let (mut code, _asked) = asking();
    exists(&mut code);
    let words = |code: &mut Opencode| {
        let problem = Some(Stopped::Rules("no answer".into()));
        code.hear_call(Heard::Guarded { session: ROOT.into(), problem });
        let problem = |news: Update| if let Update::Problem(why) = news { Some(why) } else { None };
        code.poll().into_iter().find_map(problem).unwrap()
    };
    let rests = words(&mut code);
    assert!(rests.contains("keeps the rules it had") && !rests.contains("Nothing was started"), "{rests}");
    event(&mut code, "session.execution.started", json!({}));
    let works = words(&mut code);
    assert!(works.contains("works on under the rules it had") && works.contains("Stop it"), "{works}");
}

#[test]
fn the_rules_of_a_session_are_looked_at_when_its_agent_changes_or_it_begins() {
    let (mut code, asked) = asking();
    event(&mut code, "session.agent.selected", json!({}));
    assert!(asked.has(&code, "guard ses_root"));
    event(&mut code, "session.created", json!({"sessionID": "ses_thread", "parentID": ROOT}));
    assert!(asked.has(&code, "guard ses_thread"));
    event(&mut code, "session.execution.started", json!({}));
    asked.take(&code);
    code.hear_event("agent.updated", &json!({}));
    assert!(asked.take(&code).is_empty(), "the look before isn't over");
    code.hear_call(Heard::Guarded { session: ROOT.into(), problem: None });
    assert_eq!(asked.take(&code), ["guard ses_root"], "it may have read the rules before they changed");
}

/// The messages were read while a tool still ran, and the answer lands after its end.
#[test]
fn a_page_from_before_the_end_of_a_tool_does_not_start_it_again() {
    let (mut code, mut window) = (new(), Window::default());
    exists(&mut code);
    step(&mut code, "msg_2");
    let tool = |more: Value| {
        let mut data = json!({"assistantMessageID": "msg_2", "id": "call"});
        data.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        data
    };
    event(&mut code, "session.tool.input.started", tool(json!({"name": "shell"})));
    event(&mut code, "session.tool.called", tool(json!({"input": {"command": "ls"}})));
    let asked = code.talks.get_mut(ROOT).unwrap().ask_page();
    let content = json!([{"type": "text", "text": "out"}]);
    event(&mut code, "session.tool.success", tool(json!({"content": content})));
    let state = |store: &Store| reply(store).steps().next().unwrap().state;
    assert_eq!(state(window.hear(&mut code)), StepState::Done);
    let model = json!({"id": "m", "providerID": "p"});
    let running = json!([{"type": "tool", "id": "call", "name": "shell", "time": {"created": 1},
        "state": {"status": "running", "input": {"command": "ls"}}}]);
    let open = json!({"id": "msg_2", "type": "assistant", "agent": "build", "model": model, "content": running,
        "time": {"created": 1}});
    let messages = vec![theirs::parse_message(&open).unwrap()];
    code.hear_call(Heard::Page { session: ROOT.into(), asked, messages: page_of(messages, None) });
    assert_eq!(state(window.hear(&mut code)), StepState::Done);
    event(&mut code, "session.step.ended", json!({"assistantMessageID": "msg_2", "finish": "tool-calls"}));
    assert_eq!(state(window.hear(&mut code)), StepState::Done);
}

#[test]
fn nobody_is_told_where_a_conversation_works_before_the_server_said_it() {
    use types::Checkout;
    let (mut opencode, asked) = opencode();
    let at = |id: &str, directory: &str, created: i64, parent: Option<&str>| {
        let place = json!({"directory": directory});
        let time = json!({"created": created, "updated": created});
        let info = json!({"id": id, "projectID": "p", "location": place, "time": time, "parentID": parent});
        theirs::parse_session(&info)
    };
    let told = |opencode: &mut Opencode| -> Vec<(String, Checkout)> {
        let sessions = opencode.poll().into_iter().filter_map(|update| match update {
            Update::Session(info) => Some((info.id, info.checkout)),
            _ => None,
        });
        // The last word about each counts.
        let last: std::collections::BTreeMap<String, Checkout> = sessions.collect();
        last.into_iter().collect()
    };
    let sessions = vec![
        at("ses_a", "/plain", 1, None),
        at("ses_b", "/clone", 2, None),
        at("ses_c", "/tree", 3, None),
        at("ses_d", "/thread", 4, Some("ses_a")),
    ];
    opencode.hear(Incoming::Sessions { sessions, epoch: 0 });
    opencode.poll();
    let plain = parse_project(&json!({"id": "p", "canonical": "/plain", "vcs": "git", "time": {}})).unwrap();
    opencode.hear(Incoming::Projects(vec![plain.clone()]));
    let known = |id: &str, checkout: Checkout| (id.to_owned(), checkout);
    assert_eq!(told(&mut opencode), [known("ses_b", Checkout::Unknown), known("ses_c", Checkout::Unknown)]);
    let asks = |opencode: &Opencode| -> Vec<String> {
        asked.take(opencode).into_iter().filter(|asked| asked.starts_with("checkout")).collect()
    };
    // The newest first, and no thread: that belongs where its conversation does.
    assert_eq!(asks(&opencode), ["checkouts of p: /tree /clone"]);

    // Each answer counts when it comes.
    opencode.hear_checkout("p", "/clone", Some("/clone"));
    assert_eq!(told(&mut opencode), [known("ses_b", Checkout::In("/clone".into()))]);
    let error = WireError::new("GET", "/api/location", WireKind::Shape("No.".into()));
    opencode.hear_no_checkouts("p", error);
    // Nothing stays out of sight: it stands under its own folder, which is true in any case.
    let news = opencode.poll();
    let says = |update: &Update| matches!(update, Update::Trouble(all) if all.iter().any(|one| one.contains("Which project that is")));
    assert!(news.iter().any(says), "{news:?}");
    let stands = |update: &Update| matches!(update, Update::Session(info) if info.id == "ses_c" && info.checkout == Checkout::In("/tree".into()));
    assert!(news.iter().any(stands), "{news:?}");
    opencode.hear(Incoming::Projects(vec![plain.clone()]));
    opencode.poll();
    assert!(asks(&opencode).is_empty(), "not again and again");
    // It is asked anew once the server is reached again. What it said before counts until then.
    opencode.hear(Incoming::Reconnected);
    opencode.hear(Incoming::Projects(vec![plain]));
    let now = told(&mut opencode);
    assert!(now.contains(&known("ses_b", Checkout::In("/clone".into()))), "{now:?}");
    assert_eq!(asks(&opencode), ["checkouts of p: /tree /clone"]);
}

#[test]
fn the_default_model_follows_the_conversation_that_was_used_last_without_the_lists_being_read_again() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // The server's default model is "m" and the number that this holds.
    let default = Arc::new(AtomicUsize::new(1));
    let now = default.clone();
    let (server, asked) = crate::calls::tests::played(move |_, words| {
        let model = json!({"id": format!("m{}", now.load(Ordering::SeqCst)), "providerID": "p"});
        Some((200, json!({"data": if words.contains("/api/model/default") { model } else { json!([]) }})))
    });
    let (mut code, _) = crate::testing::opencode_at(server);
    let asked = move || std::mem::take(&mut *asked.lock().unwrap());
    // What the window is told about the lists within a while, and the default model in it.
    let told = |code: &mut Opencode, wait: Duration| {
        let end = Instant::now() + wait;
        loop {
            let mut catalogs = code.poll().into_iter().filter_map(|update| match update {
                Update::Catalog { catalog, .. } => Some(catalog.unwrap().default_model.map(|model| model.id)),
                _ => None,
            });
            match catalogs.next_back() {
                Some(model) => return model,
                None if Instant::now() > end => return None,
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    };
    let (long, short) = (Duration::from_secs(20), Duration::from_millis(1500));
    code.send(Command::Catalog { directory: "/work".into() });
    assert_eq!(told(&mut code, long).as_deref(), Some("m1"));
    assert!(asked().len() > 5, "all the lists, once");
    let only_default = vec!["GET /api/model/default?location%5Bdirectory%5D=%2Fwork".to_owned()];
    // Another conversation gets a message, and has another model.
    default.store(2, Ordering::SeqCst);
    event(&mut code, "session.inbox.enqueued", json!({"sessionID": "ses_other", "inboxID": "msg_1"}));
    assert_eq!(told(&mut code, long).as_deref(), Some("m2"));
    assert_eq!(asked(), only_default, "none of the lists");
    // While it works it stays the last one, and a run's begin and end move nothing. So nothing is read.
    for ty in ["session.step.started", "session.step.ended", "session.execution.started", "session.execution.succeeded"]
    {
        event(&mut code, ty, json!({"sessionID": "ses_other"}));
    }
    // Nor for a thread.
    event(&mut code, "session.created", json!({"sessionID": "ses_thread", "parentID": "ses_other"}));
    assert_eq!((told(&mut code, short), asked()), (None, Vec::new()));
    // The first one is used again, with the model that it had: it is read, and the window hears nothing.
    event(&mut code, "session.step.started", json!({"sessionID": ROOT}));
    let mut read = Vec::new();
    while read.is_empty() {
        std::thread::sleep(Duration::from_millis(5));
        read = asked();
    }
    assert_eq!((told(&mut code, short), read), (None, only_default.clone()));
    // Choosing another model there changes it also for the one that was used last already.
    default.store(3, Ordering::SeqCst);
    event(&mut code, "session.model.selected", json!({"sessionID": ROOT}));
    assert_eq!(told(&mut code, long).as_deref(), Some("m3"));
    assert_eq!(asked(), only_default);
}
