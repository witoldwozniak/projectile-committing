use std::time::Duration;

use ::approvals::TOO_SOON;
use opencode::testing::{
    Asked, GLOBAL, Incoming, SessionInfo, SessionOutcome, WireError, WireKind, approval, parse_project, parse_session,
    refused, session,
};
use rune::TextEdit;
use serde_json::json;

use types::ModelChoice;
use types::agents::When;

use super::*;
use crate::parts::projects::{going_on, working};

const ROOT: &str = "ses_root";

/// The window on a conversation that nothing was sent from, and what is asked of the server. The tests say what comes in.
fn asking_in(directory: &str, start: bool) -> (App, Asked) {
    let (agents, asked) = opencode::testing::opencode();
    let conversation = Conversation::New(ROOT.into());
    let kept = Kept::read(crate::kept::tests::nowhere()).unwrap();
    let mut app = App::new(Launch {
        agents,
        tracker: Box::new(tracker::Nowhere::default()),
        directory: directory.into(),
        conversation,
        start,
        by_chance: false,
        kept,
    });
    app.attach(std::sync::Arc::new(|| {}));
    app.focused = true;
    asked.take(&app.agents);
    (app, asked)
}

fn asking() -> (App, Asked) {
    asking_in("/work", false)
}

pub fn app() -> App {
    asking().0
}

fn listen(app: &mut App) {
    app.listen(&mut Tx::default());
}

/// The server says `message`.
fn hear(app: &mut App, message: Incoming) {
    app.agents.hear(message);
    listen(app);
}

/// The server describes a session.
fn knows(app: &mut App, info: SessionInfo) {
    app.agents.hear_info(info);
    listen(app);
}

/// Makes the open conversation one that exists on the server.
fn exists(app: &mut App) {
    knows(app, session(ROOT, None, "/work", 1));
}

fn say(app: &mut App, text: &str) -> String {
    app.writing_mut().edit = TextEdit::new(text);
    let session = app.here().to_owned();
    text_box::send(app, &session, When::Now, &mut Tx::default()).expect("something to send")
}

fn event(app: &mut App, ty: &str, mut data: Value) {
    data["sessionID"] = data.get("sessionID").cloned().unwrap_or(json!(ROOT));
    app.agents.hear_event(ty, &data);
    listen(app);
}

/// What the server has when the window opens on it.
fn arrive(app: &mut App, sessions: Vec<SessionInfo>) {
    app.agents.hear_lists(sessions);
    listen(app);
}

// Requests

/// The click on "Allow once" for `request`.
fn answer(app: &mut App, request: &str) {
    let here = app.here().to_owned();
    ::approvals::give(app, &here, request, types::Answer::Once, &mut Tx::default());
}

#[test]
fn a_click_right_after_an_approval_appeared_is_ignored() {
    let mut app = app();
    event(&mut app, "permission.asked", approval(ROOT));
    app.poll(0.0, &mut Tx::default());
    answer(&mut app, "per_ses_root");
    assert!(!app.store.answering("per_ses_root"), "it isn't on the display yet");
    app.approvals.state.shown_for(TOO_SOON - Duration::from_millis(1));
    answer(&mut app, "per_ses_root");
    assert!(!app.store.answering("per_ses_root"));
    app.approvals.state.shown_for(TOO_SOON);
    answer(&mut app, "per_ses_root");
    assert!(app.store.answering("per_ses_root"));
}

#[test]
fn a_click_right_after_switching_to_a_waiting_thread_is_ignored() {
    let mut app = app();
    knows(&mut app, session("ses_other", None, "/work", 1));
    event(&mut app, "permission.asked", approval("ses_other"));
    app.open("ses_other", &mut Tx::default());
    answer(&mut app, "per_ses_other");
    assert!(!app.store.answering("per_ses_other"));
}

#[test]
fn why_nobody_is_known_to_answer_stands_in_the_conversations_of_its_folder_only() {
    let mut app = app();
    knows(&mut app, session("ses_here", None, "/work", 1));
    knows(&mut app, session("ses_there", None, "/other", 1));
    let unanswered = types::agents::Unanswered { why: vec!["Nobody.".into()], ..Default::default() };
    app.store.apply(types::Update::Unanswered { directory: "/other".into(), unanswered: Some(unanswered) });
    for (open, said) in [("ses_here", 0), ("ses_there", 1)] {
        app.open(open, &mut Tx::default());
        assert_eq!(app.chat_trouble().iter().filter(|words| *words == "Nobody.").count(), said, "{open}");
    }
    assert!(!app.trouble().contains(&"Nobody.".to_owned()));
    // One chat can stand beside another on the display.
    app.open("ses_here", &mut Tx::default());
    assert_eq!((app.trouble_in("ses_here").len(), app.trouble_in("ses_there").len()), (0, 1));
    // It goes with the agent.
    let led = types::Session { agent: Some("lead".into()), ..app.store.session("ses_there").unwrap().clone() };
    app.store.apply(types::Update::Session(Box::new(led)));
    assert!(app.trouble_in("ses_there").is_empty());
}

#[test]
fn a_question_nobody_can_answer_here_is_said() {
    let mut app = app();
    knows(&mut app, session(ROOT, None, "/work", 1));
    assert!(app.chat_trouble().is_empty());
    event(&mut app, "form.created", json!({"id": "frm_1", "sessionID": ROOT, "fields": []}));
    assert_eq!(app.chat_trouble().len(), 1);
    event(&mut app, "form.cancelled", json!({"id": "frm_1", "sessionID": ROOT}));
    assert!(app.chat_trouble().is_empty());
}

#[test]
fn a_threads_request_shows_in_it_and_in_what_started_it() {
    let mut app = app();
    exists(&mut app);
    knows(&mut app, session("ses_thread", Some(ROOT), "/work", 2));
    knows(&mut app, session("ses_sibling", Some(ROOT), "/work", 3));
    knows(&mut app, session("ses_other", None, "/work", 4));
    event(&mut app, "permission.asked", approval("ses_thread"));
    let shows = |session: &str| !::approvals::all(&app, session, "/work").is_empty();
    assert!(shows(ROOT) && shows("ses_thread"));
    assert!(!shows("ses_sibling") && !shows("ses_other"));
    let takes_the_text_box = |session: &str| !::approvals::waiting(&app, session, "/work").is_empty();
    assert!(takes_the_text_box("ses_thread") && !takes_the_text_box(ROOT));
    assert_eq!(app.state("ses_thread"), State::Waits);
    assert_eq!(app.state(ROOT), State::Idle, "its thread waits, not the conversation itself");
    assert_eq!(app.whole_state(ROOT), State::Waits);
}

// Switching

#[test]
fn a_conversation_keeps_its_text_and_stays_current_while_another_is_open() {
    let (mut app, asked) = asking();
    exists(&mut app);
    knows(&mut app, session("ses_other", None, "/elsewhere", 2));
    app.writing_mut().edit = TextEdit::new("half a thought");
    asked.take(&app.agents);
    app.open("ses_other", &mut Tx::default());
    assert_eq!(
        asked.take(&app.agents),
        [
            "display ses_other read {}",
            "page ses_other",
            "requests in /elsewhere",
            "requests ses_other",
            "threads ses_other"
        ]
    );
    assert_eq!(app.writing().edit.text, "");
    let model = json!({"id": "m", "providerID": "p"});
    let step = json!({"sessionID": ROOT, "assistantMessageID": "msg_2", "agent": "build", "model": model});
    event(&mut app, "session.step.started", step);
    app.open(ROOT, &mut Tx::default());
    assert_eq!(app.writing().edit.text, "half a thought");
    assert_eq!(app.store.talk(ROOT).unwrap().messages.len(), 1);
    assert!(!asked.has(&app.agents, "page ses_root"), "it was kept current");
}

#[test]
fn a_message_that_was_not_sent_goes_back_where_it_was_written() {
    let mut app = app();
    exists(&mut app);
    let id = say(&mut app, "hello");
    knows(&mut app, session("ses_other", None, "/work", 2));
    app.open("ses_other", &mut Tx::default());
    hear(&mut app, Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
    assert_eq!(app.writing().edit.text, "");
    assert!(app.chat_trouble().is_empty(), "{:?}", app.chat_trouble());
    app.open(ROOT, &mut Tx::default());
    assert_eq!(app.writing().edit.text, "hello");
    assert_eq!(app.chat_trouble().len(), 1);
}

#[test]
fn a_project_opens_as_it_was_left() {
    let mut app = app();
    arrive(
        &mut app,
        vec![session("ses_old", None, "/a", 1), session("ses_new", None, "/a", 2), session("ses_b", None, "/b", 3)],
    );
    let tx = &mut Tx::default();
    app.open_project("/a", tx);
    assert_eq!(app.here(), "ses_new", "the latest one at first");
    app.open("ses_old", tx);
    app.open_project("/b", tx);
    assert_eq!(app.home(), "/b");
    app.open_project("/a", tx);
    assert_eq!(app.here(), "ses_old");
}

#[test]
fn a_new_conversation_starts_in_the_projects_folder_and_is_reused_while_it_is_empty() {
    let (mut app, asked) = asking();
    arrive(&mut app, vec![session("ses_a", None, "/a", 1)]);
    let tx = &mut Tx::default();
    app.open_new("/a".into(), tx);
    let id = app.here().to_owned();
    app.open("ses_a", tx);
    app.open_new("/a".into(), tx);
    assert_eq!(app.here(), id);
    say(&mut app, "hello");
    assert!(asked.has(&app.agents, &format!("start {id} in /a")));
    app.open_new("/a".into(), tx);
    assert_ne!(app.here(), id);
}

#[test]
fn projects_keep_their_order_and_the_started_folder_is_among_them() {
    let mut app = app();
    let sessions = vec![session("ses_a", None, "/a", 1), session("ses_b", None, "/b", 2)];
    hear(&mut app, Incoming::Sessions { sessions: sessions.clone(), epoch: 0 });
    assert!(app.store.projects.order().is_empty(), "the projects aren't known yet");
    arrive(&mut app, sessions);
    assert_eq!(app.store.projects.order(), ["/b", "/a", "/work"]);
    event(&mut app, "session.execution.started", json!({"sessionID": "ses_a"}));
    knows(&mut app, session("ses_a", None, "/a", 9));
    assert_eq!(app.store.projects.order(), ["/b", "/a", "/work"]);
    assert_eq!((working(&app, "/a"), working(&app, "/b")), (1, 0));
}

#[test]
fn a_folder_inside_the_started_repository_is_not_a_project_of_its_own() {
    let mut app = app();
    // Whoever runs the test has a home folder in that repository.
    app.store.projects.at_home_in(None);
    let repository = json!({"id": "p", "canonical": "/", "vcs": "git", "time": {}});
    hear(&mut app, Incoming::Projects(vec![parse_project(&repository).unwrap()]));
    hear(&mut app, Incoming::Sessions { sessions: Vec::new(), epoch: 0 });
    assert_eq!(app.store.projects.order(), ["/"]);
}

#[test]
fn a_reply_is_new_until_it_was_on_screen() {
    let (mut app, asked) = asking();
    let mut done = session("ses_a", None, "/a", 1);
    done.idle = opencode::testing::OptTimestamp::from_option(Some(5));
    arrive(&mut app, vec![done]);
    assert_eq!(app.state("ses_a"), State::NewReply);
    app.open("ses_a", &mut Tx::default());
    app.mark_viewed();
    assert_eq!(app.state("ses_a"), State::NewReply, "its messages aren't here yet");
    hear(&mut app, Incoming::Messages { session: "ses_a".into(), messages: Vec::new() });
    asked.take(&app.agents);
    app.mark_viewed();
    app.mark_viewed();
    assert_eq!(asked.take(&app.agents), ["view ses_a"]);
    assert_eq!(app.state("ses_a"), State::Idle);
}

// What goes away or fails while the person looks elsewhere

fn delete(app: &mut App, session: &str) {
    event(app, "session.deleted", json!({"sessionID": session}));
    app.leave_deleted(&mut Tx::default());
}

#[test]
fn a_threads_conversation_that_was_deleted_can_not_be_opened_and_says_so() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_a", None, "/a", 1)]);
    knows(&mut app, session("ses_thread", Some("ses_a"), "/a", 2));
    let tx = &mut Tx::default();
    app.open("ses_thread", tx);
    delete(&mut app, "ses_a");
    assert!(!app.can_open("ses_a"));
    app.open("ses_a", tx);
    assert_eq!(app.here(), "ses_thread");
    assert!(app.problem.is_some());
}

#[test]
fn a_deleted_conversation_is_not_opened_again() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_a", None, "/a", 1), session("ses_b", None, "/a", 2)]);
    let tx = &mut Tx::default();
    app.open("ses_b", tx);
    app.open_start(tx);
    delete(&mut app, "ses_b");
    assert_eq!(app.page, Page::Start);
    assert!(app.text_box.state.draft("ses_b").is_none());
    app.open("ses_a", tx);
    app.open_project("/a", tx);
    assert_eq!(app.here(), "ses_a");
}

#[test]
fn text_written_in_a_conversation_that_was_deleted_moves_to_a_new_one() {
    let mut app = app();
    exists(&mut app);
    app.writing_mut().begin();
    let id = say(&mut app, "on its way");
    app.writing_mut().edit = TextEdit::new("half a thought");
    delete(&mut app, ROOT);
    assert_ne!(app.here(), ROOT);
    assert_eq!(app.writing().unarrived_text(), "on its way\n\nhalf a thought");
    assert_eq!(app.writing().edit.text, "half a thought", "the other one stays a message of its own");
    let was_in = |app: &App| app.writing().summary().was_in.map(|was| was.says());
    assert_eq!(was_in(&app).unwrap(), format!("These words were in #{ROOT}, which was deleted."));
    hear(&mut app, Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
    assert!(app.info().is_none(), "the next message starts it");

    exists(&mut app);
    app.open(ROOT, &mut Tx::default());
    app.writing_mut().edit = TextEdit::new("another thought");
    app.open_new("/elsewhere".into(), &mut Tx::default());
    delete(&mut app, ROOT);
    let drafts: Vec<String> = app.drafts_in("/work").into_iter().map(|draft| draft.unarrived_text()).collect();
    assert_eq!(drafts, ["another thought", "on its way\n\nhalf a thought"]);
}

/// Words of the user are never thrown away, also those that aren't in the text box yet.
#[test]
fn a_comment_that_is_being_written_moves_with_the_words_of_a_deleted_conversation() {
    let comment =
        |session: &str, text: &str| json!({"session": session, "path": "src/lamp.rs", "lines": [16, 18], "text": text});
    let comments =
        [comment(ROOT, "Brighter "), comment(ROOT, " "), comment(ROOT, "And round"), comment("ses_other", "Stays")];
    for (opened, words) in [(true, "half a thought"), (true, ""), (false, "")] {
        let mut app = app();
        arrive(&mut app, vec![session("ses_other", None, "/work", 2), session(ROOT, None, "/work", 1)]);
        if opened {
            app.open(ROOT, &mut Tx::default());
            app.writing_mut().edit = TextEdit::new(words);
        }
        app.open("ses_other", &mut Tx::default());
        if !opened {
            app.text_box.state.remove(ROOT);
        }
        ::display::copies::take_over(&mut app, json!({ "comments": comments })).unwrap();
        delete(&mut app, ROOT);
        let drafts = app.drafts_in("/work");
        assert_eq!(drafts.len(), 1, "{opened} {words}");
        let moved = "src/lamp.rs:16-18: Brighter\nsrc/lamp.rs:16-18: And round";
        let wanted = if words.is_empty() { moved.to_owned() } else { format!("{words}\n{moved}") };
        assert_eq!(drafts[0].unarrived_text(), wanted);
        assert_eq!(drafts[0].summary().was_in, Some(types::Deleted { name: Some(ROOT.into()) }));
        let left = [ROOT, "ses_other"].map(|session| display::forget(&mut app, session).len());
        assert_eq!(left, [0, 1], "those of others stay");
    }
}

/// The server never heard of a new conversation before its first message, which doesn't mean that it was deleted.
#[test]
fn a_comment_in_a_new_conversation_stays_there_and_is_not_lost_when_somebody_leaves_it() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_other", None, "/work", 1)]);
    let new = app.open.clone();
    let comment = json!({"session": new, "directory": "/work", "path": "src/lamp.rs", "lines": [16, 16], "text": "B"});
    ::display::copies::take_over(&mut app, json!({ "comments": [comment] })).unwrap();
    app.poll(0.0, &mut Tx::default());
    assert!(!app.looked_up.contains(&new), "nobody asks for what is only here");
    assert_eq!(app.open, new);
    assert_eq!(::display::commented(&app).len(), 1, "it is still being written");

    // Nothing would lead back to it.
    app.open("ses_other", &mut Tx::default());
    app.poll(0.0, &mut Tx::default());
    hear(&mut app, Incoming::LookupMissing(new));
    let drafts = app.drafts_in("/work");
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].unarrived_text(), "src/lamp.rs:16-16: B");
    assert_eq!(drafts[0].summary().was_in, None, "nothing was deleted");
}

/// Whoever comes back before the server answered goes on writing.
#[test]
fn a_late_answer_does_not_take_a_new_conversation_away_from_whoever_is_in_it() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_other", None, "/work", 1)]);
    let new = app.open.clone();
    let comment = json!({"session": new, "directory": "/work", "path": "src/lamp.rs", "lines": [16, 16], "text": "B"});
    ::display::copies::take_over(&mut app, json!({ "comments": [comment] })).unwrap();
    let tx = &mut Tx::default();
    app.open("ses_other", tx);
    app.poll(0.0, tx);
    assert!(app.looked_up.contains(&new), "it was left with a comment in it");
    app.open_new("/work".into(), tx);
    assert_eq!(app.open, new, "it is as good as new");
    app.writing_mut().edit = TextEdit::new("half a thought");
    hear(&mut app, Incoming::LookupMissing(new.clone()));
    assert_eq!((&app.open, app.writing().unarrived_text()), (&new, "half a thought".to_owned()));
    assert_eq!(::display::commented(&app).len(), 1);

    // It is asked for again when it's left again, also for another new one.
    app.poll(0.0, tx);
    assert!(!app.looked_up.contains(&new));
    app.open_new("/elsewhere".into(), tx);
    assert!(app.open != new && app.is_new(app.writing()));
    app.poll(0.0, tx);
    assert!(app.looked_up.contains(&new));
    hear(&mut app, Incoming::LookupMissing(new));
    assert_eq!(app.drafts_in("/work")[0].unarrived_text(), "half a thought\nsrc/lamp.rs:16-16: B");
}

/// The first message may be on its way by then, and whoever sent it may be somewhere else.
#[test]
fn a_late_answer_does_not_take_a_first_message_away() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_other", None, "/work", 1)]);
    let new = app.open.clone();
    let tx = &mut Tx::default();
    app.writing_mut().edit = TextEdit::new("Hello");
    text_box::send(&mut app, &new, When::Now, tx).expect("something to send");
    app.open("ses_other", tx);
    hear(&mut app, Incoming::LookupMissing(new.clone()));
    assert!(app.text_box.state.draft(&new).is_some_and(Draft::sending));
    assert!(!app.store.is_gone(&new));
}

/// It was on the server once, so it may have been deleted, also while somebody looks at it.
#[test]
fn an_open_conversation_that_the_server_had_is_asked_for() {
    let mut app = app();
    app.writing_mut().begin();
    let open = app.open.clone();
    let comment = json!({"session": open, "directory": "/work", "path": "src/lamp.rs", "lines": [16, 16], "text": "B"});
    ::display::copies::take_over(&mut app, json!({ "comments": [comment] })).unwrap();
    arrive(&mut app, vec![session("ses_other", None, "/work", 1)]);
    app.poll(0.0, &mut Tx::default());
    assert!(app.looked_up.contains(&open));
}

/// The server makes a conversation for the first message, refuses that, and takes the conversation away again.
#[test]
fn why_a_first_message_was_refused_is_told_and_not_that_a_conversation_was_deleted() {
    for (elsewhere, writes_on) in [(false, false), (true, false), (false, true)] {
        let mut app = app();
        arrive(&mut app, vec![session("ses_other", None, "/work", 1)]);
        let id = say(&mut app, "Light the harbor.");
        if writes_on {
            app.writing_mut().edit = TextEdit::new("And the pier.");
        }
        knows(&mut app, session(ROOT, None, "/work", 2));
        if elsewhere {
            app.open("ses_other", &mut Tx::default());
        }
        hear(&mut app, Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
        delete(&mut app, ROOT);
        let draft = app.drafts_in("/work")[0];
        let said = draft.waiting().map(|unsent| unsent.why.clone()).chain(draft.problem.clone()).collect::<Vec<_>>();
        assert!(matches!(&said[..], [why] if why.contains("wasn't sent")), "{elsewhere} {writes_on}: {said:?}");
        assert_eq!((draft.summary().was_in, &draft.notice), (None, &None), "nobody saw it begin");
        assert!(draft.unarrived_text().starts_with("Light the harbor."));
        // It is as good as the first one, and begins as whatever that would have been.
        assert!(!draft.summary().replaces);
    }

    // Somebody deletes it before the server says that it took the first message. That comes back with the reason.
    let mut app = app();
    say(&mut app, "Light the harbor.");
    knows(&mut app, session(ROOT, None, "/work", 2));
    delete(&mut app, ROOT);
    assert_eq!(app.writing().edit.text, "Light the harbor.");
    assert!(app.writing().problem.as_ref().is_some_and(|why| why.contains("The conversation was deleted before")));

    // One that took a message was deleted, whatever became of the next one.
    let mut app = self::app();
    let first = say(&mut app, "Light the harbor.");
    knows(&mut app, session(ROOT, None, "/work", 2));
    hear(&mut app, Incoming::PromptAccepted { session: ROOT.into(), id: first });
    let next = say(&mut app, "And the pier.");
    hear(&mut app, Incoming::SendFailed { session: ROOT.into(), id: next, error: refused() });
    delete(&mut app, ROOT);
    let draft = app.writing();
    assert!(draft.problem.as_ref().is_some_and(|why| why.contains("wasn't sent")), "{:?}", draft.problem);
    assert!(draft.summary().was_in.is_some());
}

/// Another window left it, and the conversation was deleted while none was open. Nobody ever opened it here.
#[test]
fn a_comment_whose_conversation_is_gone_moves_too_and_nothing_says_that_it_waits_in_its_file() {
    const WAITS: &str = "A comment that you didn't finish is still there. It shows when you open its file:";
    let comment = |session: &str, path: &str, directory: Option<&str>| json!({"session": session, "directory": directory, "path": path, "lines": [1, 2], "text": "Brighter"});
    // Its folder is in the project, it was a worktree that nobody knows, or an older version didn't keep it.
    for (directory, folder) in [(Some("/work/docs"), "/work/docs"), (Some("/trees/task-1"), "/work"), (None, "/work")] {
        let mut app = app();
        let project = || types::Project { id: "p".into(), directory: "/work".into(), ..Default::default() };
        arrive(&mut app, vec![session("ses_other", None, "/work", 2)]);
        app.store.apply(Update::Projects(vec![project()]));
        let comments = [comment("ses_gone", "src/lamp.rs", directory), comment("ses_other", "docs/guide.md", None)];
        ::display::copies::take_over(&mut app, json!({ "comments": comments })).unwrap();
        assert_eq!(app.problem.as_deref(), Some(&*format!("{WAITS} src/lamp.rs, docs/guide.md")));
        app.poll(0.0, &mut Tx::default());
        let moved = |app: &App| {
            let drafts = app.text_box.state.drafts().filter(|draft| draft.summary().was_in.is_some());
            drafts.map(|draft| (draft.directory.clone(), draft.unarrived_text())).collect::<Vec<_>>()
        };
        assert!(moved(&app).is_empty(), "until the server answers");
        assert!(app.looked_up.contains("ses_gone"), "it was asked");
        hear(&mut app, Incoming::LookupMissing("ses_gone".into()));
        assert_eq!(moved(&app), [(folder.to_owned(), "src/lamp.rs:1-2: Brighter".to_owned())], "{directory:?}");
        assert_eq!(app.problem.as_deref(), Some(&*format!("{WAITS} docs/guide.md")), "the other one still waits");
    }
}

#[test]
fn a_conversation_leaves_its_own_folder_only_when_that_is_no_place_in_the_project() {
    let mut app = app();
    arrive(&mut app, vec![]);
    app.store.apply(Update::Projects(vec![types::Project {
        id: "p".into(),
        directory: "/work".into(),
        ..Default::default()
    }]));
    let cases = [
        (None, "/work", "/work"),
        (None, "/work/docs", "/work/docs"),
        (None, "/trees/one", "/work"),
        (Some(ROOT), "/work/docs", "/work"),
        (Some(ROOT), "/trees/one", "/work"),
    ];
    for (parent, directory, folder) in cases {
        let info = Session {
            id: "ses_a".into(),
            title: " Lamp ".into(),
            parent: parent.map(str::to_owned),
            project: Some("p".into()),
            directory: directory.into(),
            ..Session::default()
        };
        app.store.apply(Update::Session(Box::new(info)));
        let known = app.known("ses_a").unwrap();
        assert_eq!((known.name.as_deref(), &*known.folder), (Some("Lamp"), folder), "{parent:?} {directory}");
    }
}

/// The Worker of a task works in a worktree of its own, which goes with the task.
#[test]
fn words_of_a_worker_move_into_the_folder_of_its_project() {
    let project =
        || types::Project { id: "p".into(), name: "work".into(), directory: "/work".into(), ..Default::default() };
    let info = |id: &str, parent: Option<&str>, directory: &str, agent: &str| {
        opencode::testing::parse_session(&json!({
            "id": id, "title": id, "parentID": parent, "projectID": "p", "agent": agent,
            "location": {"directory": directory}, "time": {"created": 1, "updated": 1},
        }))
    };
    let coordinator = || info(ROOT, None, "/work", "coordinator");
    // It is deleted while the window is open, or while none is.
    for later in [false, true] {
        let mut app = app();
        app.store.apply(Update::Projects(vec![project()]));
        arrive(&mut app, vec![coordinator(), info(THREAD, Some(ROOT), "/trees/task-1", "builder")]);
        app.store.apply(Update::Projects(vec![project()]));
        app.open(THREAD, &mut Tx::default());
        app.writing_mut().edit = TextEdit::new("Red");
        app.open(ROOT, &mut Tx::default());
        if later {
            text_box::save(&mut app);
            let mut next = window_with(Conversation::New("ses_next".into()), as_if_it_crashed(app));
            next.store.apply(Update::Projects(vec![project()]));
            arrive(&mut next, vec![coordinator()]);
            next.store.apply(Update::Projects(vec![project()]));
            app = next;
            app.poll(0.0, &mut Tx::default());
            assert_eq!(app.store.projects.order(), ["/work"], "the worktree is no project");
            hear(&mut app, Incoming::LookupMissing(THREAD.into()));
        } else {
            delete(&mut app, THREAD);
        }
        app.store.apply(Update::Projects(vec![project()]));
        app.arrange();
        assert_eq!(app.store.projects.order(), ["/work"], "{later}");
        let drafts = app.drafts_in("/work");
        let moved = drafts.iter().find(|draft| draft.summary().was_in.is_some()).expect("it is in the project");
        assert_eq!((&*moved.directory, &*moved.unarrived_text()), ("/work", "Red"), "{later}");
        assert_eq!(moved.summary().was_in.unwrap().name.as_deref(), Some(THREAD), "{later}");
        // Once something was sent there, the project has the same Coordinator as before.
        let moved = moved.session.clone();
        let agent = text_box::choice(&app, &moved).agent.expect("somebody else than the Coordinator");
        let begun = opencode::testing::parse_session(&json!({
            "id": moved, "title": "Red", "projectID": "p", "agent": agent, "location": {"directory": "/work"},
            "time": {"created": app.now(), "updated": app.now()},
        }));
        knows(&mut app, begun);
        app.store.apply(Update::Projects(vec![project()]));
        let (main, others) = ::projects::conversations(&app, "/work");
        assert!(main.as_deref() == Some(ROOT) && others.contains(&moved), "{later}: {main:?} {others:?}");
    }
}

/// The window and the tasks' plugin name the same Coordinator, by its role: `format/coordinator.json`.
#[test]
fn words_of_a_deleted_conversation_begin_a_coordinator_only_where_none_is_left() {
    let talk = |id: &str, agent: &str, created: i64| {
        opencode::testing::parse_session(&json!({
            "id": id, "title": id, "agent": agent, "location": {"directory": "/work"},
            "time": {"created": created, "updated": created},
        }))
    };
    let leads = |id: &str, created: i64| talk(id, "coordinator", created);
    let on_top = |app: &App| ::projects::conversations(app, "/work").0;
    let starts_as = |app: &App, session: &str| text_box::choice(app, session).agent;
    // The thread of a Coordinator goes before it, or it stays.
    for stays in [true, false] {
        let mut app = app();
        arrive(&mut app, vec![leads(ROOT, 1), session(THREAD, Some(ROOT), "/work", 2)]);
        app.open(THREAD, &mut Tx::default());
        app.writing_mut().edit = TextEdit::new("Red");
        delete(&mut app, THREAD);
        let place = app.drafts_in("/work")[0].session.clone();
        assert_eq!((starts_as(&app, &place).as_deref(), on_top(&app).as_deref()), (Some("build"), Some(ROOT)));
        if !stays {
            delete(&mut app, ROOT);
            assert_eq!((starts_as(&app, &place), on_top(&app)), (None, Some(place.clone())));
            // Another chat that was there changes nothing about that.
            knows(&mut app, talk("ses_chat", "build", 3));
            assert_eq!(on_top(&app), Some(place.clone()));
        }
        app.open(&place, &mut Tx::default());
        app.asked.clear();
        text_box::send(&mut app, &place, When::Now, &mut Tx::default()).expect("the words");
        let sent = app.asked.iter().find_map(|(_, command)| match command {
            Command::Start(start) => Some(start.prompt.agent.clone()),
            _ => None,
        });
        assert_eq!(sent, Some(stays.then(|| "build".to_owned())));
    }

    // One in a folder of the project was no Coordinator of the project, and what comes after it isn't either.
    let mut app = app();
    let mut docs = talk("ses_docs", "coordinator", 1);
    docs.directory = "/work/docs".into();
    arrive(&mut app, vec![docs, talk("ses_chat", "build", 2)]);
    app.store.apply(Update::Projects(vec![types::Project { directory: "/work".into(), ..Default::default() }]));
    app.open("ses_docs", &mut Tx::default());
    app.writing_mut().edit = TextEdit::new("Red");
    delete(&mut app, "ses_docs");
    assert_eq!((&*app.writing().directory, on_top(&app).as_deref()), ("/work/docs", Some("ses_chat")));

    // Whoever picks somebody gets them, but no second Coordinator.
    let mut app = self::app();
    arrive(&mut app, vec![leads(ROOT, 1), leads("ses_other", 2)]);
    app.open("ses_other", &mut Tx::default());
    app.writing_mut().edit = TextEdit::new("Red");
    delete(&mut app, "ses_other");
    let place = app.here().to_owned();
    // Who is offered there depends on the settings, and the Coordinator isn't who takes the place of "build".
    for (offers, wanted) in [
        (&["coordinator", "plan", "build"][..], "build"),
        (&["coordinator", "plan"], "plan"),
        (&["coordinator"], "build"),
    ] {
        let agent = |id: &&str| types::Agent { id: id.to_string(), for_people: true, ..Default::default() };
        let mut agents: Vec<types::Agent> = offers.iter().map(agent).collect();
        agents.insert(1, types::Agent { id: "builder".into(), ..Default::default() });
        let catalog = types::Catalog { agents, ..Default::default() };
        app.store.apply(Update::Catalog { directory: "/work".into(), catalog: Ok(catalog) });
        assert_eq!(starts_as(&app, &place).as_deref(), Some(wanted), "{offers:?}");
    }
    app.writing_mut().pick.agent = Some("coordinator".into());
    assert_eq!(starts_as(&app, &place).as_deref(), Some("build"), "a project has one Coordinator");
    // The next window knows it too.
    app.writing_mut().pick.agent = None;
    text_box::save(&mut app);
    let mut next = window_with(Conversation::New("ses_next".into()), as_if_it_crashed(app));
    arrive(&mut next, vec![leads(ROOT, 1)]);
    assert_eq!(starts_as(&next, &place).as_deref(), Some("build"));
}

/// Whoever was picked last in the project answers in the next conversation, but not in the first of all: that one is the
/// Coordinator's.
#[test]
fn the_first_conversation_of_a_project_is_the_coordinators_whoever_was_picked_last() {
    for is_first in [true, false] {
        let mut app = app();
        let main = opencode::testing::parse_session(&json!({
            "id": ROOT, "title": "general", "agent": "coordinator", "location": {"directory": "/work"},
            "time": {"created": 1, "updated": 1},
        }));
        arrive(&mut app, if is_first { Vec::new() } else { vec![main] });
        app.store.apply(Update::Projects(vec![types::Project { directory: "/work".into(), ..Default::default() }]));
        let agents = ["build", "coordinator", "plan"]
            .map(|id| types::Agent { id: id.into(), for_people: true, ..Default::default() })
            .into();
        let catalog = types::Catalog { agents, ..Default::default() };
        app.store.apply(Update::Catalog { directory: "/work".into(), catalog: Ok(catalog) });
        let kept = json!({"picked": {"/work": r#"{"agent":"plan"}"#}});
        app.kept.keep("text-box", kept).unwrap();
        let place = "ses_new".to_owned();
        app.text_box.state.insert(Draft::new(place.clone(), "/work".into()));
        let starts = text_box::choice(&app, &place).agent;
        assert_eq!(starts.as_deref(), Some(if is_first { "coordinator" } else { "plan" }));
    }
}

/// Who clicks into the text box just then would hit a button below it.
#[test]
fn the_text_box_of_a_new_project_stands_still_when_its_models_are_known() {
    for size in [(700.0, 700.0), (1300.0, 900.0), (1400.0, 900.0)] {
        let mut app = app();
        arrive(&mut app, vec![]);
        app.go(Place::New("/new".into()), &mut Tx::default());
        // It stands above the text box as long as the folder loads.
        let starts = "The agents are still starting in /new. What you send there waits until they are ready.";
        app.store.apply(Update::Trouble(vec![starts.into()]));
        let here = app.here().to_owned();
        let mut drawn = in_window(app, size);
        let mut places = Vec::new();
        for frame in 0..180 {
            if frame == 60 {
                drawn.update(|app, _| {
                    app.store.apply(Update::Trouble(Vec::new()));
                    offers_in(app, "/new", &["build", "coordinator", "plan"]);
                });
            }
            drawn.frame(1.0 / 60.0);
            places.push(drawn.presented(&format!("text-box-{here}")).map(|place| place.0));
        }
        places.dedup();
        assert_eq!(places.len(), 1, "{size:?}: {places:?}\n{}", host::words(&mut drawn));
    }
}

/// On a new connection the server is asked once more, because it may have been another one, or away.
#[test]
fn each_connection_asks_for_the_conversations_whose_words_are_here() {
    let mut app = app();
    arrive(&mut app, vec![session(ROOT, None, "/work", 1)]);
    app.open(ROOT, &mut Tx::default());
    app.writing_mut().edit = TextEdit::new("Red");
    text_box::save(&mut app);
    let mut app = window_with(Conversation::New("ses_next".into()), as_if_it_crashed(app));
    arrive(&mut app, vec![]);
    let asked = |app: &mut App| {
        app.asked.clear();
        app.poll(0.0, &mut Tx::default());
        app.asked
            .iter()
            .filter(|(_, command)| matches!(command, Command::LookUp { session } if session == ROOT))
            .count()
    };
    app.poll(0.0, &mut Tx::default());
    assert!(app.looked_up.contains(ROOT) && asked(&mut app) == 0, "once is enough");
    app.know(Update::Connected);
    assert_eq!([asked(&mut app), asked(&mut app)], [1, 0]);
}

/// Nobody sees where the words go while they are on another page.
#[test]
fn words_of_a_conversation_that_was_deleted_elsewhere_are_found_on_home() {
    let says = format!("These words were in #{ROOT}, which was deleted.");
    let mut app = app();
    arrive(&mut app, vec![session(ROOT, None, "/work", 1), session("ses_other", None, "/work", 2)]);
    app.open(ROOT, &mut Tx::default());
    app.writing_mut().edit = TextEdit::new("half a thought");
    app.open("ses_other", &mut Tx::default());
    delete(&mut app, ROOT);
    app.open_start(&mut Tx::default());
    let instead = app.drafts_in("/work")[0].session.clone();
    let mut drawn = in_window(app, (1300.0, 900.0));
    let settle = |drawn: &mut rune::Runtime<App>| (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    settle(&mut drawn);
    let said = host::words(&mut drawn);
    assert!(said.contains(&says) && said.contains("half a thought"), "{said}");
    host::click(&mut drawn, &format!("waits-{instead}"));
    settle(&mut drawn);
    assert_eq!((drawn.state.here(), &*drawn.state.writing().edit.text), (&*instead, "half a thought"));
    assert!(drawn.presented(&format!("was-in-{instead}")).is_some());

    // The user looks elsewhere once more, and it still says so.
    drawn.update(|s, tx| s.open("ses_other", tx));
    drawn.update(|s, tx| s.open(&instead, tx));
    settle(&mut drawn);
    assert!(host::words(&mut drawn).contains(&says));
    host::click(&mut drawn, &format!("was-in-close-{instead}"));
    drawn.update(|s, tx| s.open_start(tx));
    settle(&mut drawn);
    assert!(!host::words(&mut drawn).contains(&says));
    assert_eq!(drawn.state.drafts_in("/work")[0].unarrived_text(), "half a thought");
}

/// The server had it, so only the news that it comes back says that nobody read it. Another window can delete the
/// conversation, also while this one shows another.
#[test]
fn a_message_that_nobody_read_moves_too_when_its_conversation_is_deleted() {
    for is_open in [true, false] {
        let mut app = app();
        exists(&mut app);
        event(&mut app, "session.execution.started", json!({}));
        let id = say(&mut app, "Also this");
        hear(&mut app, Incoming::PromptAccepted { session: ROOT.into(), id });
        if !is_open {
            knows(&mut app, session("ses_other", None, "/work", 2));
            app.open("ses_other", &mut Tx::default());
        }
        event(&mut app, "session.deleted", json!({}));
        app.leave_deleted(&mut Tx::default());
        let moved: Vec<_> = app.text_box.state.drafts().filter(|draft| draft.edit.text == "Also this").collect();
        assert_eq!(moved.len(), 1, "open: {is_open}");
        assert_ne!(moved[0].session, ROOT);
        assert_eq!(app.here() == moved[0].session, is_open);
    }
}

/// The adapter's reason can tell whose the attempt is, and the news that it is gone comes right behind it.
#[test]
fn what_comes_back_from_an_attempt_that_is_deleted_names_no_model_and_keeps_its_text() {
    for (session, is_attempt) in [("ses_duel_a", true), ("ses_a", false)] {
        let mut app = app();
        let info = json!({
            "id": session, "title": "Light it", "location": {"directory": "/work"}, "time": {"created": 1, "updated": 1},
            "model": {"id": "wide", "providerID": "garden"},
        });
        knows(&mut app, opencode::testing::parse_session(&info));
        app.ask(types::Command::Open { session: session.into(), directory: "/work".into() });
        for text in ["Refused", "Unread"] {
            let prompt = types::Prompt { id: format!("msg_{text}"), text: text.into(), ..types::Prompt::default() };
            app.ask(types::Command::Send { session: session.into(), prompt, when: When::Now });
        }
        listen(&mut app);
        let mut error = refused();
        let message = Some("The model wide of garden isn't there".to_owned());
        error.kind = opencode::testing::WireKind::Status { status: 400, tag: None, message };
        app.agents.hear(Incoming::SendFailed { session: session.into(), id: "msg_Refused".into(), error });
        app.agents.hear_event("session.deleted", &json!({"sessionID": session}));
        app.take_in();
        let back: Vec<_> = app
            .news
            .iter()
            .filter_map(|update| match update {
                types::Update::NotSent { text, why, .. } => Some((text.as_str(), why.words())),
                types::Update::Gone(gone) if gone == session => Some(("gone", "")),
                _ => None,
            })
            .collect();
        let whys = if is_attempt {
            ["It didn't work. The reason is hidden until you have chosen in the duel."; 2]
        } else {
            ["The model wide of garden isn't there", "The conversation was deleted before the agent read it."]
        };
        assert_eq!(back, [("Refused", whys[0]), ("Unread", whys[1]), ("gone", "")], "{session}");
        listen(&mut app);
        assert!(app.store.is_gone(session));
    }
}

/// The window asks for something while it hears of the first, and what comes in then is heard later.
#[test]
fn a_message_that_nobody_read_moves_too_when_two_conversations_are_deleted_one_after_the_other() {
    let mut app = app();
    exists(&mut app);
    knows(&mut app, session("ses_other", None, "/work", 2));
    app.text_box.state.insert(Draft::new("ses_other".into(), "/work".into()));
    event(&mut app, "session.execution.started", json!({}));
    let id = say(&mut app, "Also this");
    hear(&mut app, Incoming::PromptAccepted { session: ROOT.into(), id });
    app.agents.hear_event("session.deleted", &json!({"sessionID": "ses_other"}));
    app.take_in();
    app.agents.hear_event("session.deleted", &json!({"sessionID": ROOT}));
    app.hear_news(&mut Tx::default());
    assert!(app.gone.iter().any(|gone| gone.session == ROOT), "it came in while the window heard of the other one");
    listen(&mut app);
    app.leave_deleted(&mut Tx::default());
    assert_eq!(app.writing().edit.text, "Also this");
    assert_ne!(app.here(), ROOT);
}

#[test]
fn files_and_chips_of_a_conversation_that_was_deleted_move_too() {
    let file = |name: &str| {
        types::Attachment { name: name.into(), mime: "text/plain".into(), data: Some("Zm9v".into()) }.into()
    };
    for open in [true, false] {
        let mut app = app();
        exists(&mut app);
        // One message is on its way, and another is being written.
        app.writing_mut().files.push(file("sent.txt"));
        app.writing_mut().edit.insert_pill("thread:ses_a", "#first-room");
        let sent = text_box::send(&mut app, ROOT, When::Now, &mut Tx::default()).expect("something to send");
        app.writing_mut().files.push(file("written.txt"));
        app.writing_mut().edit.insert("see ");
        app.writing_mut().edit.insert_pill("file:docs/guide.md", "@guide.md");
        app.writing_mut().pick.agent = Some("plan".into());
        if !open {
            app.open_new("/elsewhere".into(), &mut Tx::default());
        }
        delete(&mut app, ROOT);
        let moved = app.drafts_in("/work")[0];
        assert_ne!(moved.session, ROOT);
        let all = moved.unarrived();
        let names: Vec<&str> = all.iter().flat_map(|written| &written.files).map(|file| &*file.name).collect();
        assert_eq!(names, ["sent.txt", "written.txt"]);
        assert_eq!(moved.unarrived_text(), "#first-room\n\nsee @guide.md");
        let chips: Vec<_> = all.iter().flat_map(|written| &written.chips).map(|(_, _, chip)| chip.clone()).collect();
        assert_eq!(chips, [text_box::Chip::Thread("ses_a".into()), text_box::Chip::File("docs/guide.md".into())]);
        assert_eq!(moved.pick.agent.as_deref(), Some("plan"));
        // What the server says about it later changes nothing.
        let id = moved.session.clone();
        hear(&mut app, Incoming::SendFailed { session: ROOT.into(), id: sent, error: refused() });
        assert_eq!(app.text_box.state.draft(&id).unwrap().unarrived().len(), 2);
    }
}

fn window_with(conversation: Conversation, kept: Kept) -> App {
    let (agents, _) = opencode::testing::opencode();
    let (tracker, directory) = (Box::new(tracker::Nowhere::default()), "/work".into());
    let mut app = App::new(Launch { agents, tracker, directory, conversation, start: false, by_chance: false, kept });
    app.attach(std::sync::Arc::new(|| {}));
    app
}

/// What a window kept that has a draft for the existing conversation `ses_a` and crashed.
fn left_by_a_crash() -> Kept {
    let mut before = app();
    arrive(&mut before, vec![session("ses_a", None, "/work", 1)]);
    before.open("ses_a", &mut Tx::default());
    before.writing_mut().edit = TextEdit::new("half a thought");
    text_box::save(&mut before);
    as_if_it_crashed(before)
}

/// What the window `before` kept, as if it had crashed after that.
fn as_if_it_crashed(mut before: App) -> Kept {
    // The process of this test goes on, so the draft gets the name of another one.
    let crashed = before.kept.take("text-box", |entries| {
        for draft in entries["drafts"].as_object_mut().unwrap().values_mut() {
            let mut whole: Value = serde_json::from_str(draft.as_str().unwrap()).unwrap();
            whole["window"] = "crashed".into();
            *draft = whole.to_string().into();
        }
    });
    crashed.unwrap();
    before.kept
}

/// The window that opens next.
fn after_a_crash() -> App {
    window_with(Conversation::New(ROOT.into()), left_by_a_crash())
}

/// Both read the file before either of them took anything.
#[test]
fn a_draft_goes_to_one_of_two_windows_that_start_at_once() {
    let left = left_by_a_crash();
    let folder = left.folder().to_owned();
    let mut windows = [(); 2].map(|()| Kept::read(folder.clone()).unwrap()).map(|kept| {
        assert!(kept.part("text-box").unwrap().to_string().contains("half a thought"));
        kept
    });
    let last = windows.last_mut().unwrap();
    // It is about more than what each of them knows of.
    last.keep("projects", json!({ "swapped": true })).unwrap();
    let windows = windows.map(|kept| window_with(Conversation::New(ROOT.into()), kept));
    let taken = windows.iter().map(|app| app.text_box.state.draft("ses_a").map(Draft::unarrived_text));
    assert_eq!(taken.collect::<Vec<_>>(), [Some("half a thought".to_owned()), None]);
    let file = std::fs::read_to_string(folder.join("window.json")).unwrap();
    assert_eq!(file.matches("half a thought").count(), 1, "{file}");
    std::fs::remove_dir_all(folder).unwrap();
}

/// The window opens on the latest conversation, and the person is faster than the server's list.
#[test]
fn a_message_to_a_conversation_that_exists_never_starts_one() {
    let (agents, asked) = opencode::testing::opencode();
    let (tracker, directory) = (Box::new(tracker::Nowhere::default()), "/work".into());
    let kept = Kept::read(crate::kept::tests::nowhere()).unwrap();
    let conversation = Conversation::Open(ROOT.into());
    let mut app = App::new(Launch { agents, tracker, directory, conversation, start: false, by_chance: false, kept });
    app.attach(std::sync::Arc::new(|| {}));
    asked.take(&app.agents);
    let id = say(&mut app, "Hello");
    let all = asked.take(&app.agents);
    assert!(all.iter().any(|asked| asked == "send ses_root"), "{all:?}");
    // Another one is never this one.
    app.open_new("/work".into(), &mut Tx::default());
    assert_ne!(app.here(), ROOT);
    app.open(ROOT, &mut Tx::default());
    // The server doesn't have it after all.
    hear(&mut app, Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
    assert_eq!(app.writing().edit.text, "Hello");
}

#[test]
fn a_project_with_only_a_draft_opens_that() {
    let mut app = app();
    let tx = &mut Tx::default();
    arrive(&mut app, Vec::new());
    app.open_new("/notes".into(), tx);
    let draft = app.here().to_owned();
    app.writing_mut().edit = TextEdit::new("half a thought");
    app.go(Place::Home, tx);
    // The next window doesn't know what was open last in it.
    app.last.clear();
    app.go(Place::Project("/notes".into()), tx);
    assert_eq!(app.here(), draft);
}

/// The server's list comes after the drafts.
#[test]
fn a_draft_of_the_last_window_is_no_new_conversation() {
    let mut app = after_a_crash();
    let tx = &mut Tx::default();
    assert_eq!(app.text_box.state.draft("ses_a").unwrap().edit.text, "half a thought");
    assert!(app.drafts_in("/work").is_empty());
    app.open_new("/work".into(), tx);
    assert_ne!(app.here(), "ses_a");
    arrive(&mut app, vec![session("ses_a", None, "/work", 1)]);
    app.open_new("/work".into(), tx);
    assert_ne!(app.here(), "ses_a");
    app.open("ses_a", tx);
    assert_eq!(app.writing().edit.text, "half a thought");
}

/// The server leaves archived and old conversations out of its list, so one that isn't there may well exist.
#[test]
fn a_draft_stays_with_a_conversation_that_is_not_listed() {
    let mut app = after_a_crash();
    arrive(&mut app, vec![session("ses_b", None, "/work", 1)]);
    // The words can be found, and they aren't taken for a new conversation.
    let listed = |app: &App| -> Vec<(String, String)> {
        app.drafts_in("/work").into_iter().map(|draft| (draft.session.clone(), draft.unarrived_text())).collect()
    };
    let wanted = [("ses_a".to_owned(), "half a thought".to_owned())];
    assert_eq!(listed(&app), wanted);
    let tx = &mut Tx::default();
    app.open_new("/work".into(), tx);
    assert_ne!(app.here(), "ses_a");
    app.open("ses_a", tx);
    assert_eq!((app.writing().edit.text.as_str(), &app.writing().notice), ("half a thought", &None));
    // Once the server names it, it is a conversation like any other.
    knows(&mut app, session("ses_a", None, "/work", 1));
    assert!(listed(&app).is_empty());
    assert_eq!(app.writing().edit.text, "half a thought");
}

/// Its messages show, or it turns out to be deleted. A new one would be gone too, so nobody asks about that.
#[test]
fn a_conversation_that_is_not_listed_is_looked_up_when_it_is_opened() {
    let looked_up = |app: &App, asked: &Asked| -> Vec<String> {
        asked.take(&app.agents).into_iter().filter(|asked| asked.starts_with("lookup")).collect()
    };
    let window = |conversation, kept| {
        let (agents, asked) = opencode::testing::opencode();
        let (tracker, directory) = (Box::new(tracker::Nowhere::default()), "/work".into());
        let mut app =
            App::new(Launch { agents, tracker, directory, conversation, start: false, by_chance: false, kept });
        app.attach(std::sync::Arc::new(|| {}));
        (app, asked)
    };
    let (mut app, asked) = window(Conversation::New(ROOT.into()), left_by_a_crash());
    app.poll(0.0, &mut Tx::default());
    assert_eq!(looked_up(&app, &asked), [""; 0], "the server's list comes first");
    arrive(&mut app, vec![session("ses_b", None, "/work", 1)]);
    app.poll(0.0, &mut Tx::default());
    assert_eq!(looked_up(&app, &asked), ["lookup ses_a"], "what was written there may have to move");
    app.poll(0.0, &mut Tx::default());
    assert_eq!(looked_up(&app, &asked), [""; 0], "once");
    let tx = &mut Tx::default();
    for open in ["ses_b", "ses_a", ROOT] {
        app.open(open, tx);
        assert_eq!(looked_up(&app, &asked), [""; 0], "{open}");
    }
    let (app, asked) = window(Conversation::Open("ses_a".into()), Kept::read(crate::kept::tests::nowhere()).unwrap());
    assert_eq!(looked_up(&app, &asked), ["lookup ses_a"]);
}

/// The list of conversations leaves it out, but not what was written in it.
#[test]
fn a_draft_in_an_archived_conversation_can_be_found() {
    let mut app = after_a_crash();
    arrive(&mut app, vec![]);
    let info = opencode::testing::parse_session(&json!({
        "id": "ses_a", "title": "a", "projectID": "global", "location": {"directory": "/work"},
        "time": {"created": 1, "updated": 1, "archived": 2},
    }));
    knows(&mut app, info);
    assert!(app.info().is_none() && app.store.session("ses_a").unwrap().archived.is_some());
    let drafts: Vec<&str> = app.drafts_in("/work").into_iter().map(|draft| &*draft.session).collect();
    assert_eq!(drafts, ["ses_a"]);
}

#[test]
fn a_draft_moves_to_a_new_conversation_when_the_server_says_that_its_own_is_gone() {
    for open in [true, false] {
        let mut app = after_a_crash();
        arrive(&mut app, vec![]);
        let tx = &mut Tx::default();
        if open {
            app.open("ses_a", tx);
        }
        hear(&mut app, Incoming::LookupMissing("ses_a".into()));
        app.leave_deleted(tx);
        assert!(app.text_box.state.draft("ses_a").is_none());
        let drafts: Vec<&Draft> = app.drafts_in("/work");
        assert_eq!(drafts.iter().map(|draft| draft.unarrived_text()).collect::<Vec<_>>(), ["half a thought"]);
        assert!(drafts[0].session != "ses_a" && !drafts[0].has_begun());
        // The last window knew its name.
        assert_eq!(drafts[0].summary().was_in, Some(types::Deleted { name: Some("ses_a".into()) }));
    }
}

#[test]
fn a_conversation_deleted_out_of_sight_leaves_no_empty_one_behind() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_a", None, "/a", 1), session("ses_b", None, "/a", 2)]);
    let tx = &mut Tx::default();
    app.open("ses_b", tx);
    app.open_start(tx);
    delete(&mut app, "ses_b");
    app.open_project("/a", tx);
    assert_eq!(app.here(), "ses_a");
}

#[test]
fn a_new_conversation_says_nothing_about_a_deleted_one() {
    let mut app = app();
    exists(&mut app);
    delete(&mut app, ROOT);
    assert_eq!(app.chat_trouble().len(), 1);
    let instead = app.here().to_owned();
    app.writing_mut().edit = TextEdit::new("a new thought");
    assert_eq!(app.state(&instead), State::Draft, "nothing was sent");
    app.open_new("/work".into(), &mut Tx::default());
    assert!(app.chat_trouble().is_empty());
}

#[test]
fn a_deleted_thread_makes_way_for_its_conversation() {
    let mut app = app();
    exists(&mut app);
    knows(&mut app, session("ses_thread", Some(ROOT), "/work", 2));
    app.open("ses_thread", &mut Tx::default());
    delete(&mut app, "ses_thread");
    assert_eq!(app.here(), ROOT);
    app.open("ses_thread", &mut Tx::default());
    assert_eq!(app.here(), ROOT);
}

#[test]
fn a_thread_and_its_conversation_can_be_deleted_at_once() {
    let mut app = app();
    exists(&mut app);
    knows(&mut app, session("ses_thread", Some(ROOT), "/work", 2));
    app.open("ses_thread", &mut Tx::default());
    event(&mut app, "session.deleted", json!({"sessionID": "ses_thread"}));
    delete(&mut app, ROOT);
    assert!(app.info().is_none() && app.writes());
}

#[test]
fn new_conversations_whose_message_was_not_sent_are_listed() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_a", None, "/a", 1)]);
    let tx = &mut Tx::default();
    let sent = ["one", "two"].map(|text| {
        app.open_new("/a".into(), tx);
        (app.here().to_owned(), say(&mut app, text))
    });
    app.open_start(tx);
    for (session, id) in sent.clone() {
        hear(&mut app, Incoming::SendFailed { session, id, error: refused() });
    }
    let listed: Vec<(String, State)> =
        going_on(&app, "/a").into_iter().map(|(session, state)| (app.name(session), state)).collect();
    let [one, two, a] = ["one", "two", "ses_a"].map(str::to_owned);
    assert_eq!(listed, [(two, State::Unsent), (one, State::Unsent), (a, State::Idle)]);
    app.open_new("/a".into(), tx);
    assert!(!app.writing().has_text(), "the person asked for a new one");
    app.open(&sent[0].0, tx);
    assert_eq!(app.writing().edit.text, "one");
}

#[test]
fn a_message_of_another_session_is_opened_and_scrolled_to() {
    let mut app = app();
    exists(&mut app);
    knows(&mut app, session("ses_other", None, "/work", 2));
    let said = |at: i64| {
        let (id, text) = (format!("msg_{at:03}"), format!("Lamp {at} is lit."));
        types::Message::User(types::UserMessage { id, created: Some(at), text, ..Default::default() })
    };
    let messages = (0..100).map(said).collect();
    app.store.apply(Update::Messages { session: "ses_other".into(), messages, older: false });
    let mut drawn = host::draw(app, (1400.0, 900.0), crate::view::view);
    let place = |message: &str| {
        Place::Message(types::tracker::MessageRef { session: "ses_other".into(), message: message.into() })
    };
    drawn.update(|app, tx| {
        app.go(place("msg_020"), tx);
        app.poll(1.0, tx);
    });
    (0..90).for_each(|_| {
        drawn.frame(1.0 / 60.0);
    });
    assert_eq!(drawn.state.here(), "ses_other");
    let shown = |drawn: &rune::Runtime<App>, key: &str| {
        drawn.presented(key).is_some_and(|([_, y, _, h], _)| y > 0.0 && y + h < 900.0)
    };
    assert!(shown(&drawn, "message-msg_020"), "{:?}", drawn.presented("message-msg_020"));
    assert!(!shown(&drawn, "message-msg_099"), "a session by itself opens at its end");
}

/// The chat asks about the files, so the same isn't said above the text box, unless nobody sees the question.
#[test]
fn a_question_about_files_is_not_said_twice() {
    let mut app = app();
    exists(&mut app);
    let session = app.open.clone();
    let said = types::UserMessage { id: "msg_1".into(), created: Some(1), text: "Go.".into(), ..Default::default() };
    let messages = vec![types::Message::User(said)];
    app.store.apply(Update::Messages { session: session.clone(), messages, older: false });
    let mut drawn = host::draw(app, (1400.0, 900.0), crate::view::view);
    let mut asks = |elsewhere: bool| {
        drawn.update(|app, _| (app.page, app.problem) = (Page::Talk, None));
        let ([x, y, ..], _) = drawn.presented("message-msg_1").expect("the message is there");
        drawn.pointer_move(x + 100.0, y + 10.0);
        for key in ["more-msg_1", "do-rewind-msg_1", "rewind-files"] {
            drawn.frame(1.0);
            host::click(&mut drawn, key);
        }
        // Its ticket is the newest, and there aren't many.
        let why = types::Refusal::Overwrites {
            why: "Files.".into(),
            files: vec!["a".into()],
            unclear: Vec::new(),
            stays: Vec::new(),
            nothing: false,
        };
        let refused = |ticket| Update::Refused { ticket: types::Ticket(ticket), why: why.clone() };
        let ours =
            (0..1000).rev().find(|ticket| crate::parts::conversation::shows_itself(&drawn.state, &refused(*ticket)));
        let ours = refused(ours.expect("it was sent"));
        drawn.update(|app, tx| {
            app.page = if elsewhere { Page::Start } else { Page::Talk };
            app.hear(&ours, tx);
        });
        drawn.state.problem.clone()
    };
    assert_eq!(asks(false), None);
    assert_eq!(asks(true).as_deref(), Some("Files."));
}

/// As "Rewind to here" at the message does, and "Bring them back" takes it out again.
#[test]
fn rewind_in_the_text_box_gives_the_message_back() {
    let mut app = app();
    exists(&mut app);
    let session = app.open.clone();
    let picture = types::Attachment { name: "map.png".into(), mime: "image/png".into(), data: Some("TWFw".into()) };
    let said = types::UserMessage {
        id: "msg_1".into(),
        created: Some(1),
        text: "Paint the lamp.".into(),
        files: vec![picture.clone()],
        ..Default::default()
    };
    let messages = vec![types::Message::User(said)];
    app.store.apply(Update::Messages { session: session.clone(), messages, older: false });
    let mut drawn = host::draw(app, (1400.0, 900.0), crate::view::view);
    let press = |drawn: &mut rune::Runtime<App>, key: rune::Key| {
        let key = rune::KeyEvent { key, mods: rune::Mods::NONE };
        drawn.key(key.clone());
        drawn.key_up(key);
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    drawn.update(|app, tx| {
        app.page = Page::Talk;
        text_box::insert(app, ROOT, host::Insert::Text("Mine".into()), tx);
        app.text_box.state.draft_mut(ROOT).unwrap().edit = TextEdit::new("/rewind");
        app.text_box.state.draft_mut(ROOT).unwrap().edit.focused = true;
    });
    drawn.frame(1.0);
    (0..3).for_each(|_| press(&mut drawn, rune::Key::Enter));
    let draft = |drawn: &rune::Runtime<App>| {
        let draft = drawn.state.text_box.state.draft(ROOT).unwrap();
        (draft.edit.text.clone(), draft.files.len())
    };
    assert_eq!(draft(&drawn), (String::new(), 0), "it may still be refused");
    let hear = |drawn: &mut rune::Runtime<App>| {
        // The ticket of the step isn't known here, and there aren't many.
        drawn.update(|app, tx| (0..1000).for_each(|ticket| app.hear(&Update::Done(types::Ticket(ticket)), tx)));
        drawn.frame(1.0);
    };
    hear(&mut drawn);
    assert_eq!(draft(&drawn), ("Paint the lamp.".to_owned(), 1));
    drawn.update(|app, tx| {
        let known = app.store.session(ROOT).unwrap().clone();
        let hidden = Update::Session(Box::new(types::Session { rewound_to: Some("msg_1".into()), ..known }));
        app.store.apply(hidden.clone());
        app.hear(&hidden, tx);
    });
    (0..3).for_each(|_| _ = drawn.frame(1.0));
    host::click(&mut drawn, "undo-rewind-ses_root");
    hear(&mut drawn);
    assert_eq!(draft(&drawn), (String::new(), 0));
}

#[test]
fn messages_that_could_not_be_read_again_are_said_to_be_missing() {
    let (mut app, asked) = asking();
    exists(&mut app);
    hear(&mut app, Incoming::Messages { session: ROOT.into(), messages: Vec::new() });
    let page = "/api/session/ses_root/message?limit=80&order=desc";
    hear(&mut app, Incoming::Failed(WireError::new("GET", page, WireKind::TimedOut)));
    assert_eq!(app.chat_trouble().len(), 1);
    assert!(app.agents.owes());
    asked.take(&app.agents);
    app.agents.alarm_rings();
    app.agents.alarm_rings();
    assert_eq!(asked.take(&app.agents), ["page ses_root"]);
}

#[test]
fn an_error_the_person_has_seen_makes_room_for_news() {
    let mut app = app();
    let ended = |id: &str, viewed: Option<i64>, outcome| {
        let mut ended = session(id, None, "/a", 1);
        ended.outcome = outcome;
        ended.idle = opencode::testing::OptTimestamp::from_option(Some(2));
        ended.viewed = opencode::testing::OptTimestamp::from_option(viewed);
        ended
    };
    arrive(
        &mut app,
        vec![
            ended("ses_seen", Some(2), SessionOutcome::Failed),
            ended("ses_reply", None, SessionOutcome::Succeeded),
            ended("ses_error", None, SessionOutcome::Failed),
        ],
    );
    let all = [("ses_error", State::Failed), ("ses_reply", State::NewReply), ("ses_seen", State::Idle)];
    assert_eq!(going_on(&app, "/a"), all);
}

/// Two things can go wrong at once, and a line that stood there for a moment wasn't read.
#[test]
fn a_new_message_leaves_the_one_before_it_until_somebody_closes_that() {
    use host::Host as _;
    use text_box::TextBoxHost as _;
    let mut app = app();
    exists(&mut app);
    ["one", "two", "one", "three"].iter().for_each(|said| app.say((*said).into()));
    let all = |app: &App| app.problem.iter().chain(&app.earlier).cloned().collect::<Vec<_>>().join(" ");
    assert_eq!(all(&app), "three one two", "the same twice is one");
    app.page = Page::Talk;
    let mut drawn = host::draw(app, (1400.0, 900.0), crate::view::view);
    let at = |drawn: &rune::Runtime<App>, key: &str| drawn.presented(key).map(|(rect, _)| rect[1]);
    assert!(at(&drawn, "problem-2") < at(&drawn, "problem-1") && at(&drawn, "problem-1") < at(&drawn, "problem"));
    let pass = |drawn: &mut rune::Runtime<App>, seconds: f64| {
        drawn.update(|app, tx| _ = app.poll(app.clock() + seconds, tx));
        drawn.frame(0.1);
    };
    host::click(&mut drawn, "close-problem-1");
    pass(&mut drawn, 1.0);
    assert_eq!(all(&drawn.state), "three two");
    // A double click closes one: the next one moved under the pointer.
    host::click(&mut drawn, "close-problem");
    host::click(&mut drawn, "close-problem");
    assert_eq!(all(&drawn.state), "two");
    pass(&mut drawn, 1.0);
    host::click(&mut drawn, "close-problem");
    assert_eq!(all(&drawn.state), "");
    // Whoever sends a message has seen them.
    drawn.update(|app, _| {
        (0..9).for_each(|at| app.say(at.to_string()));
        assert_eq!(all(app), "8 7 6 5 4");
        (0..5).for_each(|at| app.say(format!("{at} {}", "long ".repeat(300))));
    });
    drawn.frame(0.1);
    let (rect, _) = drawn.presented("earlier-problems").unwrap();
    assert!(rect[3] <= 240.0, "there is room to write: {rect:?}");
    drawn.update(|app, tx| {
        app.sent(ROOT, "msg_1", true, tx);
        assert_eq!(all(app), "");
    });
}

/// What isn't so any more goes, also when something else was said since.
#[test]
fn an_earlier_message_that_is_over_goes() {
    let mut app = app();
    app.says(format!("The chat was deleted.{GOES_HERE}"));
    app.says(format!("{} The disk is full.", text_box::UNKEPT));
    app.says("Something else.".into());
    app.write_again(&mut Tx::default());
    assert_eq!(app.earlier, [format!("The chat was deleted.{GOES_HERE}")]);
    app.moved(&mut Tx::default());
    assert_eq!(
        (app.problem.as_deref(), &*app.earlier),
        (Some("Something else."), &["The chat was deleted.".to_owned()][..])
    );
}

/// It can be one of another conversation, and nobody may have read the error yet.
#[test]
fn a_message_that_goes_out_by_itself_leaves_the_error_above_the_text_box() {
    use text_box::TextBoxHost as _;
    let mut app = app();
    exists(&mut app);
    for (from_field, stays) in [(false, true), (true, false)] {
        app.problem = Some("no".into());
        app.sent(ROOT, "msg_1", from_field, &mut Tx::default());
        assert_eq!(app.problem.is_some(), stays);
    }
}

#[test]
fn what_a_page_shows_as_unknown_leaves_the_error_above_it() {
    let mut app = app();
    listen(&mut app);
    app.problem = Some("The message wasn't sent.".into());
    // The usage page asks for the tokens of everything, and says itself what came of it.
    app.go(Place::Usage, &mut Tx::default());
    let refused = |ticket| Update::Refused { ticket, why: types::Refusal::Failed("The server is busy.".into()) };
    let last = app.agents.send(types::Command::Limits);
    let asked = (0..last.0).map(types::Ticket).filter(|ticket| projects::shows_itself(&app, &refused(*ticket)));
    let asked: Vec<_> = asked.collect();
    assert!(!asked.is_empty(), "the page asked for something");
    for ticket in asked {
        app.hear(&refused(ticket), &mut Tx::default());
        assert_eq!(app.problem.as_deref(), Some("The message wasn't sent."));
    }
    app.hear(&refused(types::Ticket(last.0 + 1)), &mut Tx::default());
    assert_eq!(app.problem.as_deref(), Some("The server is busy."), "what nobody shows is said");
}

#[test]
fn the_palette_offers_the_text_boxes_commands_and_a_thread_only_those_without_one() {
    use ::projects::ProjectsHost as _;
    let mut app = app();
    arrive(&mut app, vec![session(ROOT, None, "/work", 1), session("ses_child", Some(ROOT), "/work", 2)]);
    app.open("ses_child", &mut Tx::default());
    let names = |app: &App, of: &str| app.commands(of).into_iter().map(|one| one.name).collect::<Vec<_>>();
    assert_eq!(names(&app, "ses_child"), ["compact", "fork"]);
    app.open(ROOT, &mut Tx::default());
    let here = names(&app, ROOT);
    assert!(["task", "model", "open", "compact"].iter().all(|name| here.contains(&(*name).to_owned())), "{here:?}");
    assert!(!here.contains(&"stop".to_owned()), "nothing works");
    // One that needs more words goes into the text box, before what is there.
    app.writing_mut().edit = TextEdit::new("the lamp");
    let task = app.commands(ROOT).into_iter().find(|one| one.name == "task").unwrap();
    app.run_command(ROOT, &task.id, &mut Tx::default());
    assert_eq!(app.writing().edit.text, "/task the lamp");
    app.run_command(ROOT, "own stop", &mut Tx::default());
    assert_eq!(app.problem.as_deref(), Some("This command can't do anything here any more."));
}

#[test]
fn a_command_from_the_palette_does_nothing_when_its_conversation_was_deleted() {
    use ::projects::ProjectsHost as _;
    let mut app = app();
    exists(&mut app);
    let offered = app.commands(ROOT);
    assert!(offered.len() > 5);
    delete(&mut app, ROOT);
    for one in offered {
        app.problem = None;
        app.run_command(ROOT, &one.id, &mut Tx::default());
        assert_eq!(app.problem.as_deref(), Some("This conversation or thread was deleted."), "/{}", one.name);
    }
    assert!(app.commands(ROOT).is_empty());
}

#[test]
fn while_a_request_has_the_text_boxs_place_its_commands_say_so() {
    use ::projects::ProjectsHost as _;
    let mut app = app();
    exists(&mut app);
    app.writing_mut().edit = TextEdit::new("a draft");
    event(&mut app, "permission.asked", approval(ROOT));
    let offered = app.commands(ROOT);
    let waits = |name: &str| offered.iter().find(|one| one.name == name).unwrap().why_not.is_some();
    assert!(waits("task") && waits("model") && waits("open"));
    assert!(!waits("usage") && !waits("compact") && !waits("clear"));
    app.run_command(ROOT, "own task", &mut Tx::default());
    assert_eq!(app.problem.as_deref(), Some("Answer what waits here first."));
    assert_eq!(app.writing().edit.text, "a draft", "nothing was written where nobody sees it");
}

#[test]
fn a_command_for_the_text_box_brings_the_chat_to_the_front() {
    use ::projects::ProjectsHost as _;
    let mut app = app();
    exists(&mut app);
    for (id, chat) in [("own compact", false), ("own task", true)] {
        app.projects.canvas_first = true;
        app.run_command(ROOT, id, &mut Tx::default());
        assert_eq!(!app.projects.canvas_first, chat, "{id}");
    }
}

/// Whoever asked is gone, so nobody would hear the answer.
#[test]
fn questions_go_when_the_program_that_delivers_does() {
    use std::io::Write as _;
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let there = std::os::unix::net::UnixListener::bind(folder.join(delivery::windows::SOCKET)).unwrap();
    let mut app = app();
    let (woke, wakes) = std::sync::mpsc::channel();
    app.projects.delivery.connect(
        folder.clone(),
        Duration::from_secs(60),
        std::sync::Arc::new(move || _ = woke.send(())),
    );
    let until = |app: &mut App, questions: usize| {
        while ::projects::questions(app) != questions {
            wakes.recv_timeout(Duration::from_secs(10)).expect("it is told");
            app.poll(0.0, &mut Tx::default());
        }
    };
    let (mut window, _) = there.accept().unwrap();
    let note = json!({"note": {"key": "talk", "kind": "question", "title": "Too many", "text": "", "opens": "home",
        "choices": [{"id": "stop", "label": "Stop"}]}});
    writeln!(window, "{note}").unwrap();
    until(&mut app, 1);
    window.shutdown(std::net::Shutdown::Both).unwrap();
    until(&mut app, 0);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_is_wrong_is_said_once_and_begins_with_what_is_lost() {
    use delivery::windows::About;
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    let gone = "The agents can't be reached right now.";
    let harness = (About::Agents, gone);
    // It says it in the words of the tracker's client, too.
    let no_tracker = (About::Tracker, "The work tracker can't be reached: refused.");
    let lost = (About::Letters, "A reaction didn't reach the agent: no such session");
    app.projects.delivery.has(&[harness, no_tracker, (About::Sounds, "There are no sounds."), lost]);
    let all = app.trouble();
    let letters = |one: &String| one.starts_with("Reactions and replies may not reach the agents.");
    assert_eq!(all.iter().map(letters).collect::<Vec<_>>(), [true, true, false, false], "{all:?}");
    assert_eq!(all[2], "There are no sounds.");
    app.store.offline = Some("connection refused".into());
    let ended = "Agents can't work right now, because the part of the app that runs them stopped. It is started again.";
    app.projects.delivery.has(&[(About::NoServer, ended)]);
    assert_eq!(app.trouble(), [ended]);
    let again = "What agents did a moment ago was cut off. It was started again.";
    app.projects.delivery.has(&[(About::NewServer, again)]);
    assert_eq!(app.trouble(), ["connection refused", again]);
    app.projects.delivery.has(&[harness, no_tracker]);
    app.store.offline = Some(gone.into());
    told.borrow_mut().news.push(types::tracker::Update::Offline("The work tracker stopped.".into()));
    app.poll(0.0, &mut Tx::default());
    app.poll(60.0, &mut Tx::default());
    let all = app.trouble();
    assert_eq!(all, [gone]);
    let missing = crate::missing::missing(&app).unwrap();
    assert!(
        missing.says.starts_with("Tasks, reactions, replies") && missing.why.starts_with("The work tracker stopped.")
    );
}

/// Each time looks at all of them, so thousands that arrive together froze the window.
#[test]
fn conversations_that_arrive_together_are_arranged_together() {
    let mut app = app();
    app.lists = (true, true);
    listen(&mut app);
    let before = app.arranged;
    let one = |at: usize| {
        Update::Session(Box::new(types::Session {
            id: format!("ses_{at}"),
            directory: format!("/lamp{}", at % 3),
            ..types::Session::default()
        }))
    };
    (0..1000).for_each(|at| app.know(one(at)));
    app.hear_news(&mut Tx::default());
    assert!((1..=2).contains(&(app.arranged - before)), "{}", app.arranged - before);
    let mut order = app.store.projects.order().to_vec();
    order.sort();
    assert_eq!(order, ["/lamp0", "/lamp1", "/lamp2", "/work"]);
}

/// The older ones can take a while, or never load.
#[test]
fn the_projects_of_the_newest_conversations_do_not_wait_for_the_older_ones() {
    let shown = |app: &App| {
        let mut order = app.store.projects.order().to_vec();
        order.sort();
        order
    };
    let mut app = app();
    let row = |at: usize, directory: &str| session(&format!("ses_{at}"), None, directory, 1);
    app.agents.hear(Incoming::Projects(Vec::new()));
    let newest = (0..500).map(|at| row(at, ["/lamp", "/boat"][at % 2])).collect();
    hear(&mut app, Incoming::Sessions { sessions: newest, epoch: 0 });
    assert_eq!(app.lists, (true, false), "these aren't all");
    assert_eq!(shown(&app), ["/boat", "/lamp", "/work"]);
    // One that is heard of meanwhile brings its project, and takes it along when it goes.
    knows(&mut app, row(900, "/bell"));
    assert_eq!(shown(&app), ["/bell", "/boat", "/lamp", "/work"]);
    event(&mut app, "session.deleted", json!({"sessionID": "ses_900"}));
    assert_eq!(shown(&app), ["/boat", "/lamp", "/work"]);
}

#[test]
fn a_home_folder_that_nobody_named_is_no_project() {
    let shown = |by_chance: bool| {
        let mut app = app();
        app.by_chance = by_chance;
        arrive(&mut app, vec![session("ses_a", None, "/lamp", 1)]);
        app.arrange();
        app.store.projects.order().to_vec()
    };
    assert_eq!(shown(false), ["/lamp", "/work"]);
    assert_eq!(shown(true), ["/lamp"]);

    let mut app = app();
    app.by_chance = true;
    arrive(&mut app, Vec::new());
    app.go(Place::New("/notes".into()), &mut Tx::default());
    app.go(Place::Home, &mut Tx::default());
    assert_eq!(app.store.projects.order(), ["/notes"], "nothing was said there yet");
    // The person opens the home folder after all.
    app.go(Place::New("/work".into()), &mut Tx::default());
    app.go(Place::Home, &mut Tx::default());
    assert_eq!(app.store.projects.order(), ["/notes", "/work"]);
}

/// The server has one project for all clones of a repository, and names one folder for it. Whoever clicks on that one must
/// not write to an agent that works in another.
#[test]
fn a_click_on_one_clone_never_opens_a_conversation_of_another() {
    let mut app = app();
    let there = |id: &str, directory: &str| {
        let info = json!({
            "id": id, "projectID": "p", "title": id, "location": {"directory": directory},
            "time": {"created": 1, "updated": 1}
        });
        parse_session(&info)
    };
    let plain = json!({"id": "p", "canonical": "/plain", "vcs": "git", "time": {}});
    hear(&mut app, Incoming::Projects(vec![parse_project(&plain).unwrap()]));
    let all = vec![there("ses_plain", "/plain"), there("ses_clone", "/clone")];
    hear(&mut app, Incoming::Sessions { sessions: all, epoch: 0 });
    // At first nobody knows where it belongs, and it stands under no project.
    app.go(Place::Session("ses_clone".into()), &mut Tx::default());
    assert_eq!(app.home(), "/clone");
    assert!(!app.store.projects.order().contains(&"/clone".to_owned()) && app.store.is_loading("/plain"));
    assert_eq!(app.store.conversations("/plain").len(), 1);
    app.go(Place::Home, &mut Tx::default());
    app.agents.hear_checkout("p", "/clone", Some("/clone"));
    listen(&mut app);
    let mut order = app.store.projects.order().to_vec();
    order.sort_unstable();
    assert_eq!(order, ["/clone", "/plain", "/work"], "each has an icon");
    assert!(!app.store.is_loading("/plain"));
    for (home, session) in [("/plain", "ses_plain"), ("/clone", "ses_clone"), ("/plain", "ses_plain")] {
        app.go(Place::Project(home.into()), &mut Tx::default());
        assert_eq!((app.here(), app.home()), (session, home));
    }
    // A new conversation begins in the folder whose name is above it.
    app.go(Place::New("/clone".into()), &mut Tx::default());
    let new = app.here().to_owned();
    assert_eq!((app.directory_of(&new), app.home()), (Some("/clone"), "/clone"));
}

/// After a start it takes seconds until the server has said where each conversation works, and it may fail to.
#[test]
fn until_a_clone_is_known_nobody_is_led_into_it_and_no_words_go_astray() {
    let begin = || {
        let mut app = app();
        let plain = json!({"id": "p", "canonical": "/plain", "vcs": "git", "time": {}});
        hear(&mut app, Incoming::Projects(vec![parse_project(&plain).unwrap()]));
        let place = json!({"directory": "/clone"});
        let time = json!({"created": 9, "updated": 9});
        let info = json!({"id": "ses_clone", "projectID": "p", "title": "a", "location": place, "time": time});
        hear(&mut app, Incoming::Sessions { sessions: vec![parse_session(&info)], epoch: 0 });
        app
    };
    let mut app = begin();
    app.go(Place::Project("/plain".into()), &mut Tx::default());
    assert_ne!(app.here(), "ses_clone", "its agent works elsewhere, maybe");
    let here = app.here().to_owned();
    assert_eq!(app.directory_of(&here), Some("/plain"));
    // Nor when the window was in it before.
    app.go(Place::Session("ses_clone".into()), &mut Tx::default());
    app.go(Place::Project("/plain".into()), &mut Tx::default());
    assert_ne!(app.here(), "ses_clone");
    // The server says that it is in the project's own checkout after all.
    app.agents.hear_checkout("p", "/clone", None);
    listen(&mut app);
    app.go(Place::Session("ses_clone".into()), &mut Tx::default());
    app.go(Place::Home, &mut Tx::default());
    app.go(Place::Project("/plain".into()), &mut Tx::default());
    assert_eq!(app.here(), "ses_clone");

    for fails in [false, true] {
        let mut app = begin();
        if fails {
            let why = WireError::new("GET", "/api/worktree", WireKind::Shape("No.".into()));
            app.agents.hear_no_checkouts("p", why);
            listen(&mut app);
            let says = |app: &App| app.trouble().iter().any(|says| says.contains("Which project that is"));
            assert!(says(&app), "{:?}", app.trouble());
            hear(&mut app, Incoming::Reconnected);
            assert!(!says(&app), "it is asked again");
        }
        app.go(Place::Session("ses_clone".into()), &mut Tx::default());
        app.writing_mut().edit = TextEdit::new("Change the clone");
        app.note_known();
        delete(&mut app, "ses_clone");
        let words = app.text_box.state.drafts().find(|draft| draft.unarrived_text() == "Change the clone");
        assert_eq!(words.map(|draft| &*draft.directory), Some("/clone"), "failed: {fails}");
    }
}

/// What the version before kept for a window with two clones of a repository: the server named only the first one, so the
/// draft in the other has the first one's folder as that of its project. `{plain}` and `{clone}` are their folders.
const BEFORE_CLONES: &str = r#"{
  "projects": {"places": {"{plain}": {"at": 1.0}}, "colors": {"{clone}": 5, "{plain}": 6}, "colored": true, "since": 1},
  "text-box": {"aside": {}, "drafts": {
    "ses_clone crashed": "{\"session\":\"ses_clone\",\"window\":\"crashed\",\"directory\":\"{clone}\",\"begun\":true,\"known\":{\"name\":\"ses_clone\",\"folder\":\"{plain}\"},\"written\":{\"text\":\"for the clone\",\"chips\":[]},\"pick\":{}}",
    "ses_new crashed": "{\"session\":\"ses_new\",\"window\":\"crashed\",\"directory\":\"{clone}\",\"begun\":false,\"written\":{\"text\":\"a new one in the clone\",\"chips\":[]},\"pick\":{}}",
    "ses_plain crashed": "{\"session\":\"ses_plain\",\"window\":\"crashed\",\"directory\":\"{plain}\",\"begun\":true,\"known\":{\"name\":\"ses_plain\",\"folder\":\"{plain}\"},\"written\":{\"text\":\"for plain\",\"chips\":[]},\"pick\":{}}"
  }}
}"#;

struct Here;

impl opencode::Computer for Here {
    fn ask(&self, _: &str, _: &[&str], _: &str, _: &dyn Fn(&str) -> bool) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn recall(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn keep(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn checkout_of(&self, _: &str) -> Option<String> {
        None
    }
    fn started(&self, _: u32, _: &str) -> Option<types::Time> {
        None
    }
}

#[test]
fn only_what_worked_in_a_clone_is_mended() {
    let folder = crate::kept::tests::nowhere();
    let at = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    std::fs::create_dir_all(folder.join("plain/.git")).unwrap();
    std::fs::create_dir_all(folder.join("clone/.git")).unwrap();
    std::fs::create_dir_all(folder.join("clone/src")).unwrap();
    std::fs::create_dir_all(folder.join("plain/src")).unwrap();
    std::fs::create_dir_all(folder.join("tree")).unwrap();
    std::fs::write(folder.join("tree/.git"), "gitdir: elsewhere").unwrap();
    let mut app = app();
    app.agents = opencode::testing::opencode().0.on_computer(std::sync::Arc::new(Here));
    for (name, right) in [("clone", "clone"), ("clone/src", "clone/src"), ("tree", "plain"), ("plain/src", "plain")] {
        let mut draft = Draft::new("ses_old".into(), at(name));
        draft.begin();
        draft.know(Known { name: None, folder: at("plain") });
        app.text_box.state.insert(draft);
        app.mend_clones();
        assert_eq!(app.text_box.state.draft("ses_old").unwrap().known().unwrap().folder, at(right), "{name}");
        app.text_box.state.remove("ses_old");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_the_version_before_kept_goes_to_the_right_clone_and_nothing_is_lost() {
    for deleted in [false, true] {
        let folder = crate::kept::tests::nowhere();
        let [plain, clone] = ["plain", "clone"].map(|name| folder.join(name).to_str().unwrap().to_owned());
        [&plain, &clone].iter().for_each(|one| std::fs::create_dir_all(format!("{one}/.git")).unwrap());
        let before = BEFORE_CLONES.replace("{plain}", &plain).replace("{clone}", &clone);
        std::fs::write(folder.join("window.json"), before).unwrap();
        let (agents, _) = opencode::testing::opencode();
        let mut app = App::new(Launch {
            agents: agents.on_computer(std::sync::Arc::new(Here)),
            tracker: Box::new(tracker::Nowhere::default()),
            directory: plain.clone(),
            conversation: Conversation::New(ROOT.into()),
            start: false,
            by_chance: false,
            kept: Kept::read(folder.clone()).unwrap(),
        });
        app.attach(std::sync::Arc::new(|| {}));
        app.poll(0.0, &mut Tx::default());
        let there = |id: &str, directory: &str| {
            let place = json!({"directory": directory});
            parse_session(&json!({"id": id, "projectID": "p", "title": id, "location": place, "time": {"created": 1}}))
        };
        let project = json!({"id": "p", "canonical": &plain, "vcs": "git", "time": {}});
        hear(&mut app, Incoming::Projects(vec![parse_project(&project).unwrap()]));
        let mut all = vec![there("ses_plain", &plain), there("ses_clone", &clone)];
        // It may also have been deleted while no window was open.
        all.truncate(if deleted { 1 } else { 2 });
        hear(&mut app, Incoming::Sessions { sessions: all, epoch: 0 });
        if deleted {
            delete(&mut app, "ses_clone");
        } else {
            app.agents.hear_checkout("p", &clone, Some(&clone));
            listen(&mut app);
        }
        let written = |home: &str| {
            let ours = app.text_box.state.drafts().filter(|draft| app.home_of(draft) == home);
            let mut all: Vec<_> = ours.map(|draft| (draft.unarrived_text(), draft.directory.clone())).collect();
            all.retain(|(text, _)| !text.is_empty());
            all.sort();
            all
        };
        let words = |text: &str, folder: &str| (text.to_owned(), folder.to_owned());
        assert_eq!(written(&plain), [words("for plain", &plain)], "deleted: {deleted}");
        let ours = [words("a new one in the clone", &clone), words("for the clone", &clone)];
        assert_eq!(written(&clone), ours, "deleted: {deleted}");
        let order = app.store.projects.order();
        assert!(order.contains(&plain) && order.contains(&clone), "{order:?}");
        // What each looked like stays.
        assert_eq!(app.kept.part("projects").unwrap()["colors"], json!({ &plain: 6, &clone: 5 }));
        std::fs::remove_dir_all(folder).unwrap();
    }
}

#[test]
fn a_project_that_was_taken_off_the_list_comes_back_only_for_who_asks_for_it() {
    let begins = |by_chance: bool, team: bool| {
        let mut app = app();
        app.by_chance = by_chance;
        app.opened_by(team.then(|| crate::team::Team::gone("/nowhere".into())), None);
        let removed = serde_json::json!({ "removed": { "/work": 1, "/lamp": 1 }, "added": { "/new": 1 } });
        host::Host::keep(&mut app, ::projects::PART, removed);
        ::projects::poll(&mut app, &mut Tx::default());
        arrive(&mut app, vec![session("ses_a", None, "/lamp", 1)]);
        app
    };
    assert_eq!(begins(true, false).store.projects.order(), ["/new"], "what goes on in one doesn't bring it back");
    assert_eq!(begins(false, true).store.projects.order(), ["/new"], "the team names a folder that nobody asked for");
    // Also when it was never on the list.
    let mut installed = app();
    installed.opened_by(Some(crate::team::Team::gone("/nowhere".into())), None);
    arrive(&mut installed, vec![session("ses_a", None, "/lamp", 1)]);
    assert_eq!(installed.store.projects.order(), ["/lamp"]);
    knows(&mut installed, session("ses_b", None, "/work", 2));
    assert!(installed.store.projects.order().contains(&"/work".to_owned()), "somebody works on it");
    let mut app = begins(false, false);
    assert_eq!(app.store.projects.order(), ["/work", "/new"], "the window was started in it");
    ::projects::add_project(&mut app, "/lamp");
    let mut order = app.store.projects.order().to_vec();
    order.sort_unstable();
    assert_eq!(order, ["/lamp", "/new", "/work"]);
}

/// An agent or a terminal can start Git too, and then nobody is asked to start it.
#[test]
fn git_that_somebody_else_started_is_noticed() {
    use ::projects::{OnDisk, ProjectsHost as _};
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let home = folder.to_str().unwrap().to_owned();
    let (mut app, _) = asking_in(&home, false);
    let waker: rune::Waker = std::sync::Arc::new(|| {});
    app.projects.look_after_folders(&waker);
    arrive(&mut app, vec![session("ses_a", None, &home, 1)]);
    let until = |app: &mut App, clock: f64, git: bool| {
        for _ in 0..200 {
            app.poll(clock, &mut Tx::default());
            if app.folder_is(&home) == (OnDisk::There { git }) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("waited too long for the folder with Git {git}");
    };
    until(&mut app, 0.0, false);
    std::fs::create_dir(folder.join(".git")).unwrap();
    until(&mut app, 10.0, true);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Its folder was renamed, and the user showed where it is now.
#[test]
fn a_moved_project_leaves_nothing_in_the_old_folder() {
    use ::projects::ProjectsHost as _;
    // The window was started in it.
    let (mut app, asked) = asking_in("/old", false);
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![session("ses_a", None, "/old", 1)]);
    app.open("ses_a", &mut Tx::default());
    app.go(Place::New("/old".into()), &mut Tx::default());
    let new = app.here().to_owned();
    app.writing_mut().edit = TextEdit::new("not sent yet");
    let project = types::tracker::Project {
        name: "old".into(),
        directory: "/old".into(),
        state: types::tracker::ProjectState::Active,
    };
    let content = types::tracker::Content::Project(project.clone());
    let record = types::tracker::sample("project_1", types::tracker::Author::User, 1, content);
    told.borrow_mut().news.push(types::tracker::Update::All(vec![record]));
    (0..3).for_each(|_| _ = app.poll(0.0, &mut Tx::default()));
    told.borrow_mut().sent.clear();
    asked.take(&app.agents);

    app.folder_moved("/old", "/new", false);
    knows(&mut app, session("ses_a", None, "/new", 1));
    ::projects::add_project(&mut app, "/new");
    (0..3).for_each(|_| _ = app.poll(0.0, &mut Tx::default()));
    assert!(!app.store.projects.order().contains(&"/old".to_owned()), "{:?}", app.store.projects.order());
    assert_eq!(app.directory_of(&new), Some("/new"));
    // What isn't sent yet comes back from another project too.
    app.folder_moved("/new", "/garden", true);
    assert_eq!(app.directory_of(&new), Some("/garden"));
    app.folder_moved("/new", "/new", false);
    assert_eq!(app.directory_of(&new), Some("/new"));
    app.folder_moved("/new", "/garden", true);
    app.folder_moved("/new", "/further", false);
    assert_eq!(app.directory_of(&new), Some("/further"));
    app.folder_moved("/further", "/new", false);
    assert_eq!(app.directory_of("ses_a"), Some("/new"), "files that go with a message are named from there");
    // Tasks, reports and rules belong to the record, so it goes along, and there is no second one.
    let sent = std::mem::take(&mut told.borrow_mut().sent);
    let of_project = |change: &&types::tracker::Change| match change {
        types::tracker::Change::Save { content: types::tracker::Content::Project(one), .. } => one.directory != "/work",
        _ => false,
    };
    let sent: Vec<_> = sent.iter().filter(of_project).collect();
    let goes = types::tracker::Project { directory: "/new".into(), ..project };
    let types::tracker::Change::Save { id, content, .. } = sent[0] else { panic!("{sent:?}") };
    assert_eq!((&**id, content), ("project_1", &types::tracker::Content::Project(goes)));
    assert_eq!(sent.len(), 1, "{sent:?}");
}

/// The user opened the renamed folder first, and showed the project the way afterwards. Two records for one folder would hide
/// the tasks of one of them.
#[test]
fn a_project_that_moves_into_an_opened_folder_brings_its_record() {
    use ::projects::ProjectsHost as _;
    let (mut app, _) = asking_in("/a", false);
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    let record = |id: &str, directory: &str, revision| {
        let content = types::tracker::Content::Project(types::tracker::Project {
            name: "a".into(),
            directory: directory.into(),
            state: types::tracker::ProjectState::Active,
        });
        types::tracker::sample(id, types::tracker::Author::User, revision, content)
    };
    told.borrow_mut()
        .news
        .push(types::tracker::Update::All(vec![record("project_1", "/a", 1), record("project_2", "/b", 1)]));
    app.poll(0.0, &mut Tx::default());
    told.borrow_mut().sent.clear();
    app.folder_moved("/a", "/b", false);
    let sent = std::mem::take(&mut told.borrow_mut().sent);
    let removes = types::tracker::Change::Remove { id: "project_2".into(), revision: 1 };
    assert!(sent[0] == removes && sent.len() == 2, "{sent:?}");
    assert!(matches!(&sent[1], types::tracker::Change::Save { id, .. } if id == "project_1"));

    // One with a report isn't empty, and neither goes.
    let report = types::tracker::Report {
        project: "project_3".into(),
        now: "It is lit.".into(),
        waits: String::new(),
        next: String::new(),
    };
    let report = types::tracker::Content::Report(report);
    let report = types::tracker::sample("report_1", types::tracker::Author::User, 1, report);
    let all = vec![record("project_1", "/b", 1), record("project_3", "/c", 1), report];
    told.borrow_mut().news.push(types::tracker::Update::All(all));
    app.poll(0.0, &mut Tx::default());
    told.borrow_mut().sent.clear();
    app.folder_moved("/b", "/c", false);
    assert!(told.borrow().sent.is_empty(), "{:?}", told.borrow().sent);
}

/// The server can refuse to move one. Its old folder is a project again then, and needs a record for its tasks.
#[test]
fn a_folder_that_keeps_a_conversation_gets_a_record_again() {
    use ::projects::ProjectsHost as _;
    let (mut app, _) = asking_in("/a", false);
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![session("ses_a", None, "/a", 1)]);
    let record = |directory: &str| {
        let content = types::tracker::Content::Project(types::tracker::Project {
            name: "a".into(),
            directory: directory.into(),
            state: types::tracker::ProjectState::Active,
        });
        types::tracker::Update::All(vec![types::tracker::sample("project_1", types::tracker::Author::User, 1, content)])
    };
    told.borrow_mut().news.push(record("/a"));
    app.poll(0.0, &mut Tx::default());
    app.folder_moved("/a", "/b", false);
    told.borrow_mut().news.push(record("/b"));
    let made = |app: &mut App, at: f64| {
        told.borrow_mut().sent.clear();
        (0..2).for_each(|_| _ = app.poll(at, &mut Tx::default()));
        let is = |change: &types::tracker::Change| matches!(change, types::tracker::Change::Save { content: types::tracker::Content::Project(one), .. } if one.directory == "/a");
        told.borrow().sent.iter().any(is)
    };
    assert!(!made(&mut app, 1.0), "it may still be on its way");
    assert!(made(&mut app, 60.0));
}

/// What was saved for the first folder isn't in the way later, so only the second move would show it.
#[test]
fn a_project_that_moves_twice_keeps_its_one_record() {
    use ::projects::ProjectsHost as _;
    let (mut app, _) = asking_in("/a", false);
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![session("ses_a", None, "/a", 1)]);
    let record = |directory: &str, revision| {
        let content = types::tracker::Content::Project(types::tracker::Project {
            name: "a".into(),
            directory: directory.into(),
            state: types::tracker::ProjectState::Active,
        });
        types::tracker::sample("project_1", types::tracker::Author::User, revision, content)
    };
    let says = |app: &mut App, records| {
        told.borrow_mut().news.push(types::tracker::Update::All(records));
        (0..3).for_each(|_| _ = app.poll(0.0, &mut Tx::default()));
    };
    says(&mut app, vec![record("/a", 1)]);
    told.borrow_mut().sent.clear();
    for (at, [old, new]) in [["/a", "/b"], ["/b", "/c"], ["/c", "/d"]].into_iter().enumerate() {
        app.folder_moved(old, new, false);
        ::projects::add_project(&mut app, new);
        // The tracker is quicker than the server, so the conversation is in the old folder for a while.
        (0..3).for_each(|_| _ = app.poll(0.0, &mut Tx::default()));
        says(&mut app, vec![record(new, at as i64 + 2)]);
        knows(&mut app, session("ses_a", None, new, 1));
        (0..3).for_each(|_| _ = app.poll(0.0, &mut Tx::default()));
        let sent = std::mem::take(&mut told.borrow_mut().sent);
        let ids: Vec<&str> = sent
            .iter()
            .filter_map(|change| match change {
                types::tracker::Change::Save { id, content: types::tracker::Content::Project(one), .. }
                    if one.directory != "/work" =>
                {
                    Some(&**id)
                }
                _ => None,
            })
            .collect();
        assert_eq!(ids, ["project_1"], "{old} to {new}: {sent:?}");
    }
}

#[test]
fn the_tracker_hears_nothing_of_a_name_that_is_only_for_the_app() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_a", None, "/lamp", 1)]);
    let names = serde_json::json!({ "names": { "/lamp": "Lighthouse" } });
    host::Host::keep(&mut app, ::projects::PART, names);
    ::projects::poll(&mut app, &mut Tx::default());
    assert_eq!(app.store.projects.name("/lamp"), "Lighthouse");
    assert_eq!(app.store.projects.own_name("/lamp"), "lamp");
}

#[test]
fn a_chosen_picture_is_copied_and_there_in_the_next_window() {
    let mut app = app();
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let (file, words) = (folder.join("cat.svg"), folder.join("notes.png"));
    std::fs::write(&file, "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    std::fs::write(&words, "my notes").unwrap();
    use ::projects::ProjectsHost as _;
    app.take_picture("/lamp", Some(&words));
    assert!(app.problem.as_ref().is_some_and(|why| why.contains("only PNG, JPEG")), "{:?}", app.problem);
    assert!(::projects::chosen_pictures(&app).is_empty());
    app.take_picture("/lamp", Some(&file));
    assert_eq!(::projects::chosen_pictures(&app).len(), 1);
    std::fs::remove_dir_all(&folder).unwrap();
    app.problem = None;
    // As in the next window: it has only what was kept.
    *app.projects = Default::default();
    ::projects::poll(&mut app, &mut Tx::default());
    crate::parts::projects::poll(&mut app, &mut Tx::default());
    assert_eq!((::projects::chosen_pictures(&app).len(), &app.problem), (1, &None));
    app.take_picture("/lamp", None);
    assert!(::projects::chosen_pictures(&app).is_empty());
}

/// Somebody else changed the task just then. The window stops it again, so there is nothing to tell.
#[test]
fn a_stop_that_is_made_again_is_no_error() {
    use types::tracker::{Author, Change, Content, Project, ProjectState, Task, Update, sample};
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![session("ses_a", None, "/lamp", 1)]);
    let is = Project { name: "lamp".into(), directory: "/lamp".into(), state: ProjectState::Active };
    let task: Task =
        serde_json::from_value(json!({"project": "project_lamp", "goal": "Paint", "place": {"folder": "/lamp"},
        "check": "", "state": "working", "session": "ses_a", "position": 1.0}))
        .unwrap();
    let records = vec![
        sample("project_lamp", Author::User, 1, Content::Project(is)),
        sample("task_lamp", Author::User, 1, Content::Task(Box::new(task))),
    ];
    told.borrow_mut().news.push(Update::All(records));
    let shortcut = types::Shortcut {
        id: "command:report".into(),
        name: "report".into(),
        description: String::new(),
        kind: types::ShortcutKind::Command,
        from: types::ShortcutFrom::User,
    };
    let catalog = types::Catalog { shortcuts: vec![shortcut], ..Default::default() };
    app.store.apply(types::Update::Catalog { directory: "/lamp".into(), catalog: Ok(catalog) });
    app.go(Place::Home, &mut Tx::default());
    let size = (1300.0, 3000.0);
    let spec = rune::AppSpec {
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        poll: Some(|s: &mut App, now, tx: &mut Tx| s.poll(now, tx)),
        ..rune::AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
    };
    let mut drawn = spec.with_state(app).headless_runtime(size, rune::Env::new(true, 1.0));
    (0..120).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    host::click(&mut drawn, "stop-task_lamp");
    let nth = told.borrow().sent.len() as u64;
    assert!(matches!(told.borrow().sent.last(), Some(Change::Save { id, .. }) if id == "task_lamp"));
    told.borrow_mut()
        .news
        .push(Update::Refused { ticket: Ticket(nth), why: types::Refusal::Changed("It changed.".into()) });
    (0..5).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert_eq!(drawn.state.problem, None);
}

const THREAD: &str = "ses_thread";

/// The task that the Worker in [`THREAD`] has.
fn task_of_worker(state: types::tracker::TaskState, revision: u64) -> types::tracker::Record {
    use types::tracker::{Author, Content, Task, sample};
    let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
            "place": {"folder": "/work"}, "check": "", "state": state, "session": THREAD, "position": 1.0}))
    .unwrap();
    let record = sample("task_lamp", Author::User, 1, Content::Task(Box::new(task)));
    types::tracker::Record { revision, ..record }
}

/// The records of a project with that task, and the Worker's question about it.
fn worker_that_asks(state: types::tracker::TaskState) -> Vec<types::tracker::Record> {
    use types::tracker::{Author, Content, Event, Happened, Project, ProjectState, sample};
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let asks: Event = serde_json::from_value(
        json!({"project": "project_work", "task": "task_lamp", "who": {"agent": THREAD}, "at": 1,
        "what": Happened::Asked, "text": "Asked: red or blue?", "why": "Red or blue?"}),
    )
    .unwrap();
    let project = sample("project_work", Author::User, 1, Content::Project(is));
    let asks = sample("event_asks", Author::Agent(THREAD.into()), 2, Content::Event(asks));
    vec![project, task_of_worker(state, 1), asks]
}

fn in_window(app: App, size: (f32, f32)) -> rune::Runtime<App> {
    let spec = rune::AppSpec {
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        poll: Some(|s: &mut App, now, tx: &mut Tx| s.poll(now, tx)),
        ..rune::AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
    };
    spec.with_state(app).headless_runtime(size, rune::Env::new(true, 1.0))
}

/// While somebody types a key, its service goes, a request comes, and the conversation behind the page is
/// deleted. The rest of the key goes nowhere, and in no message. A button that goes there leaves Tab where it was.
#[test]
fn a_key_goes_nowhere_when_its_field_goes_and_tab_goes_on_there() {
    use types::accounts::{Account, From, Service, Told, Way, WayKind};
    let mut app = app();
    exists(&mut app);
    app.go(Place::Session(ROOT.into()), &mut Tx::default());
    let mut drawn = in_window(app, (1200.0, 900.0));
    drawn.on_key = Some(crate::on_key);
    let frames = |drawn: &mut rune::Runtime<App>, count: usize| (0..count).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let press = |drawn: &mut rune::Runtime<App>, key: rune::Key| {
        drawn.key(rune::KeyEvent { key: key.clone(), mods: rune::Mods::NONE });
        drawn.key_up(rune::KeyEvent { key, mods: rune::Mods::NONE });
        frames(drawn, 6);
    };
    let types = |drawn: &mut rune::Runtime<App>, words: &str| {
        words.chars().for_each(|letter| press(drawn, rune::Key::Text(letter.to_string())));
    };
    let keyboard = |drawn: &rune::Runtime<App>| {
        drawn.elements().into_iter().find(|one| one.focused && !one.exiting).map(|one| one.path.to_string())
    };
    let other = Account { id: "cred_0".into(), label: "Other".into(), from: From::Key, trouble: None };
    let own = Account { id: "cred_1".into(), label: "Own".into(), from: From::Key, trouble: None };
    let way = Way { id: None, kind: WayKind::Key, label: "API key".into(), asks: Vec::new() };
    let mut service =
        Service { id: "openai".into(), name: "OpenAI".into(), ways: vec![way], accounts: vec![other, own] };
    let changed = |drawn: &mut rune::Runtime<App>, all: Option<Vec<Service>>| {
        drawn.update(|s, _| s.agents.hear_event("credential.updated", &json!({})));
        frames(drawn, 6);
        drawn.update(|s, tx| {
            for ticket in (0..200).map(types::Ticket) {
                let update = match &all {
                    Some(all) => Update::Accounts { ticket, told: Told::Services(all.clone()) },
                    None => Update::Refused { ticket, why: types::Refusal::Failed("It is gone.".into()) },
                };
                s.hear(&update, tx);
            }
        });
        frames(drawn, 6);
    };
    drawn.update(|s, tx| s.go(Place::Accounts(None), tx));
    frames(&mut drawn, 60);
    changed(&mut drawn, Some(vec![service.clone()]));

    drawn.update(|_, tx| tx.focus("remove-cred_1", true));
    frames(&mut drawn, 6);
    press(&mut drawn, rune::Key::Enter);
    assert_eq!(keyboard(&drawn), None, "a question took its place");
    press(&mut drawn, rune::Key::Tab);
    let path = keyboard(&drawn).expect("the next button has it");
    assert!(path.contains("/about-cred_1/"), "not the button of another account: {path}");

    host::click(&mut drawn, "way-openai-0");
    frames(&mut drawn, 60);
    host::click(&mut drawn, "service-key");
    types(&mut drawn, "sk-");
    // Another window adds an account at a service that stands above this one, so the page has a row more.
    let on_key = |drawn: &rune::Runtime<App>| keyboard(drawn).is_some_and(|path| path.contains("/service-key"));
    assert!(on_key(&drawn));
    service.id = "anthropic".into();
    let more = service.clone();
    service.id = "openai".into();
    changed(&mut drawn, Some(vec![more, service.clone()]));
    assert!(on_key(&drawn), "{:?}", keyboard(&drawn));
    types(&mut drawn, "lamp");
    // A look that didn't work leaves everything as it is. Then the service is gone.
    changed(&mut drawn, None);
    assert!(on_key(&drawn), "{:?}", keyboard(&drawn));
    changed(&mut drawn, Some(Vec::new()));
    assert!(drawn.find("service-key").is_none());
    types(&mut drawn, "-oil");
    drawn.update(|s, _| {
        s.agents.hear_event("permission.asked", &approval(ROOT));
        s.agents.hear_event("session.deleted", &json!({"sessionID": ROOT}));
    });
    frames(&mut drawn, 6);
    types(&mut drawn, "-47");
    drawn.paste_content(rune::ClipboardContent::new("11"));
    press(&mut drawn, rune::Key::Enter);
    assert_eq!(drawn.state.page, Page::Accounts);
    let drafts = drawn.state.text_box.state.drafts();
    let words: Vec<&str> = drafts.map(|draft| &*draft.edit.text).filter(|text| !text.is_empty()).collect();
    assert_eq!(words, [""; 0]);

    // A key is saved with Enter, and its field goes with the answer. Tab stays on the page.
    changed(&mut drawn, Some(vec![service.clone()]));
    if drawn.find("service-key").is_none() {
        host::click(&mut drawn, "way-openai-0");
        frames(&mut drawn, 60);
    }
    types(&mut drawn, "sk-lamp");
    press(&mut drawn, rune::Key::Enter);
    let works = || types::accounts::Told::Key(types::accounts::KeyIs::Works);
    drawn.update(|s, tx| {
        for ticket in (0..200).map(types::Ticket) {
            s.hear(&Update::Accounts { ticket, told: works() }, tx);
        }
    });
    frames(&mut drawn, 60);
    changed(&mut drawn, Some(vec![service]));
    assert_eq!((drawn.find("service-key").is_none(), keyboard(&drawn)), (true, None));
    press(&mut drawn, rune::Key::Tab);
    let path = keyboard(&drawn).expect("something on the page has it");
    assert!(path.contains("/ways-into-openai/"), "{path}");
}

/// Somebody pastes a key before they clicked into its field, or types it: none of it may end up in a message, which the window keeps.
#[test]
fn a_key_never_lands_in_a_message_or_a_file() {
    use types::accounts::{Service, Told, Way, WayKind};
    const KEY: &str = "sk-lamp-oil-4711";
    let (mut app, _, folder) = on_setup();
    exists(&mut app);
    app.go(Place::Session(ROOT.into()), &mut Tx::default());
    let catalog = Update::Catalog { directory: "/work".into(), catalog: Ok(types::Catalog::default()) };
    app.store.apply(catalog.clone());
    app.hear(&catalog, &mut Tx::default());
    let mut drawn = in_window(app, (1200.0, 900.0));
    let frames = |drawn: &mut rune::Runtime<App>, count: usize| (0..count).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let types = |drawn: &mut rune::Runtime<App>| {
        drawn.paste_content(rune::ClipboardContent::new(KEY));
        for letter in KEY.chars() {
            drawn.key(rune::KeyEvent { key: rune::Key::Text(letter.to_string()), mods: rune::Mods::NONE });
        }
        drawn.frame(1.0 / 60.0);
    };
    frames(&mut drawn, 200);
    host::click(&mut drawn, &format!("connect-{ROOT}"));
    assert_eq!(drawn.state.page, Page::Accounts);
    types(&mut drawn);
    frames(&mut drawn, 60);
    types(&mut drawn);
    let way = Way { id: None, kind: WayKind::Key, label: "API key".into(), asks: Vec::new() };
    let service = Service { id: "openai".into(), name: "OpenAI".into(), ways: vec![way], accounts: Vec::new() };
    drawn.update(|s, tx| {
        // Whichever of them asked for it: the page takes no other answer.
        for ticket in (0..200).map(types::Ticket) {
            s.hear(&Update::Accounts { ticket, told: Told::Services(vec![service.clone()]) }, tx);
        }
    });
    frames(&mut drawn, 60);
    host::click(&mut drawn, "way-openai-0");
    // Right after the click, without one into the field.
    frames(&mut drawn, 3);
    types(&mut drawn);
    frames(&mut drawn, 120);
    assert!(drawn.state.drafts().iter().all(|draft| draft.words.is_none()), "{:?}", drawn.state.drafts());
    host::click(&mut drawn, "do-way");
    frames(&mut drawn, 120);
    drawn.update(|s, tx| s.go(Place::Session(ROOT.into()), tx));
    frames(&mut drawn, 120);
    drawn.update(|s, _| s.quit());
    drop(drawn);
    let mut files = vec![folder];
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
        } else {
            assert!(
                !String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains("lamp-oil"),
                "{}",
                path.display()
            );
        }
    }
}

/// They wrote their name for Git, left, and come back with the token ready. It must not stand in the field for the name, where
/// everybody can read it. Tab goes on on the page when a field goes.
#[test]
fn the_page_set_up_gives_nobody_the_keyboard_and_tab_stays_on_it() {
    let (mut app, _, _folder) = on_setup();
    exists(&mut app);
    let example: serde_json::Value = serde_json::from_str(include_str!("../../../../format/setup.json")).unwrap();
    let rows = || serde_json::from_value::<setup::Tell>(example["tells"]["rows"].clone()).unwrap();
    app.setting_up.instead = Some(json!(["/bin/cat"]).to_string());
    let mut drawn = in_window(app, (1200.0, 2000.0));
    drawn.on_key = Some(crate::on_key);
    let frames = |drawn: &mut rune::Runtime<App>| (0..9).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let press = |drawn: &mut rune::Runtime<App>, key: rune::Key| {
        drawn.key(rune::KeyEvent { key, mods: rune::Mods::NONE });
        frames(drawn);
    };
    drawn.update(|s, tx| s.go(Place::SetUp, tx));
    drawn.update(|s, _| setup::hear(s, rows()));
    frames(&mut drawn);
    host::click(&mut drawn, "setup-git-name");
    "Ada".chars().for_each(|letter| press(&mut drawn, rune::Key::Text(letter.to_string())));
    drawn.update(|s, tx| s.go(Place::Session(ROOT.into()), tx));
    frames(&mut drawn);
    drawn.update(|s, tx| s.go(Place::SetUp, tx));
    drawn.update(|s, _| setup::hear(s, rows()));
    frames(&mut drawn);
    "lamp-oil".chars().for_each(|letter| press(&mut drawn, rune::Key::Text(letter.to_string())));
    let words = host::words(&mut drawn);
    assert!(words.contains("Ada") && !words.contains("lamp-oil"), "{words}");

    host::click(&mut drawn, "setup-git-email");
    let mut there = example["tells"]["rows"].clone();
    there["rows"][1]["state"] = json!("there");
    drawn.update(|s, _| setup::hear(s, serde_json::from_value(there).unwrap()));
    frames(&mut drawn);
    assert!(drawn.find("setup-git-email").is_none());
    press(&mut drawn, rune::Key::Tab);
    let focused = drawn.elements().into_iter().find(|one| one.focused && !one.exiting).map(|one| one.path.to_string());
    let path = focused.expect("something on the page has it");
    assert!(path.contains("/setup-git/"), "{path}");
}

/// The page asks for the services again while they type the key, and the server refuses it. All they see are dots, so nobody would
/// notice that a letter is missing.
#[test]
fn a_key_has_no_hole_when_the_services_are_refused_meanwhile() {
    use types::accounts::{Ask, Service, Told, Way, WayKind};
    thread_local!(static REFUSES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    let (mut app, _, _folder) = on_setup();
    exists(&mut app);
    let mut drawn = in_window(app, (1200.0, 900.0));
    // As a window does it: the news first, then the keys, then the picture.
    drawn.poll = Some(|s: &mut App, now, tx: &mut Tx| {
        let refuses = REFUSES.take();
        for ticket in (0..200).filter(|_| refuses).map(types::Ticket) {
            s.hear(&Update::Refused { ticket, why: types::Refusal::Failed("The server refused it.".into()) }, tx);
        }
        App::poll(s, now, tx) || refuses
    });
    let frames = |drawn: &mut rune::Runtime<App>, count| (0..count).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let types = |drawn: &mut rune::Runtime<App>, letter: &str| {
        drawn.key(rune::KeyEvent { key: rune::Key::Text(letter.into()), mods: rune::Mods::NONE });
    };
    let way = Way { id: None, kind: WayKind::Key, label: "API key".into(), asks: Vec::new() };
    let service = Service { id: "openai".into(), name: "OpenAI".into(), ways: vec![way], accounts: Vec::new() };
    let answers = |drawn: &mut rune::Runtime<App>| {
        drawn.update(|s, tx| {
            for ticket in (0..200).map(types::Ticket) {
                s.hear(&Update::Accounts { ticket, told: Told::Services(vec![service.clone()]) }, tx);
            }
        });
        (0..9).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    let looks_again = |drawn: &mut rune::Runtime<App>| {
        drawn.update(|s, tx| s.hear(&Update::AccountsChanged, tx));
        (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    frames(&mut drawn, 9);
    drawn.update(|s, tx| s.go(Place::Accounts(None), tx));
    frames(&mut drawn, 9);
    answers(&mut drawn);
    host::click(&mut drawn, "way-openai-0");
    frames(&mut drawn, 9);
    types(&mut drawn, "a");
    frames(&mut drawn, 1);
    looks_again(&mut drawn);
    types(&mut drawn, "b");
    REFUSES.set(true);
    frames(&mut drawn, 9);
    assert!(host::words(&mut drawn).contains("The server refused it."));
    types(&mut drawn, "c");
    looks_again(&mut drawn);
    answers(&mut drawn);
    assert!(!host::words(&mut drawn).contains("may be outdated"));
    drawn.state.asked.clear();
    host::click(&mut drawn, "do-way");
    frames(&mut drawn, 3);
    let keys = drawn.state.asked.iter().filter_map(|(_, command)| match command {
        Command::Accounts(Ask::Save { key, .. }) => Some(key.reveal()),
        _ => None,
    });
    assert_eq!(keys.collect::<Vec<_>>(), ["abc"]);
}

/// Whoever has the key ready pastes or types it right after the click, and doesn't look first whether the field has the keyboard.
#[test]
fn a_key_that_is_typed_right_after_the_click_is_in_its_field() {
    use types::accounts::{Ask, Service, Told, Way, WayKind};
    const KEY: &str = "sk-lamp-oil-4711";
    let way = Way { id: None, kind: WayKind::Key, label: "API key".into(), asks: Vec::new() };
    let service = |id: &str| Service { id: id.into(), name: id.into(), ways: vec![way.clone()], accounts: Vec::new() };
    // They click on the service, or came for it. The key is typed, or pasted.
    for (clicks, pastes) in [(true, false), (true, true), (false, false), (false, true)] {
        let (mut app, _, _folder) = on_setup();
        exists(&mut app);
        let mut drawn = in_window(app, (1200.0, 900.0));
        let frames = |drawn: &mut rune::Runtime<App>, count| (0..count).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        frames(&mut drawn, 9);
        let service_first = (!clicks).then(|| "openai".to_owned());
        drawn.update(|s, tx| s.go(Place::Accounts(service_first), tx));
        frames(&mut drawn, 9);
        drawn.update(|s, tx| {
            for ticket in (0..200).map(types::Ticket) {
                s.hear(&Update::Accounts { ticket, told: Told::Services(vec![service("openai"), service("xai")]) }, tx);
            }
        });
        frames(&mut drawn, 9);
        if clicks {
            host::click(&mut drawn, "way-openai-0");
        }
        frames(&mut drawn, 9);
        if pastes {
            drawn.paste_content(rune::ClipboardContent::new(KEY));
        } else {
            for letter in KEY.chars() {
                drawn.key(rune::KeyEvent { key: rune::Key::Text(letter.to_string()), mods: rune::Mods::NONE });
            }
        }
        drawn.state.asked.clear();
        host::click(&mut drawn, "do-way");
        frames(&mut drawn, 3);
        let keys = drawn.state.asked.iter().filter_map(|(_, command)| match command {
            Command::Accounts(Ask::Save { key, .. }) => Some(key.reveal()),
            _ => None,
        });
        assert_eq!(keys.collect::<Vec<_>>(), [KEY], "after a click: {clicks}, pasted: {pastes}");
    }
}

/// The window hears news first, then it takes in what was typed, and draws after that. So a letter can come for a field that went
/// with the news.
#[test]
fn a_letter_for_a_covered_field_that_just_went_ends_nothing() {
    use types::accounts::{Goes, Service, SignIn, Told, Way, WayKind};
    #[derive(Clone, Copy, PartialEq)]
    enum Ends {
        Saved,
        Left,
        SignedIn,
    }
    for how in [Ends::Saved, Ends::Left, Ends::SignedIn] {
        let (mut app, _, _folder) = on_setup();
        exists(&mut app);
        let mut drawn = in_window(app, (1200.0, 900.0));
        let frames = |drawn: &mut rune::Runtime<App>, count| (0..count).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        let types = |drawn: &mut rune::Runtime<App>, key| drawn.key(rune::KeyEvent { key, mods: rune::Mods::NONE });
        let letter = || rune::Key::Text("k".into());
        // Whichever of them asked: the page takes no other answer.
        let hears = |s: &mut App, update: &dyn Fn(types::Ticket) -> Update| {
            (0..200).for_each(|ticket| s.hear(&update(types::Ticket(ticket)), &mut Tx::default()));
        };
        let is_browser = how == Ends::SignedIn;
        let kind = if is_browser { WayKind::Browser } else { WayKind::Key };
        let way = Way { id: is_browser.then(|| "page".into()), kind, label: "API key".into(), asks: Vec::new() };
        let service = Service { id: "openai".into(), name: "OpenAI".into(), ways: vec![way], accounts: Vec::new() };
        frames(&mut drawn, 9);
        drawn.update(|s, tx| s.go(Place::Accounts(None), tx));
        frames(&mut drawn, 9);
        drawn.update(|s, _| {
            hears(s, &|ticket| Update::Accounts { ticket, told: Told::Services(vec![service.clone()]) })
        });
        frames(&mut drawn, 9);
        host::click(&mut drawn, "way-openai-0");
        frames(&mut drawn, 9);
        if is_browser {
            host::click(&mut drawn, "do-way");
            let sign_in = SignIn {
                id: "con_1".into(),
                address: "https://example.org/".into(),
                says: "Words".into(),
                notice: None,
                needs_code: true,
                takes_address: false,
            };
            drawn.update(|s, _| hears(s, &|ticket| Update::Accounts { ticket, told: Told::SignIn(sign_in.clone()) }));
            frames(&mut drawn, 9);
            host::click(&mut drawn, "sign-in-code");
            // The page asks how it goes once in a second.
            frames(&mut drawn, 70);
        } else {
            host::click(&mut drawn, "service-key");
        }
        types(&mut drawn, letter());
        frames(&mut drawn, 1);
        match how {
            Ends::Saved => {
                types(&mut drawn, rune::Key::Enter);
                frames(&mut drawn, 2);
                hears(&mut drawn.state, &Update::Done);
            }
            Ends::Left => drawn.state.go(Place::Session(ROOT.into()), &mut Tx::default()),
            Ends::SignedIn => {
                hears(&mut drawn.state, &|ticket| Update::Accounts { ticket, told: Told::Goes(Goes::Done) })
            }
        }
        let clock = drawn.state.clock();
        App::poll(&mut drawn.state, clock, &mut Tx::default());
        types(&mut drawn, letter());
        frames(&mut drawn, 2);
    }
}

/// They looked for a service, left, and come back with the key ready. The page has to ask for the services again, and they begin
/// before they saw where the cursor is. A key must not stand in the field for the search, where everybody can read it.
#[test]
fn a_key_that_comes_too_early_is_not_in_the_search_for_a_service() {
    use types::accounts::{Service, Told, Way, WayKind};
    let (mut app, _, _folder) = on_setup();
    exists(&mut app);
    let mut drawn = in_window(app, (1200.0, 900.0));
    let frames = |drawn: &mut rune::Runtime<App>, count| (0..count).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let way = Way { id: None, kind: WayKind::Key, label: "API key".into(), asks: Vec::new() };
    let service = Service { id: "openai".into(), name: "OpenAI".into(), ways: vec![way], accounts: Vec::new() };
    let answers = |drawn: &mut rune::Runtime<App>, works: bool| {
        drawn.update(|s, tx| {
            for ticket in (0..200).map(types::Ticket) {
                let told = Told::Services(vec![service.clone()]);
                let why = types::Refusal::Failed("The server refused it.".into());
                let refused = Update::Refused { ticket, why };
                s.hear(&if works { Update::Accounts { ticket, told } } else { refused }, tx);
            }
        });
    };
    let goes = |drawn: &mut rune::Runtime<App>, place: Place| {
        drawn.update(|s, tx| s.go(place, tx));
        (0..9).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    frames(&mut drawn, 9);
    goes(&mut drawn, Place::Accounts(None));
    answers(&mut drawn, true);
    frames(&mut drawn, 9);
    host::click(&mut drawn, "find-service");
    frames(&mut drawn, 9);
    drawn.update(|s, tx| s.hear(&Update::AccountsChanged, tx));
    frames(&mut drawn, 3);
    answers(&mut drawn, false);
    frames(&mut drawn, 9);
    goes(&mut drawn, Place::Session(ROOT.into()));
    goes(&mut drawn, Place::Accounts(None));
    answers(&mut drawn, true);
    frames(&mut drawn, 9);
    for letter in "lamp-oil".chars() {
        drawn.key(rune::KeyEvent { key: rune::Key::Text(letter.to_string()), mods: rune::Mods::NONE });
    }
    frames(&mut drawn, 9);
    let words = host::words(&mut drawn);
    assert!(!words.contains("lamp-oil"), "{words}");
}

/// It is held back by an approval, which has the text box's place, or it stands above the text box. However long its goal is
/// and however low the window, its buttons are in sight, and so is what stands below it.
#[test]
fn a_worker_that_is_held_back_shows_its_card_beside_an_approval_and_above_the_text_box() {
    use types::tracker::{Asks, Content, TaskState, Update};
    /// The approval is this high at least where there is room for it.
    const WHOLE: f32 = 190.0;
    let sizes = [(1300.0, 900.0), (900.0, 600.0), (640.0, 600.0), (640.0, 500.0)];
    let all =
        [true, false].into_iter().flat_map(|waits| sizes.map(|size| [40, 650, 2000].map(|long| (waits, size, long))));
    // Here the card has to give way to the approval.
    let lowest = [380.0, 420.0, 460.0].map(|height| (true, (640.0, height), 2000));
    for (waits, size, long) in all.flatten().chain(lowest) {
        let case = format!("{waits} {size:?} {long}");
        let mut app = app();
        let (tracker, told) = Told::new();
        app.tracker = Box::new(tracker);
        arrive(&mut app, vec![session(ROOT, None, "/work", 1), session(THREAD, Some(ROOT), "/work", 2)]);
        let mut records = worker_that_asks(TaskState::NeedsUser);
        for record in &mut records {
            match &mut record.content {
                Content::Event(event) => event.asks = Some(Asks::GoOn),
                Content::Task(task) => task.goal = "lamp ".repeat(long / 5),
                _ => {}
            }
        }
        told.borrow_mut().news.push(Update::All(records));
        if waits {
            event(&mut app, "permission.asked", approval(THREAD));
        }
        app.go(Place::Session(THREAD.into()), &mut Tx::default());
        // Nobody answers at the server's address, which is heard at some moment. The message about it takes room as well.
        hears_of_no_server(&mut app);
        let mut drawn = in_window(app, size);
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        assert_eq!(host::words(&mut drawn).matches("Continue anyway? ").count(), 1, "{case}");
        let place = |key: &str| drawn.presented(key).unwrap_or_else(|| panic!("{key} isn't there: {case}")).0;
        let whole = |key: &str, high: f32| {
            let [_, y, _, h] = place(key);
            assert!(y >= 0.0 && h >= high && y + h <= size.1 + 0.5, "{key} from {y}, {h} high: {case}");
            (y, y + h)
        };
        let field = format!("text-box-{THREAD}");
        assert_eq!(drawn.find(&field).is_none(), waits, "{case}");
        let card = whole("waits-task_lamp", 40.0);
        let below = if waits { whole(&format!("waits-in-{THREAD}"), WHOLE) } else { whole(&field, 24.0) };
        assert!(card.1 <= below.0 + 0.5, "{card:?} {below:?}: {case}");
        // Until its end was in sight, the button that starts it has another key.
        let unread = drawn.presented("unread-task_lamp").is_some();
        assert_eq!(unread, size.1 < 700.0 && long > 40 || long == 2000, "{case}");
        // Wherever that is asked for, at least one line of it is there to scroll to its end.
        assert!(!unread || place("gives-task_lamp-1")[3] >= 16.0, "{case}");
        for button in [if unread { "unread-task_lamp" } else { "start-task_lamp" }, "stop-task_lamp"] {
            let (top, end) = whole(button, 20.0);
            assert!(card.0 <= top && end <= card.1, "{button}: {case}");
        }
        if !waits {
            let above = place(&format!("above-{THREAD}"));
            assert!(above[1] <= card.0 + 0.5, "the buttons aren't scrolled away: {above:?} {card:?} {case}");
        }
    }
}

/// In the first seconds the server's lists come in, the first one of the models can be empty, and what is wrong is said. None
/// of it may take the button away that a new user is about to click.
#[test]
fn nothing_that_is_heard_at_the_start_moves_or_takes_away_the_first_button() {
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![]);
    app.store.waits = types::Waits::Known;
    app.open_start(&mut Tx::default());
    _ = app.agents.send(types::Command::Catalog { directory: "/work".into() });
    // Nobody answers at the server's address, which is heard at some moment and would take the place of what is said here.
    hears_of_no_server(&mut app);
    let mut drawn = in_window(app, (1300.0, 900.0));
    let button = |drawn: &rune::Runtime<App>| {
        // The button, and the projects below the steps.
        ["first-conversation", "open-/work"].map(|key| drawn.presented(key).expect("it is there").0)
    };
    let catalog = |drawn: &mut rune::Runtime<App>, models: Vec<types::Model>| {
        let catalog = Ok(types::Catalog { models, ..types::Catalog::default() });
        let update = types::Update::Catalog { directory: "/work".into(), catalog };
        drawn.update(|s, tx| {
            s.store.apply(update.clone());
            s.hear(&update, tx);
        });
    };
    let frames = |drawn: &mut rune::Runtime<App>, seconds: usize| {
        (0..60 * seconds).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    frames(&mut drawn, 1);
    let place = button(&drawn);
    // Empty for a moment. The step to connect a provider has its place all the time.
    catalog(&mut drawn, Vec::new());
    frames(&mut drawn, 1);
    assert_eq!(button(&drawn), place);
    let connected = |drawn: &mut rune::Runtime<App>| {
        let said = host::words(drawn);
        assert!(said.contains("Connect an AI provider"), "{said}");
        said.contains("Connected")
    };
    assert!(!connected(&mut drawn));
    let model = types::Model { provider: "p".into(), id: "m".into(), name: "M".into(), ..Default::default() };
    catalog(&mut drawn, vec![model]);
    frames(&mut drawn, 3);
    assert!(connected(&mut drawn));
    assert_eq!(button(&drawn), place);
    // It stays empty.
    catalog(&mut drawn, Vec::new());
    frames(&mut drawn, 3);
    assert!(!connected(&mut drawn));
    assert_eq!(button(&drawn), place);
    // The tracker is away for longer than a moment.
    told.borrow_mut().news.push(types::tracker::Update::Offline("Nobody answers.".into()));
    frames(&mut drawn, 4);
    assert!(host::words(&mut drawn).contains("don't work right now"), "{}", host::words(&mut drawn));
    assert_eq!(button(&drawn), place);
    let [[x, y, w, h], _] = place;
    drawn.pointer_down(x + w / 2.0, y + h / 2.0);
    drawn.frame(1.0 / 60.0);
    assert_eq!(drawn.state.page, Page::Talk, "it does something at once");
}

/// The thread's chat can stand on the display, beside the conversation that it belongs to.
#[test]
fn the_card_of_a_worker_stands_in_its_chat_on_the_display_too() {
    use types::tracker::{Asks, Content, TaskState, Update};
    for waits in [true, false] {
        let mut app = app();
        let (tracker, told) = Told::new();
        app.tracker = Box::new(tracker);
        arrive(&mut app, vec![session(ROOT, None, "/work", 1), session(THREAD, Some(ROOT), "/work", 2)]);
        let mut records = worker_that_asks(TaskState::NeedsUser);
        for record in &mut records {
            if let Content::Event(event) = &mut record.content {
                event.asks = Some(Asks::GoOn);
            }
        }
        told.borrow_mut().news.push(Update::All(records));
        app.go(Place::Session(ROOT.into()), &mut Tx::default());
        let tab = json!({"id": "1", "item": {"kind": "chat", "session": THREAD}, "by": "user", "shown": 1});
        let sides = json!([{"open": "1", "tabs": [tab]}]);
        let canvas = json!({"revision": 1, "next": 2, "sides": sides, "front": 0, "ratio": 0.5});
        event(&mut app, CHANGED, json!({"session": ROOT, "canvas": canvas}));
        if waits {
            event(&mut app, "permission.asked", approval(THREAD));
        }
        let mut drawn = in_window(app, (1300.0, 900.0));
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        assert_eq!(drawn.state.chats(), [ROOT, THREAD]);
        assert_eq!(host::words(&mut drawn).matches("Continue anyway? ").count(), 1, "{waits}");
        let place = |key: &str| drawn.presented(key).unwrap_or_else(|| panic!("{key} isn't there: {waits}")).0;
        let ([left, _, width, _], [card, ..]) = (place("chat"), place("waits-task_lamp"));
        assert!(card >= left + width, "it stands on the display: {card} {left} {width}");
        assert_eq!(drawn.find(&format!("text-box-{THREAD}")).is_none(), waits);
    }
}

/// The Worker still works, or an approval waits, so its thread has no text box. From top to bottom: the card, the note about
/// what the user wrote about it, and the approval or the bar.
#[test]
fn the_card_of_a_worker_and_the_note_about_waiting_comments_stand_in_order() {
    use types::tracker::{Asks, Content, TaskState, Update};
    for waits in [true, false] {
        let mut app = app();
        let (tracker, told) = Told::new();
        app.tracker = Box::new(tracker);
        arrive(&mut app, vec![session(ROOT, None, "/work", 1), session(THREAD, Some(ROOT), "/work", 2)]);
        let mut records = worker_that_asks(TaskState::NeedsUser);
        for record in &mut records {
            if let Content::Event(event) = &mut record.content {
                event.asks = Some(Asks::GoOn);
            }
        }
        told.borrow_mut().news.push(Update::All(records));
        event(&mut app, "session.execution.started", json!({"sessionID": THREAD}));
        if waits {
            event(&mut app, "permission.asked", approval(THREAD));
        }
        app.go(Place::Session(ROOT.into()), &mut Tx::default());
        app.go(Place::Session(THREAD.into()), &mut Tx::default());
        let comment = host::Insert::Comment { path: "lamp.txt".into(), lines: (3, 3), text: "Brighter.".into() };
        app.insert(THREAD, comment, &mut Tx::default());
        let mut drawn = in_window(app, (1300.0, 900.0));
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        assert!(drawn.find(&format!("text-box-{THREAD}")).is_none(), "{waits}");
        let place = |key: &str| drawn.presented(key).unwrap_or_else(|| panic!("{key} isn't there: {waits}")).0;
        let below = if waits { format!("waits-in-{THREAD}") } else { "to-coordinator".to_owned() };
        let all = ["waits-task_lamp", "notes", &below].map(place);
        for pair in all.windows(2) {
            assert!(pair[0][1] + pair[0][3] <= pair[1][1] + 0.5, "{all:?} {waits}");
        }
        // The bar leads to the same conversation.
        assert_eq!(drawn.find("to-notes").is_some(), waits);
    }
}

/// A window that gets too narrow for both shows the side that the user types in, and they can go on there.
#[test]
fn what_is_typed_while_the_window_gets_narrow_goes_where_the_cursor_was() {
    let write = |drawn: &mut rune::Runtime<App>, words: &str| {
        drawn.key(rune::KeyEvent { key: rune::Key::Text(words.into()), mods: rune::Mods::NONE });
    };
    let values = |drawn: &mut rune::Runtime<App>| -> Vec<String> {
        let tree = drawn.accessibility_tree();
        tree.nodes.iter().filter_map(|(_, node)| node.value().map(str::to_owned)).collect()
    };
    let after = |key: &str| {
        let mut app = app();
        exists(&mut app);
        app.page = Page::Talk;
        // Nothing is open on it, so it offers what can be.
        let canvas = json!({"revision": 1, "next": 1, "sides": [], "front": 0, "ratio": 0.5});
        event(&mut app, CHANGED, json!({"session": ROOT, "canvas": canvas}));
        let mut drawn = in_window(app, (1300.0, 800.0));
        let frames = |drawn: &mut rune::Runtime<App>| (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        frames(&mut drawn);
        host::click(&mut drawn, "show-display");
        frames(&mut drawn);
        host::click(&mut drawn, key);
        write(&mut drawn, "one");
        frames(&mut drawn);
        for width in [700.0, 1300.0, 480.0] {
            drawn.set_viewport((width, 800.0), 1.0);
            frames(&mut drawn);
            write(&mut drawn, "two");
            frames(&mut drawn);
        }
        (values(&mut drawn).contains(&"onetwotwotwo".to_owned()), drawn.state.writing().edit.text.to_string())
    };
    assert_eq!(after("display-address"), (true, String::new()));
    assert_eq!(after("prompt"), (true, "onetwotwotwo".into()));
}

/// What isn't a text field of ours, such as a web page, a terminal or a table, has the keyboard only as long as Rune takes
/// it for the same element. Without it, a space pressed a button of the strip.
#[test]
fn whatever_has_the_keyboard_keeps_it_when_the_window_changes_its_width() {
    for key in ["open-files", "open-changes", "prompt"] {
        let mut app = app();
        exists(&mut app);
        app.page = Page::Talk;
        let canvas = json!({"revision": 1, "next": 1, "sides": [], "front": 0, "ratio": 0.5});
        event(&mut app, CHANGED, json!({"session": ROOT, "canvas": canvas}));
        let mut drawn = in_window(app, (1300.0, 800.0));
        let frames = |drawn: &mut rune::Runtime<App>| (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        frames(&mut drawn);
        host::click(&mut drawn, "show-display");
        frames(&mut drawn);
        drawn.update(|_, tx| tx.focus(key, false));
        frames(&mut drawn);
        for width in [1300.0, 700.0, 1300.0, 480.0, 1000.0] {
            drawn.set_viewport((width, 800.0), 1.0);
            frames(&mut drawn);
            let mut has = false;
            drawn.update(|_, tx| has = tx.focus_within(key));
            assert!(has, "{key} at {width}");
        }
    }
}

/// The button that leads there goes with its side, and a space would press a button of the strip then.
#[test]
fn whoever_goes_back_to_the_chat_writes_there() {
    let mut app = app();
    exists(&mut app);
    app.page = Page::Talk;
    let mut drawn = in_window(app, (700.0, 800.0));
    let frames = |drawn: &mut rune::Runtime<App>| (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let space = |drawn: &mut rune::Runtime<App>| {
        drawn.key(rune::KeyEvent { key: rune::Key::Text(" ".into()), mods: rune::Mods::NONE });
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    frames(&mut drawn);
    host::click(&mut drawn, "show-display");
    frames(&mut drawn);
    let mut has = false;
    drawn.update(|_, tx| has = tx.focus_within("show-chat"));
    assert!(has, "the way back has it, and no button of the strip");
    host::click(&mut drawn, "show-chat");
    frames(&mut drawn);
    space(&mut drawn);
    assert_eq!((drawn.state.page, &*drawn.state.writing().edit.text), (Page::Talk, " "));
}

/// Whatever stands above the text box scrolls, so that it stays in sight.
#[test]
fn the_text_box_stays_in_sight_in_a_low_window() {
    // So narrow that the words take many lines. The list of conversations is folded.
    let [low, high, higher] = [420.0, 900.0, 1800.0].map(|height| above_the_text_box((390.0, height)));
    assert!(low < high && high == higher, "it scrolls only where it has to: {low} {high} {higher}");
}

/// Waits until the window heard that nobody can say what there is in the folder.
fn hears_of_no_server(app: &mut App) {
    let until = Instant::now() + Duration::from_secs(20);
    while app.store.catalog("/work").is_none() {
        assert!(Instant::now() < until, "nobody read what the server can do there");
        std::thread::sleep(Duration::from_millis(10));
        app.poll(0.0, &mut Tx::default());
    }
}

/// How much room there is above the text box of a Worker that asks, for all that can stand there.
fn above_the_text_box(size: (f32, f32)) -> f32 {
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![session(ROOT, None, "/work", 1), session(THREAD, Some(ROOT), "/work", 2)]);
    told.borrow_mut().news.push(types::tracker::Update::All(worker_that_asks(types::tracker::TaskState::NeedsUser)));
    app.go(Place::Session(THREAD.into()), &mut Tx::default());
    // Nobody answers at the server's address, which is heard at some moment and would take the place of what is said here.
    hears_of_no_server(&mut app);
    // No provider is connected, and three messages came back.
    let catalog = types::Update::Catalog { directory: "/work".into(), catalog: Ok(types::Catalog::default()) };
    let back = [("msg_1", "One"), ("msg_2", "Two"), ("msg_3", "Three")].map(|(id, text)| {
        let (session, message, text) = (THREAD.to_owned(), id.to_owned(), text.to_owned());
        let why = types::Refusal::Failed("The server is busy.".into());
        types::Update::NotSent { session, message, text, files: Vec::new(), why }
    });
    for update in [catalog].into_iter().chain(back) {
        app.store.apply(update.clone());
        app.hear(&update, &mut Tx::default());
    }
    let mut drawn = in_window(app, size);
    (0..180).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let place = |key: &str| drawn.presented(key).unwrap_or_else(|| panic!("{key} isn't there")).0;
    place(&format!("no-provider-{THREAD}"));
    place(&format!("unsent-panel-{THREAD}"));
    let ([_, question, _, high], [_, top, _, height]) = (place("asked-here"), place(&format!("text-box-{THREAD}")));
    assert!(top > 0.0 && top + height <= size.1, "{top} {height}");
    assert!(question + high <= top, "the question is nearest to it: {question} {high} {top}");
    place(&format!("above-{THREAD}"))[3]
}

/// A thread gets its work from its coordinator, and has no text box. It gets one when its Worker asked the user something,
/// for as long as the task waits for the answer.
#[test]
fn a_thread_has_a_text_box_while_its_task_waits_for_the_user() {
    use types::tracker::{TaskState, Update};
    /// Hears nothing, and says that somebody told it to stop.
    struct Ears(std::rc::Rc<std::cell::Cell<bool>>);
    impl text_box::dictation::Ears for Ears {
        fn listen(&mut self, _: Option<text_box::dictation::First>, _: types::Waker) {}
        fn finish(&mut self) {
            self.0.set(true);
        }
        fn discard(&mut self) {}
        fn heard(&mut self) -> Vec<text_box::dictation::Heard> {
            self.0.get().then(|| text_box::dictation::Heard::All(String::new())).into_iter().collect()
        }
    }
    let ended = std::rc::Rc::default();
    let mut app = app();
    app.text_box.state = text_box::State::with_ears(Box::new(Ears(std::rc::Rc::clone(&ended))));
    app.text_box.state.insert(Draft::new(ROOT.into(), "/work".into()));
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![session(ROOT, None, "/work", 1), session(THREAD, Some(ROOT), "/work", 2)]);
    told.borrow_mut().news.push(Update::All(worker_that_asks(TaskState::Working)));
    app.go(Place::Session(THREAD.into()), &mut Tx::default());
    let mut drawn = in_window(app, (1300.0, 900.0));
    let settle = |drawn: &mut rune::Runtime<App>| (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let field = format!("text-box-{THREAD}/prompt");
    settle(&mut drawn);
    assert!(drawn.find("thread-bar").is_some() && drawn.find(&field).is_none());
    let coordinator = drawn.state.name(drawn.state.store.root(THREAD));
    assert!(host::words(&mut drawn).contains(&format!("Write to #{coordinator} instead.")));

    // It takes the keyboard from nobody.
    told.borrow_mut().news.push(Update::Record(Box::new(task_of_worker(TaskState::NeedsUser, 2))));
    settle(&mut drawn);
    assert!(drawn.find("thread-bar").is_none() && drawn.find(&field).is_some());
    assert!(!drawn.state.writing().edit.focused);
    // Nothing about the Worker is picked here, and the answer is written.
    let others = ["agent", "model", "effort", "permissions", "talk"];
    let place = |key: &str| drawn.presented(key).expect("it is there").0;
    let (question, below) = (place("asked-here"), place(&format!("text-box-{THREAD}")));
    assert!((0.0..20.0).contains(&(below[1] - question[1] - question[3])), "right above it: {question:?} {below:?}");
    assert_eq!(others.map(|other| drawn.find(&format!("{other}-{THREAD}"))), [None; 5]);
    let said = host::words(&mut drawn);
    assert!(said.contains("Red or blue?") && said.contains("Paint the lamp"), "{said}");

    let works = |drawn: &mut rune::Runtime<App>, what: &str| {
        let what = format!("session.execution.{what}");
        drawn.update(|s, _| event(s, &what, json!({"sessionID": THREAD})));
    };
    // Its Coordinator was faster. Without the text box nobody could turn the microphone off.
    drawn.update(|s, _| text_box::dictation::toggle(s, THREAD));
    let turn = |drawn: &mut rune::Runtime<App>, works: bool| {
        drawn.update(|s, _| s.store.apply(types::Update::Works { session: THREAD.into(), works }));
        settle(drawn);
    };
    turn(&mut drawn, true);
    assert!(drawn.find(&field).is_none() && ended.get());
    turn(&mut drawn, false);

    // The answer goes out as an ordinary message, whatever was picked. What is written after it stays.
    host::click(&mut drawn, &field);
    drawn.update(|s, _| {
        s.writing_mut().pick.permissions = Some(types::agents::PermissionMode::FullAccess);
        s.writing_mut().edit.insert("Red.");
    });
    drawn.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE });
    settle(&mut drawn);
    drawn.update(|s, _| s.writing_mut().edit.insert("Dark red."));
    works(&mut drawn, "started");
    settle(&mut drawn);
    assert!(drawn.find("thread-bar").is_some() && drawn.find(&field).is_none());
    assert!(!drawn.state.writing().edit.focused);
    assert_eq!(drawn.state.writing().edit.text, "Dark red.");
    // It can be read whole, copied and thrown away there, also when the thread never asks again.
    let said = host::words(&mut drawn);
    assert!(said.contains("What you wrote here") && said.contains("Dark red."), "{said}");
    host::click(&mut drawn, &format!("copy-{THREAD}-own"));
    assert_eq!(drawn.take_copy_request().expect("it was copied").to_string(), "Dark red.");
    host::click(&mut drawn, &format!("discard-{THREAD}-own"));
    settle(&mut drawn);
    assert!(drawn.state.writing().box_is_empty() && host::words(&mut drawn).contains("Discarded"));
    host::click(&mut drawn, &format!("undo-{THREAD}-0"));
    settle(&mut drawn);
    let kept = |drawn: &rune::Runtime<App>| drawn.state.writing().unarrived_text().contains("Dark red.");
    assert!(kept(&drawn) && host::words(&mut drawn).contains("You didn't send this."));
    host::click(&mut drawn, &format!("discard-{THREAD}-0"));
    (0..15).for_each(|_| settle(&mut drawn));
    assert!(!kept(&drawn) && !host::words(&mut drawn).contains("What you wrote here"));
    drawn.update(|s, _| s.writing_mut().edit.insert("Dark red."));
    drawn.update(|s, tx| {
        assert!(!text_box_part::key(s, &rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE }, tx))
    });

    // It is deleted while nobody can write there. What they wrote isn't.
    drawn.update(|s, _| delete(s, THREAD));
    assert_eq!(drawn.state.writing().edit.text, "Dark red.");
    assert!(drawn.state.writes());
}

/// The note can be answered, so it is the one that stays. Without it the question must not get lost.
#[test]
fn agents_that_were_held_back_stand_above_the_page_only_without_their_note() {
    let mut app = app();
    let words = "Two agents set each other to work 20 times within an hour.";
    app.projects.delivery.has(&[(delivery::windows::About::Held, words)]);
    assert_eq!(app.trouble().len(), 1);
    let stop = ::projects::Choice { id: "stop".into(), label: "Stop".into() };
    let note = ::projects::Note {
        key: "talk".into(),
        title: "Agents write to each other a lot".into(),
        words: words.into(),
        mark: look::Mark::Waits,
        opens: Place::Home,
        choices: vec![stop],
    };
    // News without buttons can't be answered.
    ::projects::show_note(&mut app, ::projects::Note { choices: Vec::new(), ..note.clone() });
    assert_eq!(app.trouble().len(), 1);
    ::projects::show_note(&mut app, note);
    assert!(app.trouble().is_empty(), "{:?}", app.trouble());
    ::projects::take_back_note(&mut app, "talk");
    assert_eq!(app.trouble().len(), 1);
}

#[test]
fn without_the_program_that_delivers_the_window_says_that_nothing_reaches_the_agents() {
    let folder = crate::kept::tests::nowhere();
    let mut app = app();
    let (woke, wakes) = std::sync::mpsc::channel();
    app.projects.delivery.connect(folder, Duration::from_millis(20), std::sync::Arc::new(move || _ = woke.send(())));
    let missing = |app: &App| crate::missing::missing(app);
    while missing(&app).is_none() {
        wakes.recv_timeout(Duration::from_secs(10)).expect("it is told");
        app.poll(0.0, &mut Tx::default());
    }
    let said = missing(&app).unwrap();
    assert!(said.says.contains("don't reach the agents") && said.says.contains("from its icon"), "{said:?}");
    assert!(said.why.contains("to the agents isn't running"), "{said:?}");
    assert!(app.trouble().is_empty() && app.chat_trouble().is_empty(), "it is said once");
}

#[test]
fn the_program_that_delivers_hears_what_is_on_screen_and_what_was_chosen() {
    use delivery::notices::{Choice, Kind, Notice, Opens};
    use delivery::windows::{About, News, Problem, Said, Starter, Told, Windows as _, listen as program};
    let long = std::time::Duration::from_secs(10);
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let (news, heard) = std::sync::mpsc::channel();
    let mut there = program(&folder, Starter::Program, move |what| _ = news.send(what), |why| panic!("{why}")).unwrap();
    let mut app = app();
    exists(&mut app);
    knows(&mut app, session("ses_thread", Some(ROOT), "/work", 2));
    let (woke, wakes) = std::sync::mpsc::channel();
    app.projects.delivery.connect(
        folder.clone(),
        Duration::from_secs(60),
        std::sync::Arc::new(move || _ = woke.send(())),
    );
    // Until it said something that fits, or it takes too long.
    let said = |app: &mut App, wanted: Said| {
        app.poll(0.0, &mut Tx::default());
        loop {
            if let News::Said(_, said) = heard.recv_timeout(long).expect("it says it")
                && said == wanted
            {
                return;
            }
        }
    };
    let looks = |shows: &[&str]| Said::Window { focused: true, shows: shows.iter().map(|one| (*one).into()).collect() };
    said(&mut app, looks(&[ROOT]));
    // The request of its thread stands in the conversation, so nobody has to be told of it.
    event(&mut app, "permission.asked", approval("ses_thread"));
    said(&mut app, looks(&[ROOT, "ses_thread"]));
    app.go(Place::Home, &mut Tx::default());
    said(&mut app, looks(&[]));

    let [title, text, text_when_locked] = ["Too many letters", "Two agents", ""].map(str::to_owned);
    let choices = vec![Choice { id: "stop".into(), label: "Stop".into() }];
    let (key, kind, opens) = ("talk".to_owned(), Kind::Question, Opens::Session(ROOT.into()));
    let notice = Notice { key, kind, title, text, text_when_locked, opens, session: None, home: None, choices };
    let mut told = |app: &mut App, what: Told, until: &dyn Fn(&App) -> bool| {
        there.tell(1, &what);
        while !until(app) {
            wakes.recv_timeout(long).expect("it is told");
            app.poll(0.0, &mut Tx::default());
        }
    };
    let asks = |app: &App| ::projects::questions(app);
    told(&mut app, Told::Note(notice), &|app| asks(app) == 1);
    // It was there for a moment.
    app.poll(1.0, &mut Tx::default());
    ::projects::choose(&mut app, "talk", "stop");
    said(&mut app, Said::Chose { key: "talk".into(), choice: "stop".into() });
    told(&mut app, Told::NoteGone("talk".into()), &|app| asks(app) == 0);
    told(
        &mut app,
        Told::Wrong(vec![Problem { about: About::Tracker, words: "The tracker stopped.".into() }]),
        &|app| !app.trouble().is_empty(),
    );
    assert!(app.trouble()[0].ends_with("the agents. The tracker stopped."), "{:?}", app.trouble());
    let opens = Told::Open { opens: Opens::Session(ROOT.into()), token: None };
    told(&mut app, opens, &|app| app.page == Page::Talk);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn every_project_gets_its_record_in_the_tracker_once() {
    use types::tracker::{Change, Content, Project, ProjectState, Update};
    let named = |name: &str, directory: &str| {
        let (name, directory) = (name.to_owned(), directory.to_owned());
        Content::Project(Project { name, directory, state: ProjectState::Active })
    };
    let record = |id: &str, content| types::tracker::Record {
        revision: 4,
        ..types::tracker::sample(id, types::tracker::Author::User, 1, content)
    };
    let known = |id: &str, name: &str, directory: &str| {
        parse_project(&json!({"id": id, "name": name, "canonical": directory, "vcs": "git", "time": {}})).unwrap()
    };
    let window = || {
        let mut app = app();
        let (tracker, told) = Told::new();
        app.tracker = Box::new(tracker);
        arrive(
            &mut app,
            vec![session("ses_a", None, "/a", 1), session("ses_b", None, "/b", 2), session("ses_c", None, "/c", 3)],
        );
        hear(&mut app, Incoming::Projects(vec![known("p_a", "Alpha", "/a"), known("p_b", "Beta", "/b")]));
        (app, told)
    };
    let (mut app, told) = window();
    let polls = |app: &mut App| (0..3).for_each(|_| _ = app.poll(0.0, &mut Tx::default()));
    polls(&mut app);
    assert!(told.borrow().sent.is_empty(), "nobody knows yet what the tracker has");
    // Beta has one already, with another id and an older name. The harness has no name for the folder of Sea.
    let sea = record("project_sea", named("Sea", "/c"));
    told.borrow_mut().news.push(Update::All(vec![record("project_older", named("Bee", "/b")), sea.clone()]));
    polls(&mut app);
    let sent = std::mem::take(&mut told.borrow_mut().sent);
    let of = |directory: &str| {
        let fits = |change: &&Change| matches!(change, Change::Save { content: Content::Project(project), .. } if project.directory == directory);
        sent.iter().filter(fits).cloned().collect::<Vec<_>>()
    };
    let beta = Change::Save { id: "project_older".into(), content: named("Beta", "/b"), revision: 4 };
    assert_eq!(of("/b"), [beta], "only its name changes");
    assert_eq!(of("/c"), [], "a folder's last part is no better name");
    let [Change::Save { id, content, revision: 0 }] = &of("/a")[..] else { panic!("{sent:?}") };
    assert!(id.starts_with("project_") && id.len() == 24 && *content == named("Alpha", "/a"), "{id}");
    // Another window makes the same.
    let (mut other, heard) = window();
    heard.borrow_mut().news.push(Update::All(Vec::new()));
    polls(&mut other);
    assert!(heard.borrow().sent.iter().any(|change| matches!(change, Change::Save { id: same, .. } if same == id)));
    // Once it is there, nothing is saved again, also after the connection was lost.
    let all = vec![record(id, named("Alpha", "/a")), record("project_older", named("Beta", "/b")), sea];
    for news in [Update::Offline("gone".into()), Update::All(all)] {
        told.borrow_mut().news.push(news);
        polls(&mut app);
    }
    let again = told.borrow().sent.iter().filter(|change| matches!(change, Change::Save { .. })).count();
    assert_eq!(again, 0);
    // A name that comes back is saved again.
    for (revision, name) in [(5, "Other"), (6, "Alpha")] {
        hear(&mut app, Incoming::Projects(vec![known("p_a", name, "/a"), known("p_b", "Beta", "/b")]));
        polls(&mut app);
        let sent = std::mem::take(&mut told.borrow_mut().sent);
        assert_eq!(sent, [Change::Save { id: id.clone(), content: named(name, "/a"), revision: revision - 1 }]);
        let saved = types::tracker::Record { revision, ..record(id, named(name, "/a")) };
        told.borrow_mut().news.push(Update::Record(Box::new(saved)));
        polls(&mut app);
    }
}

/// The tracker is often quicker than the list of conversations, and says nothing more after that.
#[test]
fn a_coordinator_that_is_heard_of_late_can_be_asked_for_a_report() {
    use types::tracker::{Author, Content, Project, ProjectState, Update, sample};
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    let is = Project { name: "Second".into(), directory: "/second".into(), state: ProjectState::Active };
    told.borrow_mut().news.push(Update::All(vec![sample("project_second", Author::User, 1, Content::Project(is))]));
    (0..3).for_each(|_| _ = app.poll(0.0, &mut Tx::default()));
    let coordinator = parse_session(&json!({
        "id": "ses_second", "title": "second", "agent": "coordinator", "projectID": "global",
        "location": {"directory": "/second"}, "time": {"created": 1, "updated": 1},
    }));
    arrive(&mut app, vec![coordinator]);
    let until = Instant::now() + Duration::from_secs(20);
    while app.store.catalog("/second").is_none() {
        assert!(Instant::now() < until, "nobody read what the server can do there");
        app.poll(0.0, &mut Tx::default());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Every window would try to make it, and an error each time helps nobody.
#[test]
fn a_project_whose_record_was_removed_is_no_error() {
    use types::tracker::{Change, Update};
    let refused = |why: types::Refusal| {
        let mut app = app();
        let (tracker, told) = Told::new();
        app.tracker = Box::new(tracker);
        arrive(&mut app, vec![session("ses_a", None, "/lamp", 1)]);
        told.borrow_mut().news.push(Update::All(Vec::new()));
        app.poll(0.0, &mut Tx::default());
        let lamp = |change: &Change| matches!(change, Change::Save { content: types::tracker::Content::Project(project), .. } if project.directory == "/lamp");
        let nth = told.borrow().sent.iter().position(lamp).unwrap() as u64 + 1;
        told.borrow_mut().news.push(Update::Refused { ticket: Ticket(nth), why });
        app.poll(0.0, &mut Tx::default());
        (app.problem.is_some(), ::projects::without_record(&app))
    };
    let (error, home) = refused(types::Refusal::Changed("There was a record, and it was removed.".into()));
    assert!(!error && home.is_some_and(|words| words.ends_with(": lamp.")));
    assert_eq!(refused(types::Refusal::Failed("The disk is full.".into())), (true, None));
}

/// The number of the removal shows the tracker that whoever makes the record again knows of it.
#[test]
fn a_project_record_that_was_removed_is_made_again_once() {
    use types::tracker::{Change, Content, Update};
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![session("ses_a", None, "/lamp", 1)]);
    let mut nth = 0;
    // Polls, and gives what was tried for the lamp since, with its ticket.
    let mut tries = |app: &mut App, news: Vec<Update>| {
        told.borrow_mut().news.extend(news);
        (0..3).for_each(|_| _ = app.poll(0.0, &mut Tx::default()));
        let all = told.borrow().sent.clone();
        let new = all.iter().enumerate().skip(std::mem::replace(&mut nth, all.len()));
        let tried = new.filter_map(|(at, change)| match change {
            Change::Save { id, content: Content::Project(project), revision } if project.directory == "/lamp" => {
                Some((id.clone(), *revision, Ticket(at as u64 + 1)))
            }
            _ => None,
        });
        tried.collect::<Vec<_>>()
    };
    let refused = |ticket| Update::Refused { ticket, why: types::Refusal::Changed("It was removed.".into()) };
    let [(id, 0, first)] = &tries(&mut app, vec![Update::All(Vec::new())])[..] else { panic!("it is new here") };
    let removed = Update::Removed { id: id.clone(), revision: 7 };
    let [(again, 7, second)] = &tries(&mut app, vec![removed, refused(*first)])[..] else { panic!("it is made again") };
    assert_eq!((again, ::projects::without_record(&app), &app.problem), (id, None, &None));
    // The tracker says no again, and has no other number.
    assert!(tries(&mut app, vec![refused(*second)]).is_empty());
    assert!(::projects::without_record(&app).is_some() && app.problem.is_none());
    // While the window is open it is removed once more.
    let later = Update::Removed { id: id.clone(), revision: 9 };
    assert!(matches!(&tries(&mut app, vec![later])[..], [(_, 9, _)]));
}

/// The server names a folder without the slash that somebody typed.
#[test]
fn a_slash_at_the_end_of_a_folder_makes_no_second_record() {
    use types::tracker::{Change, Content, Update};
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    arrive(&mut app, vec![session("ses_a", None, "/lamp", 1), session("ses_b", None, "/lamp/", 2)]);
    told.borrow_mut().news.push(Update::All(Vec::new()));
    app.poll(0.0, &mut Tx::default());
    let sent = std::mem::take(&mut told.borrow_mut().sent);
    let folders = sent.iter().filter_map(|change| match change {
        Change::Save { content: Content::Project(project), .. } => Some(&*project.directory),
        _ => None,
    });
    assert_eq!(folders.filter(|folder| folder.starts_with("/lamp")).collect::<Vec<_>>(), ["/lamp"]);
}

/// What a server offers is read for a project with a task to start, because only that says whether it would be started.
#[test]
fn what_the_server_offers_is_read_where_a_task_can_be_started() {
    use types::tracker::{Author, Content, Project, ProjectState, Task, TaskState, Update, sample};
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    let homes =
        [("a", TaskState::Next), ("b", TaskState::Done), ("c", TaskState::NeedsUser), ("d", TaskState::Working)];
    let known = ["a", "b", "c", "d"].map(|name| session(&format!("ses_{name}"), None, &format!("/{name}"), 1));
    arrive(&mut app, known.to_vec());
    let records = homes.into_iter().flat_map(|(name, state)| {
        let (project, directory) = (format!("project_{name}"), format!("/{name}"));
        let is = Project { name: name.into(), directory: directory.clone(), state: ProjectState::Active };
        let task = json!({"project": project, "goal": "Paint", "place": {"folder": directory}, "check": "", "state": state, "position": 1.0,
            "session": (state == TaskState::Working).then(|| format!("ses_{name}"))});
        let task: Task = serde_json::from_value(task).unwrap();
        let id = format!("task_{name}");
        [
            sample(&project, Author::User, 1, Content::Project(is)),
            sample(&id, Author::User, 1, Content::Task(Box::new(task))),
        ]
    });
    told.borrow_mut().news.push(Update::All(records.collect()));
    // There is no server here, so the answer is that it couldn't be read.
    let until = Instant::now() + Duration::from_secs(20);
    while ["/a", "/c", "/d"].iter().any(|home| app.store.catalog(home).is_none()) {
        assert!(Instant::now() < until, "nobody read it");
        app.poll(0.0, &mut Tx::default());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(app.store.catalog("/b").is_none());
}

#[test]
fn a_report_is_asked_for_in_the_conversation_of_the_coordinator() {
    let (mut app, asked) = asking();
    arrive(&mut app, vec![session("ses_other", None, "/other", 1)]);
    asked.take(&app.agents);
    crate::parts::projects::ask_for_a_report(
        &mut app,
        ::projects::Wanted { home: "/other".into(), session: "ses_other".into() },
    );
    let said = asked.take(&app.agents);
    assert!(said.contains(&"send ses_other".to_owned()), "{said:?}");
}

#[test]
fn a_window_in_the_background_reads_nothing() {
    let (mut app, asked) = asking();
    let mut done = session("ses_a", None, "/a", 1);
    done.idle = opencode::testing::OptTimestamp::from_option(Some(5));
    arrive(&mut app, vec![done]);
    app.open("ses_a", &mut Tx::default());
    hear(&mut app, Incoming::Messages { session: "ses_a".into(), messages: Vec::new() });
    app.focused = false;
    app.mark_viewed();
    assert!(!asked.has(&app.agents, "view ses_a"));
    app.focused = true;
    app.mark_viewed();
    assert!(asked.has(&app.agents, "view ses_a"));
    // The server may not have heard of it.
    hear(&mut app, Incoming::Reconnected);
    app.mark_viewed();
    assert!(asked.has(&app.agents, "view ses_a"));
}

// Other projects

#[test]
fn a_new_conversation_does_not_run_with_what_another_project_offers() {
    let mut app = app();
    app.writing_mut().pick.agent = Some("only-here".into());
    let here = text_box::choice(&app, app.here());
    let tx = &mut Tx::default();
    app.open_new("/b".into(), tx);
    assert_eq!(text_box::choice(&app, app.here()), text_box::Picked::default(), "the server uses its defaults");
    app.open_new("/work".into(), tx);
    assert_eq!(text_box::choice(&app, app.here()), here);
}

#[test]
fn a_question_without_a_conversation_opens_where_it_can_be_answered() {
    let mut app = asking_in("/repo/sub", true).0;
    let repository = json!({"id": "p", "canonical": "/repo", "vcs": "git", "time": {}});
    hear(&mut app, Incoming::Projects(vec![parse_project(&repository).unwrap()]));
    let field = json!({"key": "k", "type": "string", "title": "Color", "description": "Which color?"});
    let place = json!({"directory": "/repo"});
    event(&mut app, "form.created", json!({"id": "frm_1", "sessionID": GLOBAL, "fields": [field], "location": place}));
    app.open_request("frm_1", &mut Tx::default());
    assert_eq!(::approvals::opened(&app, app.here(), &app.writing().directory).len(), 1);
}

#[test]
fn a_pick_is_let_go_of_once_it_runs_even_in_the_background() {
    let mut app = app();
    exists(&mut app);
    let model = Some(ModelChoice { provider: "p".into(), id: "x".into(), effort: None });
    app.writing_mut().pick = text_box::Picked { agent: Some("build".into()), model, permissions: None };
    knows(&mut app, session("ses_other", None, "/work", 2));
    app.open("ses_other", &mut Tx::default());
    for model in ["x", "y"] {
        knows(
            &mut app,
            parse_session(&json!({
                "id": ROOT, "title": "t", "agent": "build", "model": {"id": model, "providerID": "p"},
                "location": {"directory": "/work"}, "time": {"created": 1, "updated": 1},
            })),
        );
    }
    app.open(ROOT, &mut Tx::default());
    assert_eq!(text_box::choice(&app, ROOT).model.unwrap().id, "y", "it was changed elsewhere");
}

// Threads

#[test]
fn a_thread_does_not_get_the_keyboard_when_its_request_was_answered() {
    let mut app = app();
    exists(&mut app);
    knows(&mut app, session("ses_thread", Some(ROOT), "/work", 2));
    event(&mut app, "permission.asked", approval("ses_thread"));
    let tx = &mut Tx::default();
    app.open("ses_thread", tx);
    event(&mut app, "permission.replied", json!({"sessionID": "ses_thread", "requestID": "per_ses_thread"}));
    app.poll(0.0, tx);
    assert!(!app.writing().edit.focused);
}

// The canvas

fn canvas_event(app: &mut App, revision: u64, file: &str) {
    let tab = json!({"id": "1", "item": {"kind": "file", "path": file}, "by": "agent", "shown": revision});
    let sides = json!([{"open": "1", "tabs": [tab]}]);
    let canvas = json!({"revision": revision, "next": 2, "sides": sides, "front": 0, "ratio": 0.5});
    let data = json!({"session": ROOT, "canvas": canvas});
    event(app, CHANGED, data);
}

const READ: &str = "display ses_root read {}";
/// The event of the display's plugin (`team/config/canvas/index.ts`).
const CHANGED: &str = "rpc.command-center.canvas.changed";

#[test]
fn a_canvas_is_read_when_its_conversation_opens_and_after_a_lost_connection() {
    let (mut app, asked) = asking();
    hear(&mut app, Incoming::Opened);
    arrive(&mut app, vec![session(ROOT, None, "/work", 1)]);
    assert!(asked.has(&app.agents, READ));
    canvas_event(&mut app, 1, "a.md");
    app.bring(ROOT.into(), &mut Tx::default());
    assert!(!asked.has(&app.agents, READ), "events keep it current");
    hear(&mut app, Incoming::Reconnected);
    assert!(asked.has(&app.agents, READ));
    assert_eq!(
        app.display.state.canvases.get(ROOT).unwrap().sides[0].tabs[0].item,
        Item::File { path: "a.md".into(), lines: None }
    );
}

/// A card in the chat turns into the tab of its file, so it has to know whether there is one.
#[test]
fn the_chat_knows_which_files_have_a_tab() {
    use ::conversation::ConversationHost as _;
    let (mut app, _) = asking();
    hear(&mut app, Incoming::Opened);
    arrive(&mut app, vec![session(ROOT, None, "/work", 1), session("ses_other", None, "/work", 2)]);
    let file = |path: &str, lines| Item::File { path: path.into(), lines };
    assert!(!app.has_tab(ROOT, &file("a.md", None)));
    canvas_event(&mut app, 1, "a.md");
    assert!(app.has_tab(ROOT, &file("a.md", None)));
    assert!(app.has_tab(ROOT, &file("a.md", Some((2, 5)))), "at whatever lines");
    assert!(!app.has_tab(ROOT, &file("b.md", None)));
    assert!(app.has_tab("ses_other", &file("a.md", None)), "its chat can only be beside the display that is on screen");
    app.open("ses_other", &mut Tx::default());
    assert!(!app.has_tab("ses_other", &file("a.md", None)), "each conversation has a display of its own");
    app.open(ROOT, &mut Tx::default());
    canvas_event(&mut app, 2, "b.md");
    assert!(!app.has_tab(ROOT, &file("a.md", None)), "it was closed");
}

#[test]
fn a_canvas_goes_with_its_conversation() {
    let mut app = app();
    exists(&mut app);
    canvas_event(&mut app, 1, "a.md");
    event(&mut app, "session.deleted", json!({}));
    assert!(app.display.state.canvases.get(ROOT).is_none());
}

#[test]
fn a_canvas_this_app_does_not_understand_is_said() {
    let mut app = app();
    let tv = json!({"session": ROOT, "canvas": {"revision": 1, "sides": "tv"}});
    event(&mut app, CHANGED, tv);
    assert!(app.problem.unwrap().starts_with("The display didn't change"));
}

fn follow(app: &mut App, link: &str) {
    let session = app.here().to_owned();
    crate::parts::display::follow(app, &session, link, None, false, &mut Tx::default());
}

fn files_open_on_the_display(app: &mut App) {
    let settings = Settings { file_links: types::FileLinks::Display, ..app.settings().clone() };
    app.change_settings(settings);
}

#[test]
fn a_link_in_the_chat_shows_a_file_of_the_project_and_refuses_others() {
    let (mut app, asked) = asking();
    exists(&mut app);
    follow(&mut app, "/etc/passwd");
    assert!(app.problem.take().unwrap().contains("/etc/passwd"));
    assert!(!asked.take(&app.agents).iter().any(|ask| ask.starts_with("display ses_root show")));
    files_open_on_the_display(&mut app);
    follow(&mut app, "docs/a.md");
    assert_eq!(app.problem, None);
    let shows = asked.take(&app.agents);
    assert!(shows.iter().any(|ask| ask.starts_with("display ses_root show") && ask.contains("docs/a.md")), "{shows:?}");
}

#[test]
fn a_window_with_room_for_one_shows_the_file_a_person_opened_but_not_what_an_agent_shows() {
    let mut app = app();
    exists(&mut app);
    app.page = Page::Talk;
    canvas_event(&mut app, 1, "a.md");
    assert!(!app.projects.canvas_first);
    files_open_on_the_display(&mut app);
    follow(&mut app, "a.md");
    assert!(app.projects.canvas_first);
}

#[test]
fn an_old_canvas_that_could_not_be_read_again_is_said() {
    let mut app = app();
    exists(&mut app);
    canvas_event(&mut app, 1, "a.md");
    assert!(app.chat_trouble().is_empty(), "{:?}", app.chat_trouble());
    app.display.state.canvases.gap();
    let question = app.display.state.canvases.read(ROOT, "/work").expect("it isn't current any more");
    app.display.state.canvases.asked(Ticket(1_000), question);
    let failed = Err(types::agents::DisplayRefusal::Failed("no answer".into()));
    app.display.state.canvases.answered(Ticket(1_000), &failed);
    assert_eq!(app.chat_trouble(), ["The display may have changed since: no answer"]);
    canvas_event(&mut app, 2, "a.md");
    assert!(app.chat_trouble().is_empty());
}

/// The change as the window sends it and as it stands in the kept file.
fn a_reaction() -> types::tracker::Change {
    use types::tracker::{Change, Content, MessageRef, Reaction};
    let on = MessageRef { session: ROOT.into(), message: "msg_1".into() };
    let content = Content::Reaction(Reaction { on, emoji: "👍".into() });
    Change::Save { id: "reaction_1".into(), content, revision: 0 }
}

#[test]
fn what_could_not_be_saved_when_the_window_closed_is_sent_by_the_next_one() {
    use types::tracker::{Change, Update};
    let mut app = app();
    app.quit();
    assert_eq!(app.kept.part(UNSAVED), None, "nothing was left");
    // `Nowhere` refuses all of it.
    app.save(a_reaction());
    app.save(Change::Remove { id: "issue_1".into(), revision: 1 });
    app.quit();
    let left = app.kept.part(UNSAVED).expect("it is kept").clone();
    assert_eq!(unsaved::kept(&left).unwrap(), [a_reaction(), Change::Remove { id: "issue_1".into(), revision: 1 }]);

    // The tracker isn't there yet when the next window starts, so nothing is sent and nothing lost.
    let mut next = self::app();
    let (tracker, told) = Told::new();
    next.tracker = Box::new(tracker);
    next.keep(UNSAVED, left.clone());
    next.save_what_was_left();
    next.listen(&mut Tx::default());
    assert!(told.borrow().sent.is_empty());
    assert_eq!(next.kept.part(UNSAVED), Some(&left));

    // It is there, and goes away before it has answered.
    told.borrow_mut().news.push(Update::All(Vec::new()));
    next.listen(&mut Tx::default());
    assert_eq!(told.borrow().sent.len(), 2);
    assert_eq!(next.kept.part(UNSAVED), Some(&left), "until there is an answer");
    let gone = types::Refusal::Failed("nobody".into());
    told.borrow_mut().news.extend([
        Update::Offline("gone".into()),
        Update::Refused { ticket: Ticket(1), why: gone.clone() },
        Update::Refused { ticket: Ticket(2), why: gone },
    ]);
    next.listen(&mut Tx::default());
    assert_eq!(next.kept.part(UNSAVED), Some(&left));

    // It is back, makes one and refuses the other for good.
    told.borrow_mut().news.extend([
        Update::All(Vec::new()),
        Update::Done(Ticket(3)),
        Update::Refused { ticket: Ticket(4), why: types::Refusal::Changed("issue_1 was changed since.".into()) },
    ]);
    next.listen(&mut Tx::default());
    assert_eq!(told.borrow().sent[2..], [a_reaction(), Change::Remove { id: "issue_1".into(), revision: 1 }]);
    assert!(next.kept.part(UNSAVED).unwrap().is_null() && !next.unsaved.waits());
    assert_eq!(next.problem.as_deref(), Some("Not saved: the removal of an issue. issue_1 was changed since."));
}

#[test]
fn a_kept_change_that_is_answered_while_the_window_closes_is_not_sent_again() {
    use types::tracker::Update;
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    app.save(a_reaction());
    let left = app.unsaved.to_keep();
    app.unsaved = Unsaved::default();
    app.keep(UNSAVED, left);
    app.save_what_was_left();
    told.borrow_mut().news.push(Update::All(Vec::new()));
    app.listen(&mut Tx::default());
    assert!(!app.kept.part(UNSAVED).unwrap().is_null());
    told.borrow_mut().news.push(Update::Done(Ticket(2)));
    app.quit();
    assert!(app.kept.part(UNSAVED).unwrap().is_null());
}

/// Neither the drafts nor the changes for the tracker wait for the other, or are lost with it.
#[test]
fn a_window_that_closes_keeps_the_drafts_and_what_the_tracker_has_not_confirmed() {
    for readable in [true, false] {
        let mut app = app();
        // One that never answers.
        app.tracker = Box::new(Told::new().0);
        if !readable {
            app.keep("text-box", json!("?"));
        }
        app.writing_mut().edit = TextEdit::new("half a thought");
        app.writing_mut().files.push(types::Attachment { name: "a.txt".into(), ..Default::default() }.into());
        text_box::insert(&mut app, ROOT, host::Insert::Text("!".into()), &mut Tx::default());
        app.save(a_reaction());
        app.quit();
        let left = app.kept.part(UNSAVED).expect("it is kept");
        assert_eq!(unsaved::kept(left).unwrap(), [a_reaction()]);
        let drafts = app.kept.part("text-box").unwrap();
        assert_eq!(drafts.to_string().contains("half a thought"), readable, "{drafts}");
        assert_eq!(*drafts == json!("?"), !readable, "what can't be read stays as it is");
    }
}

/// A tracker that says what the test tells it to.
struct Told(std::rc::Rc<std::cell::RefCell<Script>>);

#[derive(Default)]
struct Script {
    sent: Vec<types::tracker::Change>,
    news: Vec<types::tracker::Update>,
}

impl Told {
    fn new() -> (Told, std::rc::Rc<std::cell::RefCell<Script>>) {
        let script = std::rc::Rc::<std::cell::RefCell<Script>>::default();
        (Told(script.clone()), script)
    }
}

impl Tracker for Told {
    fn connect(&mut self, _: types::Waker) {}
    fn send(&mut self, change: types::tracker::Change) -> Ticket {
        self.0.borrow_mut().sent.push(change);
        Ticket(self.0.borrow().sent.len() as u64)
    }
    fn poll(&mut self) -> Vec<types::tracker::Update> {
        std::mem::take(&mut self.0.borrow_mut().news)
    }
}

#[test]
fn a_window_that_closes_waits_for_the_tracker_and_not_for_ever() {
    /// Saves everything after a while, or never.
    struct Slow(Option<Instant>, Vec<Ticket>);
    impl Tracker for Slow {
        fn connect(&mut self, _: types::Waker) {}
        fn send(&mut self, _: types::tracker::Change) -> Ticket {
            self.1.push(Ticket(1));
            Ticket(1)
        }
        fn poll(&mut self) -> Vec<types::tracker::Update> {
            let done = self.0.is_some_and(|when| when <= Instant::now());
            if done { self.1.drain(..).map(types::tracker::Update::Done).collect() } else { Vec::new() }
        }
    }
    for (when, saved) in [(Some(Instant::now() + Duration::from_millis(100)), true), (None, false)] {
        let mut app = app();
        app.tracker = Box::new(Slow(when, Vec::new()));
        app.save(a_reaction());
        let start = Instant::now();
        app.quit();
        assert_eq!(app.kept.part(UNSAVED).is_none(), saved);
        assert!(start.elapsed() < 10 * LAST_WAIT, "it doesn't wait for ever");
    }
}

/// The team starts without the tracker, so the window has to say what doesn't work then.
#[test]
fn a_tracker_that_is_not_there_is_said_until_it_is() {
    use types::tracker::Update;
    let mut app = app();
    let (tracker, told) = Told::new();
    app.tracker = Box::new(tracker);
    let polls = |app: &mut App, now: f64, news: Option<Update>| {
        told.borrow_mut().news.extend(news);
        app.poll(now, &mut Tx::default())
    };
    let gone = || Some(Update::Offline("Nobody answers.".into()));
    // After a crash it is back in a moment.
    polls(&mut app, 10.0, gone());
    polls(&mut app, 12.0, None);
    let missing = |app: &App| crate::missing::missing(app);
    assert_eq!(missing(&app), None);
    polls(&mut app, 12.5, Some(Update::All(Vec::new())));
    polls(&mut app, 20.0, gone());
    polls(&mut app, 22.9, None);
    assert_eq!(missing(&app), None, "it is counted anew");

    assert!(polls(&mut app, 23.0, None), "it is drawn");
    let said = missing(&app).expect("it is said");
    assert!(said.says.contains("Tasks, reactions"), "{said:?}");
    assert!(said.why.contains("tracker.log") && said.why.contains("Nobody answers."), "{said:?}");
    assert!(!polls(&mut app, 24.0, None), "and not again and again");
    polls(&mut app, 25.0, Some(Update::All(Vec::new())));
    assert_eq!(missing(&app), None);
}

/// The window on the page of the project in `/work`, and the folder with its files.
fn on_setup() -> (App, Asked, std::path::PathBuf) {
    let (mut app, asked) = asking();
    let folder = app.kept.folder().to_owned();
    app.go(Place::Setup(Some("/work".into())), &mut Tx::default());
    (app, asked, folder)
}

#[test]
fn the_page_of_a_setup_asks_the_plugin_and_leads_back() {
    let (mut app, asked, _) = on_setup();
    assert_eq!((app.page, app.place()), (Page::Setup, Place::Setup(Some("/work".into()))));
    app.poll(0.0, &mut Tx::default());
    assert!(asked.has(&app.agents, "setups /work look"));
    app.go(Place::Session(ROOT.into()), &mut Tx::default());
    assert_eq!(app.page, Page::Talk);
}

#[test]
fn a_sign_in_opens_a_terminal_beside_a_conversation() {
    use ::tools::ToolsHost as _;
    let (mut app, asked, _) = on_setup();
    let signs_in = ::tools::Run {
        name: "Sign in to gh".into(),
        command: "gh auth login".into(),
        by_hand: "run `gh auth login` in a terminal of your own".into(),
    };
    // Right after the installation there is no conversation, and the terminal opens beside the new one.
    app.terminal(signs_in.clone(), &mut Tx::default());
    let new = app.writing().session.clone();
    let ticket = app.tools.waits_for();
    let answer = Ok(json!({}));
    app.hear(&Update::Display { ticket, session: new.clone(), answer }, &mut Tx::default());
    assert_eq!((app.problem.take(), app.page), (None, Page::Talk));
    let sent = asked.take(&app.agents);
    assert!(sent.contains(&format!("terminal {new} Sign in to gh: gh auth login")), "{sent:?}");
    exists(&mut app);
    app.go(Place::Setup(None), &mut Tx::default());
    asked.take(&app.agents);
    app.terminal(signs_in.clone(), &mut Tx::default());
    // Without a display nobody would see it, so that is said instead.
    let answers = |app: &mut App, answer| {
        let ticket = app.tools.waits_for();
        assert!(ticket.is_some());
        app.hear(&Update::Display { ticket, session: ROOT.into(), answer }, &mut Tx::default());
        assert_eq!(app.tools.waits_for(), None);
    };
    let sent = asked.take(&app.agents);
    assert!(sent.contains(&READ.to_owned()) && !sent.iter().any(|one| one.starts_with("terminal")), "{sent:?}");
    answers(&mut app, Err(types::agents::DisplayRefusal::NoPlugin));
    let said = app.problem.take().unwrap();
    assert!(
        said.contains("display is missing") && said.contains("run `gh auth login` in a terminal of your own"),
        "{said}"
    );
    assert_eq!(app.page, Page::Setup);
    assert!(!asked.take(&app.agents).iter().any(|one| one.starts_with("terminal")));
    app.terminal(signs_in.clone(), &mut Tx::default());
    answers(&mut app, Ok(json!({})));
    assert_eq!((app.problem.clone(), app.page), (None, Page::Talk));
    let asked = asked.take(&app.agents);
    assert!(asked.contains(&format!("terminal {ROOT} Sign in to gh: gh auth login")), "{asked:?}");
}

/// The plugin stands in for itself here: it writes the files and answers.
#[test]
fn a_setup_is_stored_by_the_plugin_and_a_change_from_elsewhere_is_said() {
    use ::tools::ToolsHost as _;
    let (mut app, _, folder) = on_setup();
    let example: serde_json::Value =
        serde_json::from_str(include_str!("../../../../format/setups/take_setups.json")).unwrap();
    let input = &example["request"]["input"];
    let [before, wanted] = ["before", "setups"].map(|name| input[name].clone());
    let put = |name: &str, setups: &serde_json::Value| std::fs::write(folder.join(name), setups.to_string()).unwrap();
    let asked = |app: &App| {
        let last = app.asked.iter().rev().find_map(|(ticket, command)| match command {
            Command::Setups { method, input, .. } if method != "look" => Some((*ticket, method.clone(), input.clone())),
            _ => None,
        });
        last.expect("the plugin was asked")
    };
    let answers = |app: &mut App, ticket, answer| {
        let update = Update::Setups { ticket: Some(ticket), directory: "/".into(), answer };
        crate::parts::tools::hear(app, &update, &mut Tx::default());
    };
    put("setups.json", &before);
    app.tools = crate::parts::tools::Part::new(&folder);
    let setups: types::Setups = serde_json::from_value(wanted.clone()).unwrap();
    app.change_setups(setups.clone());
    // It shows at once, and the file is the plugin's.
    assert_eq!((app.problem.clone(), app.setups()), (None, &setups));
    let (first, method, sent) = asked(&app);
    let same = |one: &serde_json::Value| serde_json::from_value::<types::Setups>(one.clone()).unwrap();
    assert_eq!(method, "take_setups");
    assert_eq!((same(&sent["before"]), same(&sent["setups"])), (same(&before), same(&wanted)));
    assert_eq!(std::fs::read_to_string(folder.join("setups.json")).unwrap(), before.to_string());
    // Two more before it answered: the last one goes when the first is stored, and says what it began from.
    let mut later = setups.clone();
    for reach in [types::Reach::Freely, types::Reach::AlwaysAsk] {
        later.general.tools.insert("cf".into(), reach);
        app.change_setups(later.clone());
    }
    assert_eq!((asked(&app).0, app.setups()), (first, &later));
    put("setups.json", &wanted);
    answers(&mut app, first, Ok(json!({})));
    let (second, _, sent) = asked(&app);
    assert!(second != first);
    assert_eq!((same(&sent["before"]), same(&sent["setups"]), app.setups()), (setups.clone(), later.clone(), &later));
    // One that isn't stored doesn't show, and the user hears why.
    answers(&mut app, second, Err(types::agents::DisplayRefusal::Refused("It was changed elsewhere.".into())));
    assert_eq!((app.problem.take().unwrap().as_str(), app.setups()), ("It was changed elsewhere.", &setups));

    put("setups.outside.json", &before);
    app.tools = crate::parts::tools::Part::new(&folder);
    // Wherever the user is.
    app.go(Place::Session(ROOT.into()), &mut Tx::default());
    let said = app.chat_trouble().join(" ");
    assert!(said.contains("Something outside the app changed") && said.contains("tools > gh"), "{said}");
    assert_eq!(app.setups(), &setups);
    // Nothing is changed over it.
    app.change_setups(later);
    assert!(app.problem.take().unwrap().contains("Decide about that first"));
    app.keep_it();
    assert_eq!(same(&asked(&app).2["setups"]), same(&before));
    app.tools = crate::parts::tools::Part::new(&folder);
    app.put_back();
    let (third, method, _) = asked(&app);
    assert_eq!((method.as_str(), app.setups()), ("leave_setups", &setups));
    std::fs::remove_file(folder.join("setups.outside.json")).unwrap();
    answers(&mut app, third, Ok(json!({})));
    assert_eq!((app.setups(), app.tools.trouble()), (&setups, None));
    std::fs::remove_dir_all(folder).unwrap();
}

/// In the new folder its agents could do what the user forbade them, so they work there only once that is stored.
#[test]
fn a_project_moves_only_once_its_permissions_hold_in_the_new_folder() {
    use ::projects::ProjectsHost as _;
    let plan = |home: &str, to: &str, wrong: Option<&str>, joins| {
        let part = ::projects::Part { home: home.into(), rest: String::new(), took: None, away: false };
        let goes = ::projects::Goes { session: "ses_a".into(), from: home.into(), to: to.into() };
        let step = ::projects::Step { part: part.clone(), to: to.into(), joins, goes: vec![goes] };
        let what = ::projects::Move { from: home.into(), wrong: wrong.map(str::to_owned), parts: vec![part] };
        ::projects::Plan { what, to: to.into(), steps: vec![step] }
    };
    let (mut app, _, folder) = on_setup();
    let own =
        |home: &str| json!({"general": {"tools": {"gh": "freely"}}, "projects": {home: {"tools": {"gh": "never"}}}});
    let put = |setups: &serde_json::Value| std::fs::write(folder.join("setups.json"), setups.to_string()).unwrap();
    put(&own("/old"));
    app.tools = crate::parts::tools::Part::new(&folder);
    arrive(&mut app, vec![session("ses_a", None, "/old", 1)]);
    let goes = |app: &App| {
        app.asked.iter().any(|(_, command)| matches!(command, Command::WorkIn { directory, .. } if directory == "/new"))
    };
    let asked = |app: &App| {
        let last = app.asked.iter().rev().find_map(|(ticket, command)| match command {
            Command::Setups { method, input, directory } if method == "take_setups" => {
                Some((*ticket, input["setups"].clone(), directory.clone()))
            }
            _ => None,
        });
        last.expect("the plugin was asked")
    };
    let answers = |app: &mut App, ticket, answer| {
        let update = Update::Setups { ticket: Some(ticket), directory: "/new".into(), answer };
        crate::parts::tools::hear(app, &update, &mut Tx::default());
    };
    let tx = &mut Tx::default();
    assert_eq!(app.permissions_move(&plan("/old", "/new", None, false)), Ok(false));
    let (first, _, _) = asked(&app);
    assert!(app.permissions_move(&plan("/old", "/new", None, false)).unwrap_err().contains("still being saved"));
    answers(&mut app, first, Err(types::agents::DisplayRefusal::Refused("The disk is full.".into())));
    assert_eq!(app.problem.take().unwrap(), "Nothing was moved. The disk is full.");
    assert!(!goes(&app));

    assert_eq!(app.permissions_move(&plan("/old", "/new", None, false)), Ok(false));
    let (second, sent, directory) = asked(&app);
    assert_eq!(directory, "/new", "nothing answers from a folder that is gone");
    let same = |one: &serde_json::Value| serde_json::from_value::<types::Setups>(one.clone()).unwrap();
    assert_eq!(same(&sent), same(&own("/new")));
    assert!(!goes(&app));
    put(&own("/new"));
    answers(&mut app, second, Ok(json!({})));
    assert!(goes(&app));
    // One that joins another by mistake makes that one stricter, and takes it along again.
    let two = |other: serde_json::Value, home: &str| {
        let mut all = own(home);
        all["projects"]["/garden"] = other;
        all
    };
    let garden = json!({"variables": {"LAMP": "on"}});
    put(&two(garden.clone(), "/new"));
    assert_eq!(app.permissions_move(&plan("/new", "/garden", None, true)), Ok(false));
    let (joins, sent, _) = asked(&app);
    let strict = json!({"variables": {"LAMP": "on"}, "tools": {"gh": "never"}});
    assert_eq!(same(&sent), same(&two(strict.clone(), "/new")));
    put(&two(strict, "/new"));
    answers(&mut app, joins, Ok(json!({})));
    assert_eq!(app.permissions_move(&plan("/new", "/right", Some("/garden"), false)), Ok(false));
    let (undone, sent, _) = asked(&app);
    assert_eq!(same(&sent), same(&two(garden, "/right")));
    answers(&mut app, undone, Ok(json!({})));
    // Its own folder can be there again, and then only the other one changes.
    let garden = json!({"variables": {"LAMP": "on"}});
    put(&two(garden.clone(), "/new"));
    app.permissions_move(&plan("/new", "/garden", None, true)).unwrap();
    let (joins, sent, _) = asked(&app);
    put(&sent);
    answers(&mut app, joins, Ok(json!({})));
    assert_eq!(app.permissions_move(&plan("/new", "/new", Some("/garden"), false)), Ok(false));
    let (undone, sent, _) = asked(&app);
    assert_eq!(same(&sent), same(&two(garden, "/new")));
    answers(&mut app, undone, Ok(json!({})));
    // What the user set in the other project since then stays.
    put(&two(json!({"variables": {"LAMP": "on"}}), "/new"));
    app.permissions_move(&plan("/new", "/garden", None, true)).unwrap();
    let (joins, ..) = asked(&app);
    let changed = json!({"variables": {"LAMP": "off"}, "tools": {"gh": "never"}});
    put(&two(changed.clone(), "/new"));
    answers(&mut app, joins, Ok(json!({})));
    app.permissions_move(&plan("/new", "/right", Some("/garden"), false)).unwrap();
    let (undone, sent, _) = asked(&app);
    assert_eq!(same(&sent), same(&two(changed, "/right")));
    answers(&mut app, undone, Ok(json!({})));
    // While a change from outside waits for the user, nobody knows which rules hold.
    std::fs::write(folder.join("setups.outside.json"), own("/else").to_string()).unwrap();
    let why = app.permissions_move(&plan("/new", "/right", None, false)).unwrap_err();
    assert!(why.contains("on the page \"Environment\""), "{why}");
    std::fs::remove_file(folder.join("setups.outside.json")).unwrap();
    // One without anything of its own needs no answer.
    assert_eq!(app.permissions_move(&plan("/other", "/further", None, false)), Ok(true));
    crate::parts::tools::hear(&mut app, &Update::PluginsChanged, tx);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_block_goes_into_a_file_that_is_there_and_into_a_new_one() {
    use ::tools::{Block, ToolsHost as _};
    let (mut app, _, _) = on_setup();
    let tx = &mut Tx::default();
    // Each command gets the next number, so this one tells what the next will have.
    let next = |app: &mut App, on: u64| Ticket(app.ask(Command::Versions).0 + on);
    let written = |ticket| Update::Written { ticket, version: "2".into() };
    let refused = |ticket, why| Update::Refused { ticket, why };
    let file = |ticket, data: &str| {
        let file =
            types::Attachment { name: "AGENTS.md".into(), mime: "text/markdown".into(), data: Some(data.into()) };
        Update::File { ticket, file, version: "1".into() }
    };
    let gone = |app: &App| (app.problem.clone(), app.tools.writes());

    // It is read, and written with the block in it.
    let read = next(&mut app, 1);
    app.write("/work", Block::Rules, "## Rules\n".into());
    app.hear(&file(read, "IyBNaW5lCg=="), tx);
    assert_eq!(gone(&app), (None, true));
    app.hear(&written(Ticket(read.0 + 1)), tx);
    assert_eq!(gone(&app), (None, false));

    // There is none, which is nothing to complain about.
    let read = next(&mut app, 1);
    app.write("/work", Block::Rules, "## Rules\n".into());
    app.hear(&refused(read, types::Refusal::Failed("There is no file AGENTS.md.".into())), tx);
    assert_eq!(gone(&app), (None, true));
    // But there is one, so nothing is overwritten.
    app.hear(&refused(Ticket(read.0 + 1), types::Refusal::Changed("It was changed.".into())), tx);
    let (problem, writes) = gone(&app);
    assert!(problem.unwrap().contains("nothing was written") && !writes);

    // Somebody changed it in between: it is read again.
    app.problem = None;
    let read = next(&mut app, 1);
    app.write("/work", Block::Rules, "## Rules\n".into());
    app.hear(&file(read, ""), tx);
    app.hear(&refused(Ticket(read.0 + 1), types::Refusal::Changed("It was changed.".into())), tx);
    assert_eq!(gone(&app), (None, true));
    app.hear(&file(Ticket(read.0 + 2), ""), tx);
    app.hear(&written(Ticket(read.0 + 3)), tx);
    assert_eq!(gone(&app), (None, false));
}

#[test]
fn what_was_typed_right_before_the_window_closes_is_written_or_kept() {
    let (mut app, asked) = asking();
    exists(&mut app);
    canvas_event(&mut app, 1, "a.md");
    app.page = Page::Talk;
    let unsaved = json!([{"directory": "/work", "path": "a.md", "text": "mine", "base": "", "version": null}]);
    let kept = json!({"unsaved": unsaved, "pages": {}});
    app.keep(::display::PART, kept);
    ::display::hear(&mut app, &Update::Connected, &mut Tx::default());
    asked.take(&app.agents);
    let start = Instant::now();
    app.quit();
    assert!(start.elapsed() < 10 * LAST_WAIT, "it doesn't wait for ever");
    let left = app.kept.part(::display::PART).expect("nobody answered, so it is kept");
    assert_eq!(left["unsaved"][0]["text"], "mine");
}

/// The draft, the change for the tracker and the text of the file each have their place, and nobody answers.
#[test]
fn a_window_that_closes_keeps_all_three_that_are_on_their_way() {
    let (mut app, _asked) = asking();
    exists(&mut app);
    canvas_event(&mut app, 1, "a.md");
    app.page = Page::Talk;
    app.tracker = Box::new(Told::new().0);
    let unsaved = json!([{"directory": "/work", "path": "a.md", "text": "mine", "base": "", "version": null}]);
    app.keep(::display::PART, json!({"unsaved": unsaved, "pages": {}}));
    ::display::hear(&mut app, &Update::Connected, &mut Tx::default());
    text_box::insert(&mut app, ROOT, host::Insert::Text("half a thought".into()), &mut Tx::default());
    app.save(a_reaction());
    app.quit();
    assert!(app.kept.part("text-box").unwrap().to_string().contains("half a thought"));
    assert_eq!(unsaved::kept(app.kept.part(UNSAVED).unwrap()).unwrap(), [a_reaction()]);
    assert_eq!(app.kept.part(::display::PART).unwrap()["unsaved"][0]["text"], "mine");
}

#[test]
fn a_window_that_closes_before_its_first_connection_keeps_what_the_last_one_left() {
    let mut app = app();
    let left = json!({"unsaved": [{"directory": "/work", "path": "a.md", "text": "mine", "base": "", "version": null}],
        "pages": {}});
    app.keep(::display::PART, left.clone());
    app.quit();
    assert_eq!(app.kept.part(::display::PART), Some(&left));
}

/// A window with a change that the tracker answers when `answers` says so.
fn closes_with_a_change(answers: std::rc::Rc<std::cell::Cell<bool>>) -> App {
    struct Late(std::rc::Rc<std::cell::Cell<bool>>, Vec<Ticket>);
    impl Tracker for Late {
        fn connect(&mut self, _: types::Waker) {}
        fn send(&mut self, _: types::tracker::Change) -> Ticket {
            self.1.push(Ticket(1));
            Ticket(1)
        }
        fn poll(&mut self) -> Vec<types::tracker::Update> {
            if self.0.get() { self.1.drain(..).map(types::tracker::Update::Done).collect() } else { Vec::new() }
        }
    }
    let mut app = app();
    app.tracker = Box::new(Late(answers, Vec::new()));
    app.save(a_reaction());
    app
}

/// Rune sets the window up again after each change that `bun dev/hot.ts` puts into it.
#[test]
fn a_window_that_is_set_up_again_keeps_its_connections() {
    struct Once;
    impl Tracker for Once {
        fn connect(&mut self, _: types::Waker) {
            panic!("it is connected already");
        }
        fn send(&mut self, _: types::tracker::Change) -> Ticket {
            unreachable!("nothing is changed")
        }
        fn poll(&mut self) -> Vec<types::tracker::Update> {
            Vec::new()
        }
    }
    let mut app = app();
    app.tracker = Box::new(Once);
    app.waker = Some(std::sync::Arc::new(|| {}));
    app.connect(std::sync::Arc::new(|| {}));
}

/// Whatever a part says while nothing else happens is on the screen at once, and not after the next move of the mouse.
#[test]
fn what_a_part_says_is_drawn_at_once() {
    let (mut app, tx) = (app(), &mut Tx::default());
    (0..3).for_each(|at| _ = app.poll(f64::from(at), tx));
    assert!(!app.poll(3.0, tx), "nothing happens");
    host::Host::say(&mut app, "It took too long.".into());
    assert!(app.poll(4.0, tx) && !app.poll(5.0, tx), "once is enough");
}

/// As with a full disk: a folder stands where the new file has to be.
#[test]
fn what_can_not_be_kept_is_said_tried_again_and_asked_about_before_the_window_closes() {
    use host::Host as _;
    let tx = &mut Tx::default();
    let mut app = app();
    exists(&mut app);
    let folder = app.kept.folder().to_owned();
    std::fs::create_dir_all(&folder).unwrap();
    let blocks = ["settings.json", "window.json"].map(|name| folder.join(format!("{name}.{}.new", std::process::id())));
    blocks.iter().for_each(|block| std::fs::create_dir(block).unwrap());
    let says =
        |app: &App| app.chat_trouble().iter().filter(|said| said.contains("isn't kept for the next time")).count();
    assert_eq!(says(&app), 0);
    let quiet = types::Settings { sounds: false, ..app.settings().clone() };
    app.change_settings(quiet);
    assert_eq!((says(&app), app.settings().sounds), (1, false), "it holds, and stands there");
    // Whatever else is said and closed meanwhile.
    app.say("Something else.".into());
    app.problem = None;
    assert_eq!(says(&app), 1);
    text_box::insert(&mut app, ROOT, host::Insert::Text("words that matter".into()), tx);
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer);
    assert!(matches!(app.leaves, Some(closing::Leaves::Unkept(_))) && closing::layer(&app).is_some());
    app.poll(app.clock() + 60.0, tx);
    assert!(!closing::ends(&app), "it waits for the person, however long");
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer, "a second time is no answer");
    // There is room again. Nobody has to change anything for it.
    blocks.iter().for_each(|block| std::fs::remove_dir(block).unwrap());
    app.leaves = None;
    app.say(format!("{} The disk is full.", text_box::UNKEPT));
    app.poll(app.clock() + 60.0, tx);
    app.poll(app.clock() + 1.0, tx);
    assert_eq!((says(&app), app.problem.clone()), (0, None), "nothing is wrong any more");
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Close);
    let next = Kept::read(folder).unwrap();
    assert!(!next.settings().sounds && next.part("text-box").unwrap().to_string().contains("words that matter"));
}

/// The first message goes out after its conversation was made, so it needs the window for longer than others.
#[test]
fn a_window_that_closes_waits_for_a_message_on_its_way() {
    let tx = &mut Tx::default();
    let sending = || {
        let mut app = app();
        exists(&mut app);
        let id = say(&mut app, "hello");
        (app, id)
    };
    let (mut app, id) = sending();
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer);
    app.closing = Some(Instant::now() - Duration::from_secs(1));
    app.poll(0.0, tx);
    assert!(!closing::ends(&app) && closing::layer(&app).is_some());
    hear(&mut app, Incoming::PromptAccepted { session: ROOT.into(), id });
    app.poll(0.0, tx);
    assert!(closing::ends(&app), "the server has it");
    // One that is refused is in the text box, which is kept.
    let (mut app, id) = sending();
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer);
    hear(&mut app, Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
    assert!(closing::ends(&app));
    // Without a connection nobody would take it.
    let (mut app, _) = sending();
    app.store.offline = Some("It isn't running.".into());
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Close);
}

/// The adapter takes them out of the queue and puts them back. Without the window they would stay out.
#[test]
fn a_window_that_closes_waits_for_changes_to_the_queue() {
    let tx = &mut Tx::default();
    for refused in [false, true] {
        let (session, message) = (ROOT.to_owned(), "msg_1".to_owned());
        for command in [
            Command::Rewrite { session: session.clone(), message: message.clone(), text: "Red".into() },
            Command::Order { session: session.clone(), messages: vec!["msg_2".into(), message.clone()] },
        ] {
            let mut app = app();
            exists(&mut app);
            let ticket = app.ask(command);
            assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer);
            assert!(!closing::ends(&app));
            let why = types::Refusal::Failed("No.".into());
            app.know(if refused { Update::Refused { ticket, why } } else { Update::Done(ticket) });
            app.hear_news(tx);
            assert!(closing::ends(&app));
        }
    }
}

/// Without a connection, or when it takes too long, they are kept until the server says that it has them.
#[test]
fn messages_that_were_out_of_the_queue_when_the_window_closed_are_kept() {
    let waiting = |ids: &[&str]| Update::Queue {
        session: ROOT.into(),
        waiting: ids
            .iter()
            .map(|id| types::agents::Waiting {
                message: types::UserMessage {
                    id: (*id).into(),
                    text: format!("Say {id}"),
                    ..types::UserMessage::default()
                },
                when: When::Queued,
            })
            .collect(),
    };
    for on_way in [false, true] {
        let mut app = app();
        exists(&mut app);
        app.store.offline = Some("It isn't running.".into());
        app.know(waiting(&["msg_1", "msg_2"]));
        app.hear_news(&mut Tx::default());
        if on_way {
            app.ask(Command::Order { session: ROOT.into(), messages: vec!["msg_2".into(), "msg_1".into()] });
            app.store.apply(waiting(&["msg_2", "msg_1"]));
        }
        app.quit();
        let kept = |app: &App| app.text_box.state.draft(ROOT).unwrap().unarrived_text();
        if !on_way {
            assert_eq!(kept(&app), "", "the server has them");
            continue;
        }
        let mut next = window_with(Conversation::New(ROOT.into()), as_if_it_crashed(app));
        assert_eq!(kept(&next), "Say msg_2\n\nSay msg_1");
        next.know(waiting(&["msg_2"]));
        next.hear_news(&mut Tx::default());
        assert_eq!(kept(&next), "Say msg_1", "the server has the other one");
    }
}

#[test]
fn a_window_closes_at_once_when_all_is_saved() {
    assert_eq!(closing::asked(&mut app(), &mut Tx::default()), rune::CloseResponse::Close);
}

#[test]
fn a_window_that_still_saves_waits_says_so_and_closes_by_itself() {
    let answers = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut app = closes_with_a_change(answers.clone());
    let tx = &mut Tx::default();
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer);
    app.poll(0.0, tx);
    assert!(!closing::ends(&app) && closing::layer(&app).is_none(), "for a moment it says nothing");
    app.closing = Some(Instant::now() - Duration::from_secs(1));
    app.poll(0.0, tx);
    assert!(!closing::ends(&app) && closing::layer(&app).is_some());
    answers.set(true);
    app.poll(0.0, tx);
    assert!(closing::ends(&app), "it was saved");
}

#[test]
fn a_window_that_closes_waits_for_the_files_that_the_user_typed_in() {
    let mut app = app();
    let left = json!([{"directory": "/work", "path": "a.md", "text": "mine", "base": "", "version": "1"}]);
    app.keep(::display::PART, json!({"unsaved": left, "pages": {}}));
    let tx = &mut Tx::default();
    ::display::hear(&mut app, &Update::Connected, tx);
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer);
    app.closing = Some(Instant::now() - Duration::from_secs(1));
    assert!(!closing::ends(&app) && closing::layer(&app).is_some());
    // Only the question that waits for it takes an answer, whichever its ticket is.
    let mut answer = |app: &mut App, update: &dyn Fn(Ticket) -> Update| {
        (0..1_000).for_each(|ticket| ::display::hear(app, &update(Ticket(ticket)), tx));
        app.poll(0.0, tx);
    };
    let file = types::Attachment { data: Some(String::new()), ..Default::default() };
    answer(&mut app, &|ticket| Update::File { ticket, file: file.clone(), version: "1".into() });
    assert!(!closing::ends(&app), "it was read, and isn't written yet");
    answer(&mut app, &|ticket| Update::Written { ticket, version: "2".into() });
    assert!(closing::ends(&app));
}

#[test]
fn a_window_does_not_wait_for_ever() {
    let mut app = closes_with_a_change(Default::default());
    assert_eq!(closing::asked(&mut app, &mut Tx::default()), rune::CloseResponse::Defer);
    assert_eq!(closing::asked(&mut app, &mut Tx::default()), rune::CloseResponse::Defer);
    for (waited, closes) in [(9, false), (10, true)] {
        app.closing = Some(Instant::now() - Duration::from_secs(waited));
        assert_eq!(closing::ends(&app), closes, "after {waited} seconds");
    }
    let start = Instant::now();
    app.quit();
    assert!(start.elapsed() < Duration::from_secs(1), "the person waited already");
    assert!(app.kept.part(UNSAVED).is_some(), "and what is left is kept");
}

/// A window whose team ends with it, which was asked to close, and what the server is asked.
fn closes_with_the_team() -> (App, Ticket) {
    let mut app = app();
    app.opened_by(Some(crate::team::Team::gone(crate::kept::tests::nowhere())), None);
    assert_eq!(closing::asked(&mut app, &mut Tx::default()), rune::CloseResponse::Defer);
    let ticket = app.asked.iter().find(|(_, asked)| *asked == Command::Running).expect("it asks what runs").0;
    (app, ticket)
}

/// "Stop the team" in the icon's menu, or Ctrl+C in its terminal.
#[test]
fn a_team_that_stops_asks_the_window_to_close_and_hears_when_the_person_keeps_it() {
    use std::io::{BufRead as _, Write as _};
    let tx = &mut Tx::default();
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let control = folder.join("control.sock");
    let team = std::os::unix::net::UnixListener::bind(&control).unwrap();
    // What the window tells the team, which gives this answer.
    let hears = |answer: &'static str| {
        let team = team.try_clone().unwrap();
        std::thread::spawn(move || {
            let (mut window, _) = team.accept().unwrap();
            let mut said = String::new();
            std::io::BufReader::new(&window).read_line(&mut said).unwrap();
            window.write_all(answer.as_bytes()).unwrap();
            said
        })
    };
    let me = |kind: &str| format!("{{\"kind\":\"{kind}\",\"window\":{}}}\n", std::process::id());
    let (line, mut asks) = std::io::pipe().unwrap();
    let mut app = app();
    let line = std::fs::File::from(std::os::fd::OwnedFd::from(line));
    app.opened_by(Some(crate::team::Team::asking(control, line)), None);
    let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let wakes = woken.clone();
    app.attach(std::sync::Arc::new(move || {
        wakes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }));
    app.poll(0.0, tx);
    assert!(app.leaves.is_none() && app.closing.is_none(), "nobody asked yet");

    let asked = hears("yes\n");
    // Other things wake the window too.
    let before = woken.load(std::sync::atomic::Ordering::Relaxed);
    asks.write_all(b"something else\nclose\n").unwrap();
    until(|| woken.load(std::sync::atomic::Ordering::Relaxed) > before);
    app.poll(0.0, tx);
    assert_eq!(asked.join().unwrap(), me("ends"), "it asks as if the person had closed it");
    let ticket = app.asked.iter().find(|(_, asked)| *asked == Command::Running).expect("it asks what runs").0;
    app.hear(&Update::Running { ticket, programs: vec![runs("Terminal 1", "bun")] }, tx);

    // It is asked again while its question stands there. That is no second "×".
    let before = woken.load(std::sync::atomic::Ordering::Relaxed);
    asks.write_all(b"close\n").unwrap();
    until(|| woken.load(std::sync::atomic::Ordering::Relaxed) > before);
    app.poll(0.0, tx);
    assert!(matches!(app.leaves, Some(closing::Leaves::Runs(_))) && app.closing.is_none());

    let stays = hears("ok\n");
    let mut drawn = host::draw(app, (900.0, 700.0), crate::view::view);
    closing::is_read(&drawn.state);
    host::click(&mut drawn, "closing-stay");
    assert_eq!(stays.join().unwrap(), me("stays"));
    assert!(drawn.state.leaves.is_none() && drawn.state.problem.is_none());

    // The next time the team is gone when the person answers.
    drop(team);
    let before = woken.load(std::sync::atomic::Ordering::Relaxed);
    asks.write_all(b"close\n").unwrap();
    until(|| woken.load(std::sync::atomic::Ordering::Relaxed) > before);
    drawn.frame(1.0 / 60.0);
    drawn.update(|s, tx| {
        s.poll(0.0, tx);
        s.leaves = Some(closing::Leaves::Runs(None));
    });
    drawn.frame(1.0 / 60.0);
    closing::is_read(&drawn.state);
    host::click(&mut drawn, "closing-stay");
    let said = drawn.state.problem.clone().expect("it says so");
    assert!(said.starts_with("The app may still end"), "{said}");
    // The person closed and kept it themselves, so there is nobody to tell.
    drawn.state.problem = None;
    drawn.update(|s, _| s.leaves = Some(closing::Leaves::Runs(None)));
    drawn.frame(1.0 / 60.0);
    closing::is_read(&drawn.state);
    host::click(&mut drawn, "closing-stay");
    assert_eq!(drawn.state.problem, None);
    std::fs::remove_dir_all(folder).unwrap();
}

fn runs(terminal: &str, program: &str) -> types::agents::Running {
    let (terminal, program) = (terminal.to_owned(), Some(program.to_owned()));
    types::agents::Running { session: ROOT.into(), terminal, program }
}

#[test]
fn a_window_that_ends_the_team_asks_when_something_runs_in_a_terminal() {
    let tx = &mut Tx::default();
    // Nothing runs.
    let (mut app, ticket) = closes_with_the_team();
    app.poll(0.0, tx);
    assert!(!closing::ends(&app) && closing::layer(&app).is_none(), "the server hasn't answered yet");
    assert_eq!(
        closing::asked(&mut app, tx),
        rune::CloseResponse::Defer,
        "somebody may lose something they don't know of"
    );
    app.hear(&Update::Running { ticket, programs: Vec::new() }, tx);
    app.poll(0.0, tx);
    assert!(closing::ends(&app) && closing::layer(&app).is_none());

    // Something does.
    let (mut app, ticket) = closes_with_the_team();
    app.hear(&Update::Running { ticket: Ticket(ticket.0 + 1), programs: Vec::new() }, tx);
    app.hear(&Update::Running { ticket, programs: vec![runs("Terminal 1", "bun")] }, tx);
    app.poll(0.0, tx);
    assert!(!closing::ends(&app) && closing::layer(&app).is_some());
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer, "a second time is no answer");
    assert!(!closing::ends(&app) && closing::layer(&app).is_some());
}

#[test]
fn a_window_whose_server_does_not_say_what_runs_asks_too() {
    let tx = &mut Tx::default();
    let (mut app, ticket) = closes_with_the_team();
    app.hear(&Update::Refused { ticket, why: types::Refusal::Failed("status 500".into()) }, tx);
    assert!(closing::layer(&app).is_some() && app.problem.is_none(), "only the dialog says it");
    let (mut app, _) = closes_with_the_team();
    let long_ago = Instant::now().checked_sub(Duration::from_secs(3)).unwrap();
    let since = |app: &mut App, at: Instant| {
        let Some(closing::Leaves::Asked(_, since)) = &mut app.leaves else { panic!("it asked") };
        *since = at;
    };
    since(&mut app, long_ago + Duration::from_secs(2));
    app.poll(0.0, tx);
    assert!(matches!(app.leaves, Some(closing::Leaves::Asked(..))) && closing::layer(&app).is_some(), "it says so");
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer);
    let shortcut = rune::KeyEvent { key: rune::Key::Command('k'), mods: rune::Mods { ctrl: true, ..rune::Mods::NONE } };
    let mut other = self::app();
    assert!(crate::on_key(&mut other, &shortcut, tx) && ::projects::covers(&other), "it opens the search");
    assert!(crate::on_key(&mut app, &shortcut, tx) && !::projects::covers(&app), "no shortcut works behind it");
    since(&mut app, long_ago);
    app.poll(0.0, tx);
    assert!(matches!(app.leaves, Some(closing::Leaves::Runs(None))) && closing::layer(&app).is_some());
}

/// The dialog, as somebody uses it.
#[test]
fn the_question_about_terminals_names_what_runs_and_both_answers_do_what_they_say() {
    for (key, ends) in [("closing-stay", false), ("closing-anyway", true)] {
        let (mut app, ticket) = closes_with_the_team();
        let many = (1..=6).map(|at| runs(&format!("Terminal {at}"), "bun")).collect();
        app.hear(&Update::Running { ticket, programs: many }, &mut Tx::default());
        let mut drawn = host::draw(app, (900.0, 700.0), crate::view::view);
        let words = host::words(&mut drawn);
        for says in ["This still runs in a terminal", "bun, Terminal 1 in #", "and 2 more", "ends when the app closes"]
        {
            assert!(words.contains(says), "{says}: {words}");
        }
        closing::is_read(&drawn.state);
        host::click(&mut drawn, key);
        assert!(drawn.find("closing").is_none() && drawn.state.leaves.is_none());
        assert_eq!((drawn.state.closing.is_some(), closing::ends(&drawn.state)), (ends, ends), "{key}");
    }
}

/// What is typed in a web page is nowhere else. Closing it anyway goes on to the question about the terminals.
#[test]
fn a_window_asks_before_unsaved_changes_in_web_pages_are_lost() {
    let asks = |app: &mut App| app.leaves = Some(closing::Leaves::Unsaved(vec!["Order a lamp".into()]));
    for (key, goes_on) in [("closing-stay", false), ("closing-anyway", true)] {
        let mut app = closes_with_the_team().0;
        asks(&mut app);
        let mut drawn = host::draw(app, (900.0, 700.0), crate::view::view);
        let words = host::words(&mut drawn);
        for says in ["A web page has unsaved changes", "Order a lamp", "lost when the app closes"] {
            assert!(words.contains(says), "{says}: {words}");
        }
        // Nobody can have read it yet: a click, Enter and Escape were meant for something else.
        host::click(&mut drawn, key);
        for key in [rune::Key::Enter, rune::Key::Escape] {
            drawn.key(rune::KeyEvent { key, mods: rune::Mods::NONE });
            drawn.frame(1.0 / 60.0);
        }
        assert!(matches!(drawn.state.leaves, Some(closing::Leaves::Unsaved(_))), "{key} was too early");
        closing::is_read(&drawn.state);
        host::click(&mut drawn, key);
        assert!(drawn.state.closing.is_none(), "{key}");
        assert_eq!(matches!(drawn.state.leaves, Some(closing::Leaves::Asked(..))), goes_on, "{key}");
    }
    // The same before the app starts anew for an update.
    for (key, goes_on) in [("closing-stay", false), ("closing-anyway", true)] {
        let mut app = app();
        app.restarting = true;
        asks(&mut app);
        let mut drawn = host::draw(app, (900.0, 700.0), crate::view::view);
        let words = host::words(&mut drawn);
        assert!(words.contains("Order a lamp") && words.contains("lost when the app restarts"), "{words}");
        closing::is_read(&drawn.state);
        host::click(&mut drawn, key);
        let asked = matches!(drawn.state.leaves, Some(closing::Leaves::Asked(..)));
        assert_eq!((asked, drawn.state.restarting), (goes_on, goes_on), "{key}");
    }
}

/// Whatever it asks: a click, Enter and Escape in the first half second were meant for something else, and "×" once more can
/// be the second half of a double click.
#[test]
fn no_question_of_a_window_that_closes_takes_an_answer_before_it_can_be_read() {
    let long_ago = || Instant::now() - Duration::from_secs(2);
    type Asks = fn(&mut App, Instant);
    let questions: [Asks; 7] = [
        |app, since| app.leaves = Some(closing::Leaves::Pages(since)),
        |app, _| app.leaves = Some(closing::Leaves::Unsaved(vec!["Order a lamp".into()])),
        |app, since| app.leaves = Some(closing::Leaves::Asked(Ticket(0), since)),
        |app, _| app.leaves = Some(closing::Leaves::Runs(None)),
        |app, _| app.leaves = Some(closing::Leaves::Builds),
        |app, _| app.leaves = Some(closing::Leaves::Unkept("The disk is full".into())),
        |app, since| app.closing = Some(since),
    ];
    for (at, asks) in questions.into_iter().enumerate() {
        // Something is still to be saved, so that the last one stays.
        let mut app = closes_with_a_change(Default::default());
        asks(&mut app, long_ago());
        let mut drawn = host::draw(app, (900.0, 700.0), crate::view::view);
        let stands = |drawn: &mut rune::Runtime<App>, when: &str| {
            drawn.frame(1.0 / 60.0);
            assert!(drawn.find("closing").is_some(), "question {at}, {when}");
        };
        ["closing-stay", "closing-anyway"].into_iter().for_each(|key| {
            host::click(&mut drawn, key);
            stands(&mut drawn, key);
        });
        for key in [rune::Key::Enter, rune::Key::Escape] {
            drawn.key(rune::KeyEvent { key, mods: rune::Mods::NONE });
            stands(&mut drawn, "a key");
        }
        for when in ["at once", "later"] {
            drawn
                .update(|s, tx| assert_eq!(closing::asked(s, tx), rune::CloseResponse::Defer, "question {at}, {when}"));
            stands(&mut drawn, when);
            closing::is_read(&drawn.state);
        }
        host::click(&mut drawn, "closing-stay");
        drawn.frame(1.0 / 60.0);
        assert!(drawn.find("closing").is_none(), "question {at} is answered");
        // The same one, once more, is new.
        drawn.update(|s, _| asks(s, long_ago()));
        drawn.frame(1.0 / 60.0);
        host::click(&mut drawn, "closing-stay");
        stands(&mut drawn, "again");
    }
}

/// Many press Enter on a question. In the text box behind it, that would send what isn't finished.
#[test]
fn nothing_behind_the_question_takes_keys_or_clicks() {
    let asks = |app: &mut App| app.leaves = Some(closing::Leaves::Runs(Some(vec![runs("Terminal 1", "bun")])));
    let saves = |app: &mut App| app.closing = Some(Instant::now() - Duration::from_secs(2));
    for comes in [asks as fn(&mut App), saves] {
        let mut app = closes_with_a_change(Default::default());
        exists(&mut app);
        app.page = Page::Talk;
        text_box::insert(&mut app, ROOT, host::Insert::Text("not finished".into()), &mut Tx::default());
        app.writing_mut().edit.focused = true;
        let mut drawn = host::draw(app, (1200.0, 700.0), crate::view::view);
        let press = |drawn: &mut rune::Runtime<App>, key: rune::Key| {
            drawn.key(rune::KeyEvent { key, mods: rune::Mods::NONE });
            drawn.frame(1.0 / 60.0);
        };
        let words = |drawn: &rune::Runtime<App>| drawn.state.writing().edit.text.to_string();
        press(&mut drawn, rune::Key::Text("!".into()));
        assert_eq!(words(&drawn), "not finished!", "the cursor is in the text box");

        drawn.update(|s, _| comes(s));
        drawn.frame(1.0 / 60.0);
        assert!(drawn.find("closing").is_some());
        press(&mut drawn, rune::Key::Text("x".into()));
        let before = drawn.state.asked.len();
        host::click(&mut drawn, "to-home");
        assert!(drawn.state.page == Page::Talk && drawn.find("closing").is_some(), "a click behind it does nothing");
        closing::is_read(&drawn.state);
        press(&mut drawn, rune::Key::Enter);
        assert!(drawn.find("closing").is_none() && !closing::ends(&drawn.state), "Enter keeps the window");
        assert_eq!(words(&drawn), "not finished!");
        let sends = |(_, asked): &(Ticket, Command)| matches!(asked, Command::Send { .. } | Command::Start(_));
        assert!(!drawn.state.asked[before..].iter().any(sends), "and Enter sends nothing");
        drawn.update(|s, _| comes(s));
        drawn.frame(1.0 / 60.0);
        closing::is_read(&drawn.state);
        press(&mut drawn, rune::Key::Escape);
        assert!(drawn.find("closing").is_none() && drawn.state.closing.is_none(), "Escape keeps the window");
        press(&mut drawn, rune::Key::Text("?".into()));
        assert_eq!(words(&drawn), "not finished!?", "the cursor is back");
    }
}

/// What a window left goes when one that took it over has saved it, and nothing that another window left goes with it.
#[test]
fn two_windows_leave_each_others_unsaved_text_alone() {
    let left = |path: &str| json!({"directory": "/work", "path": path, "text": "mine", "base": "", "version": null});
    let page = |address: &str| json!({"session": ROOT, "address": address});
    let folder = crate::kept::tests::nowhere();
    let window = || Kept::read(folder.clone()).unwrap();
    let (mut first, mut second) = (window(), window());
    let one = json!({"unsaved": [left("a.md")], "pages": {"page-1": page("https://example.org/1")}});
    first.keep(::display::PART, one).unwrap();
    let two = json!({"unsaved": [left("b.md")], "pages": {"page-2": page("https://example.org/2")}});
    second.keep(::display::PART, two).unwrap();

    let mut third = window();
    let both = third.part(::display::PART).unwrap().clone();
    assert_eq!(both["unsaved"], json!([left("a.md"), left("b.md")]));
    assert_eq!(both["pages"].as_object().unwrap().len(), 2);
    // It saves both, while a fourth leaves something.
    let mut fourth = window();
    let mut more = both.clone();
    more["unsaved"].as_array_mut().unwrap().push(left("c.md"));
    fourth.keep(::display::PART, more).unwrap();
    third.keep(::display::PART, json!({"unsaved": [], "pages": both["pages"]})).unwrap();
    assert_eq!(window().part(::display::PART).unwrap()["unsaved"], json!([left("c.md")]));
}

// The editors on the display

/// The window on a conversation whose display shows `file`, as it is drawn next.
fn shows(file: &str) -> (App, Asked) {
    let (mut app, asked) = asking();
    hear(&mut app, Incoming::Opened);
    arrive(&mut app, vec![session(ROOT, None, "/work", 1)]);
    canvas_event(&mut app, 1, file);
    asked.take(&app.agents);
    app.poll(0.0, &mut Tx::default());
    (app, asked)
}

/// Answers whatever was asked: whoever didn't ask it leaves it alone.
fn answer_all(app: &mut App, update: impl Fn(Ticket) -> Update) {
    // Backwards, so that what is asked meanwhile gets no answer yet.
    (1..200).rev().for_each(|ticket| display::hear(app, &update(Ticket(ticket)), &mut Tx::default()));
}

fn arrives(app: &mut App, data: &str) {
    let file = types::Attachment { data: Some(data.into()), ..Default::default() };
    answer_all(app, |ticket| Update::File { ticket, file: file.clone(), version: "1".into() });
}

fn edited<'a>(app: &'a mut App, file: &str) -> &'a mut ::editors::File {
    app.display.editors.state.file_mut("/work", file).expect("it is open")
}

fn is_open(app: &App, file: &str) -> bool {
    app.display.editors.state.is_open("/work", file)
}

#[test]
fn a_file_on_screen_is_opened_by_its_editor_and_closed_with_its_tab() {
    let (mut app, asked) = shows("a.md");
    arrives(&mut app, "b25lCg==");
    assert_eq!(edited(&mut app, "a.md").text(), "one\n");
    app.poll(0.0, &mut Tx::default());
    edited(&mut app, "a.md").change("two\n".into(), 1, 0.0);
    app.poll(0.0, &mut Tx::default());
    let asks = asked.take(&app.agents);
    assert!(asks.iter().any(|ask| ask.starts_with("display ses_root typing")), "agents wait: {asks:?}");

    // Nobody knows what is on the display while the connection is gone.
    app.display.state.canvases.gap();
    app.poll(0.1, &mut Tx::default());
    assert!(is_open(&app, "a.md"));
    canvas_event(&mut app, 2, "b.rs");
    app.poll(0.2, &mut Tx::default());
    assert!(is_open(&app, "a.md"), "what was typed is on its way");
    answer_all(&mut app, |ticket| Update::Written { ticket, version: "2".into() });
    app.poll(0.3, &mut Tx::default());
    assert!(!is_open(&app, "a.md") && !is_open(&app, "b.rs"));
}

#[test]
fn a_file_that_cannot_be_saved_comes_back_and_its_text_stays() {
    let (mut app, asked) = shows("a.md");
    arrives(&mut app, "b25lCg==");
    edited(&mut app, "a.md").change("two\n".into(), 1, 0.0);
    canvas_event(&mut app, 2, "b.rs");
    app.poll(0.0, &mut Tx::default());
    asked.take(&app.agents);
    let full = types::Refusal::Failed("the disk is full".into());
    answer_all(&mut app, |ticket| Update::Refused { ticket, why: full.clone() });
    assert!(app.problem.take().unwrap().contains("a.md was closed and couldn't be saved: the disk is full"));
    for _ in 0..3 {
        app.poll(0.1, &mut Tx::default());
    }
    let asks = asked.take(&app.agents);
    let shows = asks.iter().filter(|ask| ask.starts_with("display ses_root show") && ask.contains("a.md")).count();
    assert_eq!(shows, 1, "{asks:?}");
    assert_eq!(edited(&mut app, "a.md").text(), "two\n");
    app.quit();
    let left = app.kept.part(::editors::UNSAVED).expect("it is kept");
    assert!(left[0]["left"].as_str().unwrap().contains("two"), "{left}");
}

#[test]
fn what_was_typed_in_a_deleted_file_waits_under_plus() {
    let (mut app, asked) = shows("a.md");
    arrives(&mut app, "b25lCg==");
    let changed = Update::FileChanged { directory: "/work".into(), path: "a.md".into() };
    display::hear(&mut app, &changed, &mut Tx::default());
    let gone = types::Refusal::NoFile { why: "There is no file a.md.".into(), path: "a.md".into() };
    answer_all(&mut app, |ticket| Update::Refused { ticket, why: gone.clone() });
    app.problem = None;
    edited(&mut app, "a.md").change("two\n".into(), 1, 0.0);
    canvas_event(&mut app, 2, "b.rs");
    asked.take(&app.agents);
    let tx = &mut Tx::default();
    app.poll(9.0, tx);
    let said = app.problem.take().unwrap();
    assert!(said.contains("isn't saved") && said.ends_with("It waits under \"+\" on the display."), "{said}");
    assert!(display::layer(&app).is_none(), "nothing pops up by itself");
    app.poll(9.1, tx);
    assert_eq!(app.problem, None, "it is said once");
    assert_eq!(edited(&mut app, "a.md").text(), "two\n");
    assert_eq!(::display::DisplayHost::left(&app, "/work"), ["a.md"]);
    assert!(::display::DisplayHost::left(&app, "/other").is_empty());
    let item = Item::File { path: "a.md".into(), lines: None };
    display::show(&mut app, item, Beside::Over, tx);
    app.poll(9.15, tx);
    assert!(display::layer(&app).is_some() && ::display::DisplayHost::left(&app, "/work").is_empty());
    let asks = asked.take(&app.agents);
    assert!(!asks.iter().any(|ask| ask.starts_with("display ses_root show")), "no tab can have it: {asks:?}");
    edited(&mut app, "a.md").discard();
    display::key(&mut app, &KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE }, tx);
    app.poll(9.2, tx);
    assert!(!is_open(&app, "a.md"));
}

#[test]
fn a_window_that_closes_waits_for_an_editor_and_the_next_one_has_what_was_left() {
    let (mut app, _) = shows("a.md");
    arrives(&mut app, "b25lCg==");
    let tx = &mut Tx::default();
    edited(&mut app, "a.md").change("two\n".into(), 1, 0.0);
    assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Defer);
    app.closing = Some(Instant::now() - Duration::from_secs(10));
    app.poll(0.0, tx);
    assert!(closing::ends(&app));
    app.quit();
    let left = app.kept.part(::editors::UNSAVED).unwrap().clone();

    let (mut next, _) = asking();
    next.keep(::editors::UNSAVED, left.clone());
    next.quit();
    assert_eq!(next.kept.part(::editors::UNSAVED), Some(&left), "it closed before its first connection");
    let mut next = self::app();
    next.keep(::editors::UNSAVED, left);
    hear(&mut next, Incoming::Opened);
    next.poll(0.0, tx);
    assert_eq!(edited(&mut next, "a.md").text(), "two\n");
    arrives(&mut next, "b25lCg==");
    answer_all(&mut next, |ticket| Update::Written { ticket, version: "2".into() });
    next.poll(0.0, tx);
    assert!(!is_open(&next, "a.md"), "nobody has it on a display, and it is saved");
    assert_eq!(next.kept.part(::editors::UNSAVED), Some(&json!([])));
}

#[test]
fn a_page_lives_as_long_as_its_file_and_is_shown_by_the_display() {
    let (mut app, _) = shows("a.excalidraw");
    assert!(::display::DisplayHost::own_pages(&app).is_empty());
    // {"type":"excalidraw","elements":[]}
    arrives(&mut app, "eyJ0eXBlIjoiZXhjYWxpZHJhdyIsImVsZW1lbnRzIjpbXX0=");
    let pages = ::display::DisplayHost::own_pages(&app);
    assert_eq!(pages.len(), 1);
    assert!(pages[0].address.starts_with("http://127.0.0.1:"));
    assert_eq!(pages[0].file, ("/work".to_owned(), "a.excalidraw".to_owned()));
    canvas_event(&mut app, 2, "b.rs");
    // Its file is closed first, because `poll` of the display would start a browser.
    _ = display::forget(&mut app, ROOT);
    app.poll(0.1, &mut Tx::default());
    assert!(::display::DisplayHost::own_pages(&app).is_empty());
}

/// While a page presents, it is all that is there: whatever else takes keys must not be under them.
#[test]
fn a_page_that_presents_has_the_window_until_it_ends_or_is_closed() {
    use ::editors::EditorsHost;
    let file = ("/work".to_owned(), "a.excalidraw".to_owned());
    for ends in ["the page", "two times Escape", "its tab"] {
        let (mut app, _) = shows("a.excalidraw");
        // {"type":"excalidraw","elements":[]}
        arrives(&mut app, "eyJ0eXBlIjoiZXhjYWxpZHJhdyIsImVsZW1lbnRzIjpbXX0=");
        let mut tx = Tx::default();
        let other = rune::KeyEvent { key: rune::Key::Right, mods: Default::default() };
        let escape = rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() };
        assert!(!display::presenting(&mut app, &other, &mut tx), "nothing presents yet");
        assert!(app.present(&file, true, &mut tx));
        let mut drawn = host::draw(app, (1200.0, 800.0), draw);
        let all: Vec<_> = drawn.elements().into_iter().map(|one| one.path).collect();
        assert!(all.iter().any(|path| path.contains("presents")), "{all:?}");
        assert!(!all.iter().any(|path| path.contains("chat") || path.contains("columns")), "{all:?}");
        let app = &mut drawn.state;
        assert!(display::presenting(app, &other, &mut tx), "it gets every key");
        match ends {
            "the page" => drop(app.present(&file, false, &mut tx)),
            // There is no browser here, so the page never answers.
            "two times Escape" => drop([(); 2].map(|()| display::presenting(app, &escape, &mut tx))),
            _ => {
                canvas_event(app, 2, "b.rs");
                _ = display::forget(app, ROOT);
                app.poll(0.1, &mut tx);
            }
        }
        assert!(display::presented(app).is_none(), "{ends}");
        assert!(!display::presenting(app, &other, &mut tx), "{ends}");
    }
}

#[test]
fn a_page_that_presents_does_not_hide_that_the_window_listens() {
    use ::editors::EditorsHost;
    let (mut app, _) = shows("a.excalidraw");
    // {"type":"excalidraw","elements":[]}
    arrives(&mut app, "eyJ0eXBlIjoiZXhjYWxpZHJhdyIsImVsZW1lbnRzIjpbXX0=");
    let tx = &mut Tx::default();
    app.voice.instead = Some("/there/is/none".into());
    voice_view::switch(&mut app, ROOT, tx);
    voice_view::hear_voice(&mut app, voice_wire::Tell::Microphone { open: true }, tx);
    assert!(app.present(&("/work".to_owned(), "a.excalidraw".to_owned()), true, tx));
    let mut drawn = host::draw(app, (1200.0, 800.0), draw);
    assert!(drawn.find("presents").is_some() && drawn.find("voice-sign").is_some());
    host::click(&mut drawn, "voice-sign-off");
    assert_eq!(drawn.state.voice.state.session(), None, "one click ends it, also here");
}

#[test]
fn a_list_in_json_opens_as_a_table_and_as_text_again() {
    let (app, _) = shows("a.json");
    let file = ("/work".to_owned(), "a.json".to_owned());
    let edits = |app: &App| ::display::DisplayHost::edits(app, &file);
    assert!(!edits(&app) && !is_open(&app, "a.json"), "JSON is text first");
    let mut drawn = host::draw(app, (1400.0, 800.0), draw);
    host::click(&mut drawn, "other-/work/a.json");
    assert!(edits(&drawn.state));
    ::display::DisplayHost::edit(&mut drawn.state, &file, &mut Tx::default());
    assert!(is_open(&drawn.state, "a.json"));
    drawn.frame(1.0 / 60.0);
    assert!(host::words(&mut drawn).contains("Source"));
    host::click(&mut drawn, "other-/work/a.json");
    assert!(!edits(&drawn.state));
    // Two would save it otherwise, and the page of the table would stand over the text.
    drawn.state.poll(1.0, &mut Tx::default());
    assert!(!is_open(&drawn.state, "a.json"));
    let other = ("/work".to_owned(), "a.rs".to_owned());
    assert!(::display::DisplayHost::other(&drawn.state, &other).is_none());
}

// Pointing at the display

/// A capture with a picture and no marks, made in the open conversation.
fn capture() -> ::pointing::Pointed {
    let png = rune::encode_png_rgba8(1, 1, &[1, 2, 3, 255]).unwrap();
    let pixels = rune::Pixels::from_rgba(1, 1, vec![1, 2, 3, 255]);
    let picture = ::pointing::Picture { name: "capture-1.png".into(), png: png.into(), pixels, size: [1, 1] };
    ::pointing::Pointed {
        id: "one".into(),
        said: "This is too dark.".into(),
        silent: None,
        start: Some(now_ms()),
        length: 0,
        surface: ::pointing::Surface::Elsewhere(::pointing::Why::WholeScreen),
        marks: Vec::new(),
        pictures: vec![picture],
        missing: Vec::new(),
        sent: false,
    }
}

fn draw(s: &App, cx: &mut rune::Cx<App>) -> rune::El {
    crate::view::view(s, cx)
}

/// Nothing is drawn while nothing changes, and a click after that isn't one right after the last change.
#[test]
fn the_clock_goes_on_while_nothing_is_drawn() {
    let mut app = app();
    app.poll(7.0, &mut Tx::default());
    std::thread::sleep(Duration::from_millis(60));
    assert!((7.06..8.0).contains(&app.clock()), "{}", app.clock());
}

#[test]
fn a_capture_becomes_a_draft_only_when_the_user_adds_it() {
    let (mut app, asked) = asking();
    exists(&mut app);
    app.poll(0.0, &mut Tx::default());
    asked.take(&app.agents);
    ::pointing::take_in(&mut app, capture());
    app.poll(1.0, &mut Tx::default());
    app.frame = (2.0, Instant::now());
    assert!(app.writing().is_empty());
    let mut drawn = host::draw(app, (1200.0, 800.0), draw);
    host::click(&mut drawn, "capture-add");
    let app = &drawn.state;
    assert!(app.writing().edit.text.starts_with("This is too dark."), "{}", app.writing().edit.text);
    assert_eq!(app.writing().files.len(), 1);
    assert!(!app.writing().sending(), "only the user sends");
}

#[test]
fn a_capture_of_a_deleted_conversation_waits_in_the_one_that_is_open_then() {
    let mut app = app();
    exists(&mut app);
    app.poll(0.0, &mut Tx::default());
    ::pointing::take_in(&mut app, capture());
    delete(&mut app, ROOT);
    app.poll(1.0, &mut Tx::default());
    app.poll(2.0, &mut Tx::default());
    assert_ne!(app.here(), ROOT);
    let mut drawn = host::draw(app, (1200.0, 800.0), draw);
    assert!(host::words(&mut drawn).contains("The conversation it was made in was deleted."));
    host::click(&mut drawn, "capture-add");
    assert!(drawn.state.writing().edit.text.starts_with("This is too dark."));
}

#[test]
fn what_lies_over_the_window_keeps_marks_from_a_place() {
    let app = app();
    let mut drawn = host::draw(app, (1200.0, 800.0), draw);
    assert!(drawn.state.display.hidden.get(), "an empty one is closed");
    host::click(&mut drawn, "show-display");
    drawn.frame(1.0 / 60.0);
    assert_eq!((drawn.state.display.window.get(), drawn.state.display.hidden.get()), (Some([1200.0, 800.0]), false));
    drawn.update(|app, tx| ::projects::open_finder(app, ::projects::Mode::Commands, tx));
    drawn.frame(1.0 / 60.0);
    assert!(drawn.state.display.hidden.get());
    // A window with room for one column shows the chat.
    let narrow = host::draw(self::app(), (700.0, 800.0), draw);
    assert!(narrow.state.display.hidden.get());
}

#[test]
fn a_pdf_on_the_display_is_opened_by_its_part() {
    use ::display::{DisplayHost, Drawn, Raw};
    use pdf::PdfHost;

    let mut app = app();
    assert!(app.draws("docs/Guide.PDF") && !app.draws("docs/pdf.md"));
    let file = ("/work".to_owned(), "docs/guide.pdf".to_owned());
    let bytes: std::sync::Arc<[u8]> = b"%PDF-1.7".as_slice().into();
    for content in [Raw::Text("%PDF-1.7"), Raw::Bytes(&bytes)] {
        let version = u64::from(matches!(content, Raw::Bytes(_)));
        app.draw(Drawn { key: "tab-1".into(), session: ROOT, file: &file, content, version, from: "" });
        crate::parts::display::poll(&mut app, &mut Tx::default());
        let key = |tab: &str| pdf::key_of(tab, ROOT, "/work", "docs/guide.pdf");
        assert!(app.pdf(&key("tab-1")).is_some() && app.pdf_mut(&key("tab-2")).is_none());
    }

    // The first tab of another project has a file with the same path.
    let two = ("/two".to_owned(), file.1.clone());
    let key = |folder: &str| pdf::key_of("tab-1", ROOT, folder, "docs/guide.pdf");
    let content = Raw::Bytes(&bytes);
    app.draw(Drawn { key: "tab-1".into(), session: ROOT, file: &two, content, version: 1, from: "" });
    assert!(app.pdf(&key("/two")).is_none(), "it isn't the one that is open");
    crate::parts::display::poll(&mut app, &mut Tx::default());
    assert!(app.pdf(&key("/two")).is_some() && app.pdf(&key("/work")).is_some());
}

// Duels

#[test]
fn nothing_in_the_window_names_the_model_of_an_attempt() {
    let mut app = asking_in("/work", true).0;
    let attempt = json!({
        "id": "ses_duel_a", "title": "Attempt A: Light it", "location": {"directory": "/work"},
        "model": {"providerID": "pond", "id": "heron-2"}, "cost": 1.25, "agent": "builder",
        "time": {"created": 1, "updated": 9, "busy": 2, "idle": 9}, "outcome": "succeeded"
    });
    arrive(&mut app, vec![session(ROOT, None, "/work", 1), parse_session(&attempt)]);
    let known = app.store.session("ses_duel_a").expect("it is in the store");
    assert_eq!((&known.model, known.cost, known.idle), (&None, 0.0, None));
    let mut shown = String::new();
    for place in [Place::Home, Place::Usage, Place::Session("ses_duel_a".into())] {
        app.go(place, &mut Tx::default());
        listen(&mut app);
        let mut drawn = host::draw(app, (1200.0, 1600.0), crate::view::view);
        shown += &host::words(&mut drawn);
        app = drawn.state;
    }
    assert!(shown.contains("Attempt A: Light it"), "{shown}");
    assert!(!shown.to_lowercase().contains("heron") && !shown.contains("pond") && !shown.contains("1.25"), "{shown}");
    assert!(!app.writes(), "who writes to an attempt would choose its model");
}

/// The overview is asked for while the window shows Home, kept in `window.json`, and says by itself what went wrong.
#[test]
fn the_overview_is_written_while_the_user_looks_at_home() {
    use types::tracker::{Author, Content, Project, ProjectState, Report, Update as Tracked, sample};
    let (mut app, asked) = asking_in("/work", true);
    arrive(&mut app, vec![session(ROOT, None, "/work", 1)]);
    app.store.apply(Update::Limits(Vec::new()));
    let project = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let report = Report {
        project: "project_1".into(),
        now: "The lamp turns.".into(),
        waits: String::new(),
        next: String::new(),
    };
    let records = vec![
        sample("project_1", Author::User, 1, Content::Project(project)),
        sample("report_1", Author::Agent(ROOT.into()), 2, Content::Report(report)),
    ];
    app.store.records.apply(Tracked::All(records.clone()));
    overview::hear_tracker(&mut app, &Tracked::All(records), &mut Tx::default());

    app.poll(0.0, &mut Tx::default());
    asked.take(&app.agents);
    app.poll(5.0, &mut Tx::default());
    assert!(asked.has(&app.agents, "other call"));
    let refused = |ticket| Update::Refused { ticket, why: types::Refusal::Failed("Usage limit reached".into()) };
    let waits = |app: &App| (0..1000).map(Ticket).find(|ticket| overview::shows_itself(app, &refused(*ticket)));
    let model = ModelChoice { provider: "standin".into(), id: "standin".into(), effort: None };
    let ticket = waits(&app).expect("the window asked with which model the report was written");
    app.hear(&Update::RanWith { ticket, model: Some(model) }, &mut Tx::default());
    app.poll(6.0, &mut Tx::default());
    let ticket = waits(&app);
    app.hear(&refused(ticket.expect("a model was asked")), &mut Tx::default());
    assert_eq!(app.problem, None, "it stands in the overview");
    let kept = Kept::read(app.kept.folder().to_owned()).unwrap();
    assert_eq!(kept.part(::overview::PART).unwrap()["failed"]["project_1"]["why"], "Usage limit reached");
}

/// A killed team takes its server along, and the next one has another password.
#[test]
fn a_window_whose_team_ended_says_so_and_whether_there_is_another_one() {
    let mut app = app();
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let control = folder.join("control.sock");
    app.problem = Some("Kept.".into());
    app.opened_by(Some(crate::team::Team::gone(control.clone())), Some("No secrets.".into()));
    assert_eq!(
        (app.problem.as_deref(), &*app.earlier),
        (Some("No secrets."), &["Kept.".to_owned()][..]),
        "neither hides the other"
    );
    let tx = &mut Tx::default();
    app.poll(10.0, tx);
    assert!(app.trouble().is_empty(), "nobody looks while its server is there");
    app.store.apply(Update::Offline("GET /api/event: status 401".into()));
    assert!(app.poll(20.0, tx));
    let [said] = &app.trouble()[..] else { panic!("{:?}", app.trouble()) };
    assert!(said.contains("The team ended") && said.contains("can still be copied"), "{said}");
    let team = std::os::unix::net::UnixListener::bind(&control).unwrap();
    assert!(!app.poll(21.0, tx), "it doesn't look all the time");
    assert!(app.poll(22.0, tx));
    assert!(app.trouble()[0].contains("started again") && app.trouble().len() == 1);
    drop(team);
    std::fs::remove_dir_all(folder).unwrap();
}

// What is typed on the display, when the window crashes

fn copies(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let list = |folder: &std::path::Path| -> Vec<std::path::PathBuf> {
        std::fs::read_dir(folder).map_or_else(|_| Vec::new(), |all| all.map(|one| one.unwrap().path()).collect())
    };
    let files = list(&folder.join("unsaved")).into_iter().flat_map(|window| list(&window));
    files.filter(|file| file.extension().is_some_and(|end| end == "json")).collect()
}

/// Waits for the thread that writes. The limit is only for a test that would never end.
fn until(is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < Duration::from_secs(30), "it didn't happen");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Draws on from `at` until `is_so`.
fn within(app: &mut App, at: f64, mut is_so: impl FnMut(&App) -> bool) {
    let start = Instant::now();
    loop {
        let passed = start.elapsed().as_secs_f64();
        app.poll(at + passed, &mut Tx::default());
        if is_so(app) {
            return;
        }
        assert!(passed < 30.0, "it didn't happen: {:?}", app.problem);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether one of the copies has these words.
fn copied(folder: &std::path::Path, words: &str) -> bool {
    copies(folder).iter().any(|file| std::fs::read_to_string(file).is_ok_and(|text| text.contains(words)))
}

/// The window is gone without having closed.
fn crash(mut app: App) -> std::path::PathBuf {
    app.crash.ends_with_the_process();
    app.kept.folder().to_owned()
}

/// The next window of `folder`, with a connection.
fn next_window(folder: &std::path::Path) -> App {
    let mut app = window_with(Conversation::New(ROOT.into()), Kept::read(folder.to_owned()).unwrap());
    hear(&mut app, Incoming::Opened);
    app.poll(0.0, &mut Tx::default());
    app
}

/// `file` is open with "one", and `text` was typed over it.
fn typed_in(file: &str, text: &str) -> (App, std::path::PathBuf) {
    let (mut app, _) = shows(file);
    arrives(&mut app, "b25lCg==");
    app.poll(0.0, &mut Tx::default());
    edited(&mut app, file).change(text.into(), 1, 0.0);
    let folder = app.kept.folder().to_owned();
    (app, folder)
}

#[test]
fn what_was_typed_a_second_before_a_crash_is_in_the_next_window() {
    let start = Instant::now();
    let (mut app, folder) = typed_in("a.md", "one\ntwo\n");
    // Nothing else happens, and the window wakes when it asked for it. How long the disk takes then is another matter.
    let left = crate::crash::left(&app).expect("it looks again by itself");
    // The test begins the window's time anew several times, so what it took so far can come on top.
    assert!(left <= 0.75 + start.elapsed().as_secs_f64(), "{left}");
    app.poll(app.clock() + left, &mut Tx::default());
    until(|| copied(&folder, "one\\ntwo"));
    crash(app);
    let mut next = next_window(&folder);
    assert_eq!(edited(&mut next, "a.md").text(), "one\ntwo\n");
    // The file is as it was, so what was typed is written, and then the copy goes.
    arrives(&mut next, "b25lCg==");
    let own = |folder: &std::path::Path| std::fs::read_dir(folder.join("unsaved")).unwrap().count();
    within(&mut next, 1.0, |_| own(&folder) == 1);
    answer_all(&mut next, |ticket| Update::Written { ticket, version: "2".into() });
    within(&mut next, 3.0, |_| copies(&folder).is_empty());
    assert!(next.problem.is_none() && !is_open(&next, "a.md"), "it is saved, and no tab has it");
    next.quit();
    assert_eq!(own(&folder), 0);
}

/// Replies, corrections, answers and the like, by the part that has the field.
#[test]
fn what_is_written_in_fields_is_in_the_next_window_whether_this_one_closes_or_crashes() {
    use ::conversation::ConversationHost as _;
    let lefts = [
        (r#"conversation ["reply","ses_root","msg_1"]"#, "a reply"),
        (r#"conversation ["edit","ses_root","msg_1"]"#, "a correction"),
        (r#"approvals ["answer","ses_root","question_1","q1"]"#, "an answer"),
        (r#"duel ["goal","/work",""]"#, "a goal"),
    ];
    for closes in [true, false] {
        let mut app = app();
        exists(&mut app);
        let folder = app.kept.folder().to_owned();
        for (name, words) in lefts {
            let of: Value = serde_json::from_str(name.split_once(' ').unwrap().1).unwrap();
            crate::fields::take_over(&mut app, name, json!({"of": of, "words": words})).unwrap();
        }
        let written = crate::fields::written(&app, false);
        assert_eq!(written.len(), lefts.len());
        let left = crate::crash::left(&app).expect("it looks again by itself");
        app.poll(app.clock() + left, &mut Tx::default());
        if closes {
            app.quit();
        } else {
            until(|| lefts.iter().all(|(_, words)| copied(&folder, words)));
            crash(app);
        }
        let mut next = next_window(&folder);
        assert_eq!(crate::fields::written(&next, false), written, "closes: {closes}");
        // It lasts through the window after that, too, and there is one copy of each.
        next.quit();
        assert_eq!(copies(&folder).len(), lefts.len());
        let mut last = next_window(&folder);
        assert_eq!(crate::fields::written(&last, false), written, "closes: {closes}");
        // Two windows at once: the second one has nothing of the first.
        assert!(crate::fields::written(&next_window(&folder), false).is_empty());
        // What is emptied leaves nothing.
        *last.conversation_mut() = ::conversation::State::default();
        *::approvals::ApprovalsHost::approvals_mut(&mut last) = ::approvals::State::default();
        last.duels = ::duel::State::default();
        last.quit();
        assert!(copies(&folder).is_empty());
    }
}

/// Each of two windows has an answer to the same question, which the next one doesn't know yet.
#[test]
fn what_two_windows_left_in_the_same_field_is_all_there() {
    let folder = app().kept.folder().to_owned();
    let window = || next_window(&folder);
    let name = r#"approvals ["answer","ses_root","question_1","q1"]"#;
    let of = json!(["answer", "ses_root", "question_1", "q1"]);
    let mut both = [window(), window()];
    for (app, words) in both.iter_mut().zip(["the first", "the second"]) {
        crate::fields::take_over(app, name, json!({"of": of, "words": words})).unwrap();
    }
    both.into_iter().for_each(|mut app| app.quit());
    for _ in 0..2 {
        let mut next = window();
        let words = crate::fields::written(&next, false).into_values().map(|field| field.words).collect::<Vec<_>>();
        assert!(words.len() == 1 && words[0].contains("the first") && words[0].contains("the second"), "{words:?}");
        next.quit();
    }
}

/// Those that read a file whole. The other two write each change into the file at once.
#[test]
fn every_editor_gets_back_what_was_done_before_a_crash() {
    use base64::Engine as _;
    let whole = ::editors::EDITORS.iter().filter(|editor| editor.answers(std::path::Path::new("/work/a")).is_none());
    let mut names = Vec::new();
    for editor in whole {
        let file = format!("a{}", editor.endings()[0]);
        let (mut app, _) = shows(&file);
        let blank = editor.blank();
        arrives(&mut app, &base64::engine::general_purpose::STANDARD.encode(&blank));
        app.poll(0.0, &mut Tx::default());
        let turn = edited(&mut app, &file).turn();
        edited(&mut app, &file).change(format!("{blank}typed before the crash"), turn, 0.0);
        let folder = app.kept.folder().to_owned();
        within(&mut app, 0.0, |_| copied(&folder, "typed before the crash"));
        crash(app);
        let mut next = next_window(&folder);
        assert_eq!(edited(&mut next, &file).text(), format!("{blank}typed before the crash"), "{file}");
        names.push(editor.name());
    }
    assert_eq!(names, ["document", "whiteboard", "sheet", "presentation", "design"]);
}

#[test]
fn a_window_that_closes_leaves_what_was_typed_in_one_place_only() {
    let (mut app, folder) = typed_in("a.md", "one\ntwo\n");
    within(&mut app, 0.0, |_| copied(&folder, "two"));
    app.quit();
    assert!(copies(&folder).is_empty());
    let mut next = next_window(&folder);
    assert_eq!(edited(&mut next, "a.md").text(), "one\ntwo\n");
    // It crashes too, after it went on. The older text isn't asked about, and nothing is there twice.
    edited(&mut next, "a.md").change("one\ntwo\nthree\n".into(), 0, 0.0);
    within(&mut next, 1.0, |next| {
        copied(&folder, "three") && next.kept.part(::editors::UNSAVED).is_some_and(|kept| *kept == json!([]))
    });
    crash(next);
    let mut last = next_window(&folder);
    assert_eq!((last.problem.clone(), edited(&mut last, "a.md").text()), (None, "one\ntwo\nthree\n"));
}

/// A file of an editor, and one of the display itself.
#[test]
fn what_was_typed_in_a_deleted_file_is_there_after_a_crash_and_makes_no_file() {
    let gone = |app: &mut App, asked: &Asked| {
        asked.take(&app.agents);
        let why = types::Refusal::NoFile { why: "There is no such file.".into(), path: "a.md".into() };
        answer_all(app, |ticket| Update::Refused { ticket, why: why.clone() });
        app.poll(9.0, &mut Tx::default());
        let asks = asked.take(&app.agents);
        // Reading and writing are both called this.
        assert!(!asks.contains(&"other call".to_owned()), "nothing is written: {asks:?}");
    };
    let folder = crate::kept::tests::nowhere();
    let left = json!([{"directory": "/work", "path": "a.rs", "text": "code", "base": "", "version": "1"}]);
    let words = json!({"text": "words", "base": "", "version": "1", "unsure": null, "torn": null}).to_string();
    let mut before = Kept::read(folder.clone()).unwrap();
    before.keep(::display::PART, json!({"unsaved": left, "pages": {}})).unwrap();
    before.keep(::editors::UNSAVED, json!([{"directory": "/work", "path": "a.md", "left": words}])).unwrap();
    for _ in 0..3 {
        let (agents, asked) = opencode::testing::opencode();
        let (tracker, directory) = (Box::new(tracker::Nowhere::default()), "/work".into());
        let (conversation, kept) = (Conversation::New(ROOT.into()), Kept::read(folder.clone()).unwrap());
        let mut app =
            App::new(Launch { agents, tracker, directory, conversation, start: false, by_chance: false, kept });
        app.attach(std::sync::Arc::new(|| {}));
        hear(&mut app, Incoming::Opened);
        app.poll(0.0, &mut Tx::default());
        gone(&mut app, &asked);
        assert_eq!(edited(&mut app, "a.md").text(), "words");
        within(&mut app, 10.0, |_| copied(&folder, "\"words\"") && copied(&folder, "\"code\""));
        crash(app);
    }
}

#[test]
fn an_open_window_keeps_its_text_to_itself() {
    let (mut first, folder) = typed_in("a.md", "one\nfirst\n");
    within(&mut first, 0.0, |_| copied(&folder, "first"));
    let mut second = next_window(&folder);
    assert!(second.display.editors.state.file("/work", "a.md").is_none(), "the first one still has it");
    // Both typed in the same file, and both crash.
    canvas_event(&mut second, 1, "a.md");
    second.poll(0.0, &mut Tx::default());
    arrives(&mut second, "b25lCg==");
    second.poll(0.0, &mut Tx::default());
    edited(&mut second, "a.md").change("one\nsecond\n".into(), 1, 0.0);
    within(&mut second, 1.0, |_| copied(&folder, "second"));
    crash(second);
    // The first one still holds its folder.
    let mut third = next_window(&folder);
    assert_eq!(edited(&mut third, "a.md").text(), "one\nsecond\n");
    within(&mut third, 1.0, |_| std::fs::read_dir(folder.join("unsaved")).unwrap().count() == 2);
    crash(first);
    crash(third);
    let mut fourth = next_window(&folder);
    let has = edited(&mut fourth, "a.md").text().to_owned();
    assert!(fourth.problem.take().unwrap().contains("Two windows left something in a.md"));
    // One of the two is open, and the other one stays for the next window, whatever happens to this one.
    let other = if has.contains("second") { "first" } else { "second" };
    within(&mut fourth, 1.0, |_| copied(&folder, other) && copied(&folder, has.trim_start_matches("one\n").trim()));
    crash(fourth);
    let fifth = next_window(&folder);
    assert!(copied(&folder, "first") && copied(&folder, "second"));
    drop(fifth);
}

#[test]
fn a_file_without_an_editor_is_copied_too() {
    let mut app = app();
    let left = json!([{"directory": "/work", "path": "a.rs", "text": "mine", "base": "", "version": "1"}]);
    app.keep(::display::PART, json!({"unsaved": left, "pages": {}}));
    hear(&mut app, Incoming::Opened);
    let folder = app.kept.folder().to_owned();
    // What an earlier window kept goes once there is a copy.
    within(&mut app, 0.0, |app| {
        copied(&folder, "mine") && app.kept.part(::display::PART).is_some_and(|kept| kept["unsaved"] == json!([]))
    });
    crash(app);
    let mut next = next_window(&folder);
    next.quit();
    assert_eq!(next.kept.part(::display::PART).unwrap()["unsaved"], left);
    assert!(copies(&folder).is_empty());
}

#[test]
fn a_disk_that_takes_nothing_is_said_for_as_long_as_it_is_so() {
    let (mut app, folder) = typed_in("a.md", "one\ntwo\n");
    // Nothing can be made below a file.
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("unsaved"), "").unwrap();
    let says = |app: &App| {
        app.chat_trouble().iter().any(|said| said.contains("What you type isn't kept for the next time now"))
    };
    within(&mut app, 0.0, says);
    // Whatever else goes wrong meanwhile.
    app.hear(
        &Update::Refused { ticket: Ticket(1), why: types::Refusal::Failed("It isn't running.".into()) },
        &mut Tx::default(),
    );
    assert!(app.problem.is_some() && says(&app));
    app.quit();
    assert!(app.kept.part(::editors::UNSAVED).unwrap()[0]["left"].as_str().unwrap().contains("two"));
}

/// A reply that is half written has only its copy, and that can't be made.
#[test]
fn a_window_asks_before_it_closes_with_a_field_that_has_no_copy() {
    let mut app = app();
    exists(&mut app);
    let folder = app.kept.folder().to_owned();
    std::fs::create_dir_all(&folder).unwrap();
    // Nothing can be made below a file.
    std::fs::write(folder.join("unsaved"), "").unwrap();
    let name = r#"conversation ["reply","ses_root","msg_1"]"#;
    let reply = json!({"of": ["reply", "ses_root", "msg_1"], "words": "half a reply"});
    crate::fields::take_over(&mut app, name, reply).unwrap();
    within(&mut app, 0.0, |app| crate::crash::unkept(app).is_some());
    assert_eq!(closing::asked(&mut app, &mut Tx::default()), rune::CloseResponse::Defer);
    assert!(matches!(app.leaves, Some(closing::Leaves::Unkept(_))));
}

/// Somebody pastes a few screenshots, and closes the window before they send them.
#[test]
fn pasted_pictures_are_there_in_the_next_window_however_large_they_are() {
    let mut app = app();
    exists(&mut app);
    let folder = app.kept.folder().to_owned();
    let tx = &mut Tx::default();
    let picture = |name: &str, size: usize| types::Attachment {
        name: name.into(),
        mime: "image/png".into(),
        data: Some(name[..1].repeat(size)),
    };
    let all = [picture("A.png", 7 << 20), picture("B.png", 9 << 20), picture("C.png", 100)];
    let files = |app: &App| -> Vec<types::Attachment> {
        app.text_box.state.draft(ROOT).unwrap().files.iter().map(|file| file.file.clone()).collect()
    };
    let there = || {
        let all = std::fs::read_dir(&folder).unwrap().map(|file| file.unwrap());
        all.filter(|file| file.file_name().to_string_lossy().starts_with("draft-")).collect::<Vec<_>>()
    };
    for file in &all {
        text_box::insert(&mut app, ROOT, host::Insert::Attachment(file.clone()), tx);
    }
    text_box::save(&mut app);
    assert_eq!(there().len(), 2);
    let written = |file: &std::fs::DirEntry| file.metadata().unwrap().modified().unwrap();
    let before: Vec<_> = there().iter().map(written).collect();
    // Each word that is typed writes the drafts again, and no picture.
    text_box::insert(&mut app, ROOT, host::Insert::Text("See these.".into()), tx);
    text_box::save(&mut app);
    assert_eq!(there().iter().map(written).collect::<Vec<_>>(), before);
    assert!(std::fs::metadata(folder.join("window.json")).unwrap().len() < 10_000);
    app.quit();

    let after = |app: App| window_with(Conversation::New(ROOT.into()), as_if_it_crashed(app));
    let mut next = after(app);
    assert_eq!((files(&next), next.problem.take()), (all.to_vec(), None));
    next.text_box.state.remove(ROOT);
    text_box::save(&mut next);
    assert!(there().is_empty(), "nobody has them any more");
    next.text_box.state.insert(Draft::new(ROOT.into(), "/work".into()));

    // One that is gone is named.
    text_box::insert(&mut next, ROOT, host::Insert::Attachment(all[0].clone()), tx);
    text_box::save(&mut next);
    there().iter().for_each(|file| std::fs::remove_file(file.path()).unwrap());
    let mut last = after(next);
    assert!(files(&last).is_empty());
    assert!(last.problem.take().is_some_and(|said| said.contains("A.png")));
}

/// The words come back in any case, and the picture as soon as it can be read.
#[test]
fn a_window_that_opens_keeps_a_picture_that_can_not_be_read_yet() {
    let mut app = app();
    exists(&mut app);
    let data = Some("A".repeat(5 << 20));
    let picture = types::Attachment { name: "A.png".into(), mime: "image/png".into(), data };
    app.writing_mut().edit = TextEdit::new("See this.");
    text_box::insert(&mut app, ROOT, host::Insert::Attachment(picture.clone()), &mut Tx::default());
    text_box::save(&mut app);
    let kept = std::fs::read_dir(app.kept.folder()).unwrap().map(|file| file.unwrap());
    let file = { kept }.find(|file| file.file_name().to_string_lossy().starts_with("draft-")).unwrap().path();
    let away = file.with_extension("away");
    std::fs::rename(&file, &away).unwrap();
    std::fs::create_dir(&file).unwrap();
    app.quit();
    // Twice, because the first of them keeps it anew.
    let next = window_with(Conversation::New(ROOT.into()), as_if_it_crashed(app));
    let next = window_with(Conversation::New(ROOT.into()), as_if_it_crashed(next));
    let content = |app: &App| {
        let draft = app.text_box.state.draft(ROOT).unwrap();
        assert_eq!((draft.edit.text.as_str(), draft.files.len()), ("See this.", 1));
        draft.files[0].data.clone()
    };
    assert_eq!((content(&next), next.problem.clone()), (None, None));
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(&away, &file).unwrap();
    let mut next = next;
    [1.0, 20.0].into_iter().for_each(|now| _ = next.poll(now, &mut Tx::default()));
    assert!(content(&next) == picture.data);
}

/// Ctrl+S, and again in the empty text box.
#[test]
fn a_draft_with_large_pictures_can_be_saved_for_later() {
    let mut app = app();
    exists(&mut app);
    let folder = app.kept.folder().to_owned();
    let data = Some("A".repeat(5 << 20));
    let picture = types::Attachment { name: "A.png".into(), mime: "image/png".into(), data };
    text_box::insert(&mut app, ROOT, host::Insert::Attachment(picture.clone()), &mut Tx::default());
    app.page = Page::Talk;
    app.writing_mut().edit.focused = true;
    let mut drawn = host::draw(app, (1400.0, 900.0), crate::view::view);
    let mut save_for_later = || {
        let key = rune::KeyEvent { key: rune::Key::Command('s'), mods: rune::Mods { ctrl: true, ..rune::Mods::NONE } };
        drawn.key(key.clone());
        drawn.key_up(key);
        drawn.frame(1.0);
        let kept = drawn.state.kept.part("text-box").map(Value::to_string).unwrap_or_default();
        let in_it = kept.contains("draft-") && kept.len() < 10_000;
        let files = &drawn.state.text_box.state.draft(ROOT).unwrap().files;
        (files.iter().map(|file| file.file.clone()).collect::<Vec<_>>(), in_it, drawn.state.problem.clone())
    };
    assert_eq!(save_for_later(), (Vec::new(), true, None));
    let (files, _, problem) = save_for_later();
    assert_eq!((files, problem), (vec![picture.clone()], None));
    // Nobody needs the file for a moment. With the next save the draft has it again.
    text_box::save(&mut drawn.state);
    let kept = Kept::read(folder).unwrap().part("text-box").unwrap().to_string();
    let name = &kept[kept.find("draft-").unwrap()..][..74];
    assert!(drawn.state.kept.kept_file(name).unwrap().is_some());

    // The words come back without the picture, when that is gone or isn't what was kept.
    for broken in [false, true] {
        drawn.state.problem = None;
        drawn.state.text_box.state.remove(ROOT);
        let mut draft = Draft::new(ROOT.into(), "/work".into());
        (draft.edit, draft.edit.focused) = (TextEdit::new("See this."), true);
        drawn.state.text_box.state.insert(draft);
        text_box::insert(&mut drawn.state, ROOT, host::Insert::Attachment(picture.clone()), &mut Tx::default());
        let press = |drawn: &mut rune::Runtime<App>| {
            let key =
                rune::KeyEvent { key: rune::Key::Command('s'), mods: rune::Mods { ctrl: true, ..rune::Mods::NONE } };
            drawn.key(key.clone());
            drawn.key_up(key);
            drawn.frame(1.0);
        };
        press(&mut drawn);
        let file = std::fs::read_dir(drawn.state.kept.folder()).unwrap().map(|file| file.unwrap());
        let file = { file }.find(|file| file.file_name().to_string_lossy().starts_with("draft-")).unwrap().path();
        // What can't be read for a moment isn't lost.
        let away = file.with_extension("away");
        std::fs::rename(&file, &away).unwrap();
        std::fs::create_dir(&file).unwrap();
        press(&mut drawn);
        let content = |drawn: &rune::Runtime<App>| {
            let draft = drawn.state.text_box.state.draft(ROOT).unwrap();
            assert_eq!((draft.edit.text.as_str(), draft.files.len()), ("See this.", 1));
            draft.files[0].data.clone()
        };
        assert_eq!(content(&drawn), None);
        assert!(host::words(&mut drawn).contains("can't be read now"));
        let kept = drawn.state.kept.part("text-box").unwrap();
        assert_eq!(kept["aside"].as_object().map_or(0, |aside| aside.len()), 0, "it is there once");
        assert!(kept.to_string().contains(file.file_name().unwrap().to_str().unwrap()), "or its file would go");
        // It doesn't go out without the picture.
        drawn.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE });
        drawn.frame(1.0);
        assert_eq!(content(&drawn), None);
        assert!(drawn.state.problem.take().is_some_and(|said| said.starts_with("A.png can't be read now.")));
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&away, &file).unwrap();
        let later = if broken { 200.0 } else { 100.0 };
        [later, later + 20.0].into_iter().for_each(|now| drawn.update(|s, tx| _ = s.poll(now, tx)));
        assert!(content(&drawn) == picture.data, "it is read as soon as it can be");
        press(&mut drawn);

        if broken {
            std::fs::write(&file, "A").unwrap()
        } else {
            std::fs::remove_file(&file).unwrap()
        }
        press(&mut drawn);
        let draft = drawn.state.text_box.state.draft(ROOT).unwrap();
        assert_eq!((draft.edit.text.as_str(), draft.files.len()), ("See this.", 0), "{broken}");
        assert!(drawn.state.problem.as_ref().is_some_and(|said| said.contains("A.png")), "{broken}");
    }
}

#[test]
fn a_window_that_somebody_comes_to_has_what_they_changed_in_another_one() {
    let mut app = app();
    let folder = app.kept.folder().to_owned();
    host::Host::keep(&mut app, "projects", json!({"order": [["/a"], ["/b"]]}));
    let mut other = next_window(&folder);
    let settings = Settings { go_on: false, colors: types::Colors::Lighter, ..Settings::default() };
    host::Host::change_settings(&mut other, settings.clone());
    host::Host::keep(&mut other, "projects", json!({"swapped": true}));
    app.looks(false);
    assert_ne!(app.kept.settings(), &settings);
    app.looks(true);
    assert_eq!(app.kept.settings(), &settings);
    assert_eq!(app.kept.part("projects").unwrap()["swapped"], true);
    assert_eq!(app.agents.goes_on(), Some(false), "the adapter of this window hears it too");
}

/// The text box writes only the drafts that changed since the last time.
#[test]
fn a_draft_is_kept_when_the_file_broke_while_the_window_was_open() {
    for something_is_written in [true, false] {
        let mut app = app();
        exists(&mut app);
        let folder = app.kept.folder().to_owned();
        let tx = &mut Tx::default();
        for words in ["first words", "and the last words"] {
            text_box::insert(&mut app, ROOT, host::Insert::Text(words.into()), tx);
            text_box::save(&mut app);
        }
        std::fs::write(folder.join("window.json"), "").unwrap();
        if something_is_written {
            host::Host::keep(&mut app, "projects", json!({"swapped": true}));
        }
        assert_eq!(closing::asked(&mut app, tx), rune::CloseResponse::Close);
        app.quit();
        let kept = Kept::read(folder).unwrap();
        assert_eq!(kept.problem, None, "it is right already");
        let kept = kept.part("text-box").unwrap().to_string();
        assert!(kept.contains("first words") && kept.contains("and the last words"), "{kept}");
    }
}

#[test]
fn a_window_that_closes_and_cannot_keep_its_text_leaves_the_copy() {
    let (mut app, folder) = typed_in("a.md", "one\ntwo\n");
    within(&mut app, 0.0, |_| copied(&folder, "two"));
    // A folder stands where the file would be.
    let file = folder.join("window.json");
    let before = std::fs::read(&file).ok();
    std::fs::remove_file(&file).ok();
    std::fs::create_dir(&file).unwrap();
    app.quit();
    assert!(copied(&folder, "two"), "nobody else has it");
    drop(app);
    std::fs::remove_dir(&file).unwrap();
    before.into_iter().for_each(|before| std::fs::write(&file, before).unwrap());
    assert_eq!(edited(&mut next_window(&folder), "a.md").text(), "one\ntwo\n");
}

#[test]
fn a_copy_comes_before_what_an_earlier_window_kept() {
    let (mut app, folder) = typed_in("a.md", "one\nnewer\n");
    within(&mut app, 0.0, |_| copied(&folder, "newer"));
    crash(app);
    let older = json!({"text": "one\nolder\n", "base": "one\n", "version": "1", "unsure": null, "torn": null});
    let older = json!([{"directory": "/work", "path": "a.md", "left": older.to_string()}]);
    Kept::read(folder.clone()).unwrap().keep(::editors::UNSAVED, older).unwrap();
    let mut next = next_window(&folder);
    assert_eq!(edited(&mut next, "a.md").text(), "one\nnewer\n");
    within(&mut next, 1.0, |_| copied(&folder, "older") && copied(&folder, "newer"));
}

#[test]
fn a_copy_that_nobody_can_read_stays() {
    let folder = crate::kept::tests::nowhere();
    let window = folder.join("unsaved/1-1");
    std::fs::create_dir_all(&window).unwrap();
    std::fs::write(window.join("odd.json"), "{").unwrap();
    std::fs::write(window.join("newer.json"), r#"{"name": "drawing 1", "what": 1}"#).unwrap();
    let mut app = next_window(&folder);
    let said = app.problem.take().unwrap();
    assert!(said.contains("odd.json") && said.contains("nobody knows \"drawing 1\""), "{said}");
    std::thread::sleep(Duration::from_millis(100));
    app.quit();
    assert_eq!(copies(&folder).len(), 2);
}

#[test]
fn what_was_open_in_a_page_is_there_after_a_crash_and_after_closing() {
    use std::io::{Read as _, Write as _};
    let (mut app, _) = shows("a.sheet.json");
    let sheet = ::editors::editor("a.sheet.json").unwrap().blank();
    let base64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, sheet);
    arrives(&mut app, &base64);
    app.poll(0.0, &mut Tx::default());
    // As the page does.
    let address = app.display.editors.state.address("/work", "a.sheet.json").expect("it has a page").to_owned();
    let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let post = |to: &str, body: &str| {
        let mut stream = std::net::TcpStream::connect(host).unwrap();
        let length = body.len();
        write!(stream, "POST /{path}{to} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {length}\r\n\r\n{body}").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 20"), "{answer}");
    };
    post("open", "");
    post("words?viewer=1", r#"[{"where": "cell B4", "text": "half a number"}]"#);
    let folder = app.kept.folder().to_owned();
    within(&mut app, 0.0, |_| copied(&folder, "half a number"));
    crash(app);
    let mut next = next_window(&folder);
    assert!(next.problem.take().is_some_and(|said| said.contains("a.sheet.json")));
    // Also when the file is gone and no tab has it.
    assert_eq!(::display::DisplayHost::left(&next, "/work"), ["a.sheet.json"]);
    within(&mut next, 1.0, |_| copied(&folder, "half a number"));
    next.quit();
    assert!(copies(&folder).is_empty());
    let last = next_window(&folder);
    let left = ::editors::words::to_keep(&last.display.editors.state);
    assert_eq!((&left[0]["where"], &left[0]["text"]), (&json!("cell B4"), &json!("half a number")));
}

/// Whoever keeps a new file, its tab stays the same one and gets the new path.
#[test]
fn words_that_were_open_in_a_new_file_go_with_it_when_it_is_kept() {
    let (new, kept) = (".projectile/new/Sheet.sheet.json", "Sheet.sheet.json");
    let where_they_are = |app: &App| {
        let left = ::editors::words::to_keep(&app.display.editors.state);
        left.as_array().unwrap().iter().map(|one| one["path"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let left = json!([{"directory": "/work", "path": new, "where": "cell B4", "text": "half a number", "was": 0}]);
    let mut app = self::app();
    app.keep(::editors::words::OPEN, left);
    hear(&mut app, Incoming::Opened);
    arrive(&mut app, vec![session(ROOT, None, "/work", 1)]);
    canvas_event(&mut app, 1, new);
    app.poll(0.0, &mut Tx::default());
    assert_eq!(where_they_are(&app), [new]);
    canvas_event(&mut app, 2, kept);
    app.poll(0.1, &mut Tx::default());
    assert_eq!(where_they_are(&app), [kept]);
    let folder = app.kept.folder().to_owned();
    within(&mut app, 1.0, |_| copied(&folder, "half a number") && !copied(&folder, new));

    // Another file under the old name has nothing of it, and what is open in that one stays there.
    canvas_event(&mut app, 3, new);
    app.poll(9.0, &mut Tx::default());
    let place = ("/work".to_owned(), new.to_owned());
    let words = ::editors::words::Words { place: "cell A1".into(), text: "of another file".into() };
    ::editors::words::found(&mut app.display.editors.state, &place, vec![words]);
    assert_eq!(where_they_are(&app), [kept, new]);
}

/// Its window was closed or crashed during the move, or an agent kept it while no window was open.
#[test]
fn words_find_a_new_file_that_was_kept_while_no_window_was_open() {
    let (new, kept) = (".projectile/new/Sheet.sheet.json", "Sheet.sheet.json");
    let (before, _) = shows(new);
    let folder = before.kept.folder().to_owned();
    drop(before);
    let left = json!([{"directory": "/work", "path": new, "where": "cell B4", "text": "half a number", "was": 0}]);
    Kept::read(folder.clone()).unwrap().keep(::editors::words::OPEN, left).unwrap();
    let path = |app: &App| ::editors::words::to_keep(&app.display.editors.state)[0]["path"].clone();
    // The first one doesn't get to see the display.
    let mut blind = next_window(&folder);
    blind.poll(0.0, &mut Tx::default());
    assert_eq!(path(&blind), new);
    blind.quit();
    drop(blind);
    let mut app = next_window(&folder);
    canvas_event(&mut app, 2, kept);
    app.poll(0.1, &mut Tx::default());
    assert_eq!(path(&app), kept);
    assert_eq!(app.kept("editors-new"), Some(&json!({})), "nothing stays of what is done");
}

/// An agent can keep a file while somebody types in it. Its page is gone after the move.
#[test]
fn words_of_a_page_that_goes_after_the_move_belong_to_the_file_in_its_new_place() {
    let (new, kept) = (".projectile/new/Sheet.sheet.json", "Sheet.sheet.json");
    let (mut app, _) = shows(new);
    canvas_event(&mut app, 2, kept);
    app.poll(0.1, &mut Tx::default());
    let words = ::editors::words::Words { place: "cell B4".into(), text: "half a number".into() };
    ::editors::words::found(&mut app.display.editors.state, &("/work".into(), new.into()), vec![words]);
    assert_eq!(::editors::words::to_keep(&app.display.editors.state)[0]["path"], kept);
}

/// The page of an empty display asks by itself how much has changed. Nobody asked for that, such as where there is no Git.
#[test]
fn what_the_empty_display_asks_for_by_itself_fails_quietly() {
    let (mut app, asked) = asking();
    hear(&mut app, Incoming::Opened);
    arrive(&mut app, vec![session(ROOT, None, "/work", 1)]);
    let canvas = json!({"revision": 1, "next": 1, "sides": [], "front": 0, "ratio": 0.5});
    event(&mut app, CHANGED, json!({"session": ROOT, "canvas": canvas}));
    asked.take(&app.agents);
    app.poll(0.0, &mut Tx::default());
    let refused = |ticket| Update::Refused { ticket: Ticket(ticket), why: types::Refusal::Failed("no Git".into()) };
    let quiet: Vec<u64> = (1..200).filter(|ticket| display::shows_itself(&app, &refused(*ticket))).collect();
    assert!(!quiet.is_empty());
    app.problem = None;
    quiet.into_iter().for_each(|ticket| app.hear(&refused(ticket), &mut Tx::default()));
    assert_eq!(app.problem, None);
    // What is temporary is looked at once more when the page comes, and not only every ten minutes.
    let trash = |asked: &Asked, app: &App| asked.take(&app.agents).iter().filter(|one| one.contains("trash")).count();
    trash(&asked, &app);
    canvas_event(&mut app, 2, "b.rs");
    app.poll(1.0, &mut Tx::default());
    assert_eq!(trash(&asked, &app), 0);
    event(
        &mut app,
        CHANGED,
        json!({"session": ROOT, "canvas": {"revision": 3, "next": 2, "sides": [], "front": 0, "ratio": 0.5}}),
    );
    app.poll(2.0, &mut Tx::default());
    app.poll(3.0, &mut Tx::default());
    assert_eq!(trash(&asked, &app), 1);
}

/// The file is read again after its last save, and "Keep" can move it before that. It isn't lost, so nothing says so.
#[test]
fn a_file_that_was_kept_while_it_was_read_isn_t_said_to_be_gone() {
    let (new, kept) = (".projectile/new/Sheet.sheet.json", "Sheet.sheet.json");
    let (mut app, _) = shows(new);
    let gone = |ticket| {
        let why = types::Refusal::NoFile { why: format!("There is no file {new}."), path: new.into() };
        Update::Refused { ticket: Ticket(ticket), why }
    };
    let asked: Vec<u64> = (1..200).filter(|ticket| display::shows_itself(&app, &gone(*ticket))).collect();
    assert!(!asked.is_empty(), "it is being read");
    canvas_event(&mut app, 2, kept);
    app.poll(0.1, &mut Tx::default());
    assert!(!is_open(&app, new) && app.problem.is_none());
    for ticket in asked {
        app.hear(&gone(ticket), &mut Tx::default());
        assert_eq!(app.problem, None);
        assert!(!display::shows_itself(&app, &gone(ticket)), "it is answered");
    }
}

/// The process of [`what_was_typed_is_there_after_a_kill`].
#[test]
#[ignore = "another test runs it, and kills it"]
fn types_until_it_is_killed() {
    let Ok(folder) = std::env::var("KILLED_IN") else { return };
    let mut app = next_window(std::path::Path::new(&folder));
    canvas_event(&mut app, 1, "a.md");
    app.poll(0.0, &mut Tx::default());
    arrives(&mut app, "b25lCg==");
    app.poll(0.0, &mut Tx::default());
    edited(&mut app, "a.md").change("one\nbefore the kill\n".into(), 1, 0.0);
    println!("typed");
    let start = Instant::now();
    loop {
        app.poll(start.elapsed().as_secs_f64(), &mut Tx::default());
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn what_was_typed_is_there_after_a_kill() {
    use std::io::BufRead as _;
    let folder = crate::kept::tests::nowhere();
    let mut window = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["types_until_it_is_killed", "--ignored", "--nocapture"])
        .env("KILLED_IN", &folder)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = std::io::BufReader::new(window.stdout.take().unwrap()).lines();
    assert!(lines.any(|line| line.unwrap().contains("typed")));
    until(|| copied(&folder, "before the kill"));
    window.kill().unwrap();
    window.wait().unwrap();
    let mut next = next_window(&folder);
    assert_eq!(edited(&mut next, "a.md").text(), "one\nbefore the kill\n");
}

/// Whoever looks at a list of windows sees that something waits.
#[test]
fn the_title_says_how_much_waits_for_the_user() {
    let mut app = app();
    arrive(&mut app, vec![session("ses_a", None, "/work", 1)]);
    app.open("ses_a", &mut Tx::default());
    let quiet = app.title();
    assert!(!quiet.starts_with('('), "{quiet}");
    let asked = |id: &str| types::Request {
        id: id.into(),
        session: Some("ses_a".into()),
        directory: None,
        ask: types::Ask::Approval(types::Approval { action: "shell".into(), ..Default::default() }),
    };
    for (count, id) in [(1, "per_1"), (2, "per_2")] {
        app.know(Update::Asked(asked(id)));
        app.poll(0.0, &mut Tx::default());
        assert_eq!(app.titled, format!("({count}) {quiet}"));
    }
}

/// The first message can be on its way for a while, and the server knows of no conversation yet.
#[test]
fn only_the_first_conversation_of_a_project_begins_as_general() {
    let mut app = app();
    assert_eq!(app.name(app.here()), "New channel", "until the server lists them, there may be others");
    arrive(&mut app, vec![]);
    let begun_as = |app: &App| match &app.asked.last().unwrap().1 {
        Command::Start(start) => start.title.clone(),
        other => panic!("{other:?}"),
    };
    let first = app.here().to_owned();
    assert_eq!(app.name(&first), "general");
    say(&mut app, "Light the harbor.");
    assert_eq!((begun_as(&app).as_deref(), &*app.name(&first)), (Some("general"), "general"));
    app.open_new("/work".into(), &mut Tx::default());
    let next = app.here().to_owned();
    assert_ne!(first, next);
    assert_eq!(app.name(&next), "New channel");
    say(&mut app, "And the pier.");
    assert_eq!(begun_as(&app), None);
    // Two that hold words which nobody sent.
    app.open_new("/elsewhere".into(), &mut Tx::default());
    app.writing_mut().edit = TextEdit::new("A boat");
    let written = app.here().to_owned();
    let later = app.start_draft("/elsewhere".into());
    for words in ["", "A pier"] {
        app.text_box.state.draft_mut(&later).unwrap().edit = TextEdit::new(words);
        assert_eq!((app.starts_as(&written).as_deref(), app.starts_as(&later)), (Some("general"), None), "{words}");
    }
    // The first one is empty now, so the one with words is the first that goes out.
    app.text_box.state.draft_mut(&written).unwrap().edit = TextEdit::new("");
    assert_eq!((app.starts_as(&written), app.starts_as(&later).as_deref()), (None, Some("general")));
    app.text_box.state.draft_mut(&written).unwrap().edit = TextEdit::new("A boat");
    say(&mut app, "Something else.");
    assert_eq!(begun_as(&app).as_deref(), Some("general"));
}

/// The settings that name these agents for the user to talk to.
fn offers(app: &mut App, agents: &[&str]) {
    offers_in(app, "/work", agents);
}

fn offers_in(app: &mut App, folder: &str, agents: &[&str]) {
    let agent =
        |id: &&str| types::Agent { id: (*id).into(), name: (*id).into(), for_people: true, ..Default::default() };
    let models = vec![types::Model { provider: "p".into(), id: "m".into(), name: "M".into(), ..Default::default() }];
    let catalog = types::Catalog { agents: agents.iter().map(agent).collect(), models, ..Default::default() };
    app.store.apply(Update::Catalog { directory: folder.into(), catalog: Ok(catalog) });
}

fn talk(id: &str, title: &str, agent: &str, created: i64) -> SessionInfo {
    opencode::testing::parse_session(&json!({
        "id": id, "title": title, "projectID": "p", "agent": agent, "location": {"directory": "/work"},
        "time": {"created": created, "updated": created},
    }))
}

/// The last message that went out: whether it began a conversation and how that is called, and who answers.
fn went(app: &App) -> (Option<String>, Option<String>) {
    let commands = app.asked.iter().rev().map(|(_, command)| command);
    let mut found = commands.filter_map(|command| match command {
        Command::Start(start) => Some((start.title.clone(), start.prompt.agent.clone())),
        Command::Send { prompt, .. } => Some((None, prompt.agent.clone())),
        _ => None,
    });
    found.next().expect("something was sent")
}

/// Whom the user can pick beside the text box, by a click on the button for it.
fn can_pick(app: App, session: &str) -> (Vec<String>, App) {
    let mut drawn = in_window(app, (1300.0, 900.0));
    (0..6).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let words = match drawn.find(&format!("agent-{session}")) {
        None => String::new(),
        Some((x, y)) => {
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            (0..20).for_each(|_| _ = drawn.frame(1.0 / 60.0));
            host::words(&mut drawn)
        }
    };
    // Behind the name stands what it does.
    let names =
        |line: &str, id: &str| line.strip_prefix(id).is_some_and(|does| does.is_empty() || does.starts_with(' '));
    let rows = ["coordinator", "build", "plan"].into_iter().filter(|id| words.lines().any(|line| names(line, id)));
    let rows = rows.map(str::to_owned).collect();
    drawn.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
    (0..6).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    (rows, drawn.state)
}

fn some(words: &str) -> Option<String> {
    Some(words.to_owned())
}

#[test]
fn only_the_coordinator_answers_in_the_main_channel_and_nowhere_else() {
    let mut app = app();
    arrive(&mut app, vec![]);
    offers(&mut app, &["build", "coordinator", "plan"]);
    let main = app.here().to_owned();
    // It was picked before this was known.
    app.writing_mut().pick.agent = some("build");
    assert_eq!((&*app.name(&main), text_box::choice(&app, &main).agent), ("general", some("coordinator")));
    let (rows, mut app) = can_pick(app, &main);
    assert_eq!(rows, [""; 0]);
    say(&mut app, "Light the harbor.");
    assert_eq!(went(&app), (some("general"), some("coordinator")));
    let now = app.now();
    knows(&mut app, talk(&main, "general", "coordinator", now));
    app.writing_mut().pick.agent = some("plan");
    let (rows, mut app) = can_pick(app, &main);
    assert_eq!((rows, text_box::choice(&app, &main).agent), (vec![], some("coordinator")));
    say(&mut app, "And the pier.");
    assert_eq!(went(&app), (None, None), "it stays as it is");

    // Every other one begins with "build", and the Coordinator can't come there.
    app.go(Place::New("/work".into()), &mut Tx::default());
    let other = app.here().to_owned();
    assert!(other != main && app.name(&other) == "New channel");
    app.writing_mut().pick.agent = some("coordinator");
    assert_eq!(text_box::choice(&app, &other).agent, some("build"));
    let (rows, mut app) = can_pick(app, &other);
    assert_eq!(rows, ["build", "plan"]);
    say(&mut app, "Read the plan.");
    assert_eq!(went(&app), (None, some("build")));
    knows(&mut app, talk(&other, "Plan", "build", now + 1));
    app.writing_mut().pick.agent = some("plan");
    say(&mut app, "Go on.");
    assert_eq!(went(&app), (None, some("plan")));

    // Once the main one is gone, the next new one is it, and one that is there can become it.
    delete(&mut app, &main);
    app.open(&other, &mut Tx::default());
    let (rows, mut app) = can_pick(app, &other);
    assert_eq!(rows, ["coordinator", "build", "plan"]);
    // The messages that nobody read moved into a new one, and that is it. The next is one of the others.
    let next = ::projects::conversations(&app, "/work").0.expect("the words are there");
    assert!(next != other && next != main);
    assert_eq!((&*app.name(&next), text_box::choice(&app, &next).agent), ("general", some("coordinator")));
    app.go(Place::New("/work".into()), &mut Tx::default());
    let here = app.here().to_owned();
    assert_eq!((&*app.name(&here), text_box::choice(&app, &here).agent), ("New channel", some("build")));
}

#[test]
fn nothing_is_locked_without_the_role_and_an_older_coordinator_keeps_it() {
    let mut app = app();
    arrive(&mut app, vec![talk(ROOT, "Lamps", "build", 1)]);
    offers(&mut app, &["build", "plan"]);
    app.go(Place::New("/work".into()), &mut Tx::default());
    let new = app.here().to_owned();
    assert_eq!((text_box::choice(&app, &new).agent, &*app.name(&new)), (None, "New channel"));
    app.writing_mut().pick.agent = some("plan");
    say(&mut app, "Read it.");
    assert_eq!(went(&app), (None, some("plan")));

    let mut app = self::app();
    let now = app.now();
    let old = |agent: &str| talk("ses_old", "Before", agent, now - 1);
    arrive(&mut app, vec![talk(ROOT, "The harbor", "coordinator", now), old("coordinator")]);
    offers(&mut app, &["build", "coordinator", "plan"]);
    app.open(ROOT, &mut Tx::default());
    let (rows, mut app) = can_pick(app, ROOT);
    assert_eq!(rows, [""; 0], "whatever it is called");
    app.open("ses_old", &mut Tx::default());
    let (rows, mut app) = can_pick(app, "ses_old");
    assert_eq!(rows, ["coordinator", "build", "plan"]);
    knows(&mut app, old("plan"));
    let (rows, _) = can_pick(app, "ses_old");
    assert_eq!(rows, ["build", "plan"]);
}

/// The Coordinator of a project is looked for in the project's own folder.
#[test]
fn a_conversation_in_a_folder_of_the_project_never_becomes_its_main_channel() {
    let mut app = app();
    arrive(&mut app, vec![]);
    app.store.apply(Update::Projects(vec![types::Project { directory: "/work".into(), ..Default::default() }]));
    let agents =
        ["build", "coordinator"].map(|id| types::Agent { id: id.into(), for_people: true, ..Default::default() });
    let catalog = types::Catalog { agents: agents.into(), ..Default::default() };
    app.store.apply(Update::Catalog { directory: "/work/docs".into(), catalog: Ok(catalog) });
    let docs = app.start_draft("/work/docs".into());
    assert_eq!((app.starts_as(&docs), text_box::choice(&app, &docs).agent), (None, some("build")));
}

/// In the first seconds after a server started, its lists are short: first nothing, then agents without those of the settings.
#[test]
fn a_list_of_agents_without_any_models_does_not_say_that_there_is_no_coordinator() {
    for agents in [&[][..], &["build", "plan"]] {
        let mut app = app();
        let now = app.now();
        arrive(&mut app, vec![talk(ROOT, "general", "coordinator", now)]);
        let agent = |id: &&str| types::Agent { id: (*id).into(), for_people: true, ..Default::default() };
        let catalog = types::Catalog { agents: agents.iter().map(agent).collect(), ..Default::default() };
        app.store.apply(Update::Catalog { directory: "/work".into(), catalog: Ok(catalog) });
        app.open(ROOT, &mut Tx::default());
        app.store.apply(Update::Threads { session: ROOT.into(), note: None });
        ::projects::ProjectsHost::run_command(&mut app, ROOT, "own clear", &mut Tx::default());
        let new = app.here().to_owned();
        let begins = (text_box::leads(&app, &new), text_box::choice(&app, &new).agent, app.name(&new));
        assert_eq!(begins, (Some(true), some("coordinator"), "general".to_owned()), "{agents:?}");
    }
}

#[test]
fn before_the_list_is_here_no_new_conversation_takes_over_from_the_coordinator() {
    let mut app = app();
    offers(&mut app, &["build", "coordinator"]);
    let here = app.here().to_owned();
    assert_eq!(text_box::choice(&app, &here).agent, some("build"));
    arrive(&mut app, vec![]);
    assert_eq!(text_box::choice(&app, &here).agent, some("coordinator"));
}

#[test]
fn a_command_of_the_settings_does_not_give_the_main_channel_to_its_own_agent() {
    let mut app = app();
    arrive(&mut app, vec![talk(ROOT, "general", "coordinator", 1), talk("ses_other", "Lamps", "build", 2)]);
    let shortcut = types::Shortcut {
        id: "command:ship".into(),
        name: "ship".into(),
        description: String::new(),
        kind: types::ShortcutKind::Command,
        from: types::ShortcutFrom::User,
    };
    let agent = |id: &str| types::Agent { id: id.into(), for_people: true, ..Default::default() };
    let agents = vec![agent("build"), agent("coordinator")];
    let model = types::Model { provider: "p".into(), id: "m".into(), name: "M".into(), ..Default::default() };
    let catalog = types::Catalog { agents, models: vec![model], shortcuts: vec![shortcut], ..Default::default() };
    app.store.apply(Update::Catalog { directory: "/work".into(), catalog: Ok(catalog) });
    for (session, wanted) in [(ROOT, some("coordinator")), ("ses_other", None)] {
        app.open(session, &mut Tx::default());
        app.writing_mut().edit = TextEdit::new("/ship the lamps");
        let mut drawn = in_window(app, (1300.0, 900.0));
        (0..6).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        host::click(&mut drawn, &format!("send-{session}"));
        app = drawn.state;
        assert_eq!(went(&app), (None, wanted), "{session}");
    }
}

#[test]
fn the_main_channel_begins_afresh_once_nothing_needs_it() {
    let mut app = app();
    let now = app.now();
    let thread = session(THREAD, Some(ROOT), "/work", now);
    // One from before that has the same name stays as it is.
    let early = talk("ses_early", "harbor", "coordinator", now - 5);
    arrive(&mut app, vec![talk(ROOT, "harbor", "coordinator", now), thread, early]);
    offers(&mut app, &["build", "coordinator"]);
    app.store.apply(Update::Threads { session: ROOT.into(), note: None });
    app.open(ROOT, &mut Tx::default());
    let clear = |app: &mut App| {
        let here = app.here().to_owned();
        ::projects::ProjectsHost::run_command(app, &here, "own clear", &mut Tx::default());
    };
    event(&mut app, "session.execution.started", json!({"sessionID": THREAD}));
    clear(&mut app);
    assert_eq!(app.here(), ROOT);
    let mut drawn = in_window(app, (1300.0, 900.0));
    (0..20).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let words = host::words(&mut drawn);
    let thread_is = format!("#{THREAD}: working");
    assert!(words.contains("#harbor can't start afresh yet") && words.contains(&thread_is), "{words}");
    host::click(&mut drawn, &format!("way-0-afresh-{ROOT}"));
    let mut app = drawn.state;
    assert_eq!(app.here(), THREAD);

    app.store.apply(Update::Works { session: THREAD.into(), works: false });
    app.open(ROOT, &mut Tx::default());
    // One that isn't listed yet may still be working.
    app.store.apply(Update::Threads { session: ROOT.into(), note: Some(types::ThreadsNote::Loading) });
    clear(&mut app);
    assert!(app.here() == ROOT && app.problem.take().unwrap().contains("still loading"));
    app.store.apply(Update::Threads { session: ROOT.into(), note: None });
    clear(&mut app);
    let new = app.here().to_owned();
    assert_ne!(new, ROOT);
    let drawn_as = |app: App| {
        let mut drawn = in_window(app, (1300.0, 900.0));
        (0..20).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        (host::words(&mut drawn), drawn)
    };
    assert_eq!((&*app.name(&new), text_box::choice(&app, &new).agent), ("harbor", some("coordinator")));
    let (words, drawn) = drawn_as(app);
    assert!(words.lines().any(|line| line.starts_with("harbor, until ")), "{words}");
    let mut app = drawn.state;
    assert_eq!(
        ::projects::conversations(&app, "/work"),
        (Some(new.clone()), [ROOT, THREAD, "ses_early"].map(str::to_owned).into())
    );

    // Whoever thinks better of it still has the old one, and the other new ones aren't it.
    app.open(ROOT, &mut Tx::default());
    assert_eq!(::projects::conversations(&app, "/work").0.as_deref(), Some(ROOT));
    let (words, drawn) = drawn_as(app);
    assert!(!words.contains(", until "), "{words}");
    let mut app = drawn.state;
    app.go(Place::New("/work".into()), &mut Tx::default());
    let other = app.here().to_owned();
    assert!(other != new && text_box::choice(&app, &other).agent == some("build"));

    app.go(Place::Afresh("/work".into()), &mut Tx::default());
    assert_eq!(app.here(), new, "the one that nothing was sent from");
    // The old one was given work meanwhile. What was written stays until that is done.
    app.store.apply(Update::Works { session: ROOT.into(), works: true });
    app.writing_mut().edit = TextEdit::new("Something else now.");
    app.asked.clear();
    let mut drawn = drawn_as(app).1;
    host::click(&mut drawn, &format!("send-{new}"));
    (0..20).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let words = host::words(&mut drawn);
    let mut app = drawn.state;
    assert!(words.contains("#harbor can't start afresh yet") && words.contains("#harbor: working"), "{words}");
    assert!(text_box::send(&mut app, &new, When::Now, &mut Tx::default()).is_none());
    assert!(!app.asked.iter().any(|(_, command)| matches!(command, Command::Start(_))));
    assert_eq!((app.here(), &*app.writing().edit.text), (&*new, "Something else now."));
    app.store.apply(Update::Works { session: ROOT.into(), works: false });
    say(&mut app, "Something else now.");
    assert_eq!(went(&app), (some("harbor"), some("coordinator")));
    app.asked.clear();
    let begun = talk(&new, "harbor", "coordinator", now + 1);
    knows(&mut app, begun.clone());
    app.poll(0.0, &mut Tx::default());
    let renamed = |app: &App| {
        let renamed = app.asked.iter().filter_map(|(_, command)| match command {
            Command::Rename { session, title } => Some((session.clone(), title.starts_with("harbor, until "))),
            _ => None,
        });
        renamed.collect::<Vec<_>>()
    };
    assert_eq!(renamed(&app), [(ROOT.to_owned(), true)]);
    assert_eq!(
        ::projects::conversations(&app, "/work"),
        (Some(new.clone()), vec!["ses_early".to_owned()]),
        "the old one is in the archive"
    );
    assert_eq!(app.store.root(THREAD), ROOT, "with its threads");
    // Whoever restores it isn't overruled by the next thing that is heard.
    let (_, mut drawn) = drawn_as(app);
    host::click(&mut drawn, "section-away");
    (0..20).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    host::click(&mut drawn, &format!("put-{ROOT}"));
    let mut app = drawn.state;
    knows(&mut app, talk(ROOT, "harbor, until May 1", "coordinator", now));
    knows(&mut app, begun);
    assert_eq!(renamed(&app).len(), 1);
    assert_eq!(
        ::projects::conversations(&app, "/work"),
        (Some(new), [ROOT, THREAD, "ses_early"].map(str::to_owned).into())
    );
}

/// The server hears of the first message, and nobody hears of its answer.
#[test]
fn the_next_window_archives_the_old_main_channel_when_the_one_that_began_the_new_one_closed() {
    let mut app = app();
    let now = app.now();
    arrive(&mut app, vec![talk(ROOT, "general", "coordinator", now)]);
    offers(&mut app, &["build", "coordinator"]);
    app.poll(0.0, &mut Tx::default());
    app.store.apply(Update::Threads { session: ROOT.into(), note: None });
    app.go(Place::Afresh("/work".into()), &mut Tx::default());
    let new = app.here().to_owned();
    assert_ne!(new, ROOT);
    say(&mut app, "Something else now.");
    text_box::save(&mut app);
    let mut next = window_with(Conversation::New("ses_next".into()), as_if_it_crashed(app));
    arrive(&mut next, vec![talk(ROOT, "general", "coordinator", now), talk(&new, "general", "coordinator", now + 1)]);
    let renamed = |app: &App| {
        let renamed = app
            .asked
            .iter()
            .filter(|(_, command)| matches!(command, Command::Rename { session, .. } if session == ROOT));
        renamed.count()
    };
    for _ in 0..3 {
        next.poll(0.0, &mut Tx::default());
        assert_eq!(renamed(&next), 1);
    }
    // What is open in the next window stands there too.
    assert_eq!(::projects::conversations(&next, "/work"), (Some(new), vec!["ses_next".to_owned()]));
}

#[test]
fn a_new_name_is_written_in_its_field_and_nowhere_else() {
    let mut app = app();
    // One that was quiet for a day is out of sight.
    let now = app.now();
    arrive(&mut app, vec![session(ROOT, None, "/work", now), session("ses_other", None, "/work", now - 1)]);
    app.open("ses_other", &mut Tx::default());
    app.writing_mut().edit = TextEdit::new("the other one");
    app.open(ROOT, &mut Tx::default());
    app.writing_mut().edit = TextEdit::new("half a thought");
    let mut drawn = in_window(app, (1300.0, 900.0));
    drawn.on_key = Some(crate::on_key);
    drawn.poll = Some(App::poll);
    let frames = |drawn: &mut rune::Runtime<App>, count: usize| (0..count).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let press = |drawn: &mut rune::Runtime<App>, key: rune::Key| {
        drawn.key(rune::KeyEvent { key: key.clone(), mods: rune::Mods::NONE });
        drawn.key_up(rune::KeyEvent { key, mods: rune::Mods::NONE });
        frames(drawn, 6);
    };
    let texts = |drawn: &rune::Runtime<App>| {
        [ROOT, "ses_other"].map(|chat| drawn.state.text_box.state.draft(chat).unwrap().edit.text.clone())
    };
    let renamed = |drawn: &rune::Runtime<App>| {
        let of = |(_, command): &(Ticket, Command)| match command {
            Command::Rename { session, title } => Some((session.clone(), title.clone())),
            _ => None,
        };
        drawn.state.asked.iter().filter_map(of).collect::<Vec<_>>()
    };
    let has = |drawn: &rune::Runtime<App>, key: &str| {
        let on = drawn.elements().into_iter().find(|element| element.focused && !element.exiting);
        on.is_some_and(|on| on.path.split('/').any(|part| part == key))
    };
    frames(&mut drawn, 60);
    // The open one, and another one, which the first click opens.
    for chat in [ROOT, "ses_other"] {
        drawn.state.asked.clear();
        for _ in 0..2 {
            host::click(&mut drawn, &format!("channel-{chat}"));
            frames(&mut drawn, 1);
        }
        assert_eq!(drawn.state.here(), chat);
        frames(&mut drawn, 6);
        let field = format!("rename-{chat}");
        assert!(has(&drawn, &field), "{chat}");
        press(&mut drawn, rune::Key::Text("N".into()));
        // A request wants an answer, the server has news, and the row changes.
        let request = format!("per_{chat}");
        let mut asks = approval(chat);
        asks["id"] = request.clone().into();
        drawn.state.agents.hear_event("permission.asked", &asks);
        press(&mut drawn, rune::Key::Text("e".into()));
        drawn.state.agents.hear_event("permission.replied", &json!({"sessionID": chat, "requestID": request}));
        press(&mut drawn, rune::Key::Text("w".into()));
        assert!(has(&drawn, &field), "{chat}");
        assert_eq!(texts(&drawn), ["half a thought", "the other one"], "{chat}");
        press(&mut drawn, rune::Key::Enter);
        // Whoever hits it twice sends nothing.
        press(&mut drawn, rune::Key::Enter);
        assert_eq!(renamed(&drawn), [(chat.to_owned(), "New".to_owned())]);
        assert!(!drawn.state.asked.iter().any(|(_, command)| matches!(command, Command::Send { .. })), "{chat}");
        assert_eq!(texts(&drawn), ["half a thought", "the other one"], "{chat}");
        assert!(has(&drawn, &format!("text-box-{chat}")), "they write on in the chat");
    }
    // However fast the second click comes, also before the window was drawn again.
    for between in [0, 1, 20] {
        for chat in [ROOT, "ses_other"] {
            drawn.state.asked.clear();
            host::click(&mut drawn, &format!("channel-{chat}"));
            frames(&mut drawn, between);
            host::click(&mut drawn, &format!("channel-{chat}"));
            frames(&mut drawn, 6);
            assert!(has(&drawn, &format!("rename-{chat}")), "{chat} {between}");
            press(&mut drawn, rune::Key::Text("X".into()));
            press(&mut drawn, rune::Key::Escape);
            press(&mut drawn, rune::Key::Escape);
            assert!(has(&drawn, &format!("text-box-{chat}")) && renamed(&drawn).is_empty(), "{chat} {between}");
            // So that the next click is a first one again.
            frames(&mut drawn, 60);
        }
    }
    // While somebody writes in the list, the window gets too narrow for it, and wide again. It folds once the name is done.
    for (chat, letter) in [(ROOT, "p"), ("ses_other", "q")] {
        for width in [640.0, 1000.0] {
            drawn.set_viewport((1300.0, 900.0), 1.0);
            frames(&mut drawn, 60);
            drawn.state.asked.clear();
            for _ in 0..2 {
                host::click(&mut drawn, &format!("channel-{chat}"));
                frames(&mut drawn, 1);
            }
            for size in [1300.0, width, 1300.0, width] {
                drawn.set_viewport((size, 900.0), 1.0);
                press(&mut drawn, rune::Key::Text(letter.into()));
                frames(&mut drawn, 20);
                assert!(has(&drawn, &format!("rename-{chat}")), "{chat} {width} {size}");
            }
            press(&mut drawn, rune::Key::Text(format!("{width}")));
            assert!(renamed(&drawn).is_empty(), "no half of it goes out");
            press(&mut drawn, rune::Key::Enter);
            frames(&mut drawn, 20);
            assert_eq!(renamed(&drawn), [(chat.to_owned(), format!("{}{width}", letter.repeat(4)))]);
            assert_eq!(texts(&drawn), ["half a thought", "the other one"], "{chat} {width}");
            assert!(drawn.find(&format!("channel-{chat}")).is_none(), "the list folds now");
        }
    }
    // Without room for the channels they close with the first click, over the messages or over the text box.
    for (height, letter) in [(900.0, "a"), (400.0, "b"), (300.0, "c")] {
        for chat in [ROOT, "ses_other"] {
            drawn.set_viewport((640.0, height), 1.0);
            frames(&mut drawn, 60);
            host::click(&mut drawn, "show-channels");
            frames(&mut drawn, 60);
            let (x, y) = drawn.find(&format!("channel-{chat}")).unwrap();
            drawn.state.asked.clear();
            for _ in 0..2 {
                drawn.pointer_down(x, y);
                drawn.pointer_up(x, y);
                frames(&mut drawn, 3);
            }
            press(&mut drawn, rune::Key::Text("N".into()));
            // Now there is room.
            drawn.set_viewport((1300.0, 900.0), 1.0);
            frames(&mut drawn, 30);
            press(&mut drawn, rune::Key::Text(letter.into()));
            assert!(has(&drawn, &format!("rename-heading-{chat}")), "{chat} {height}");
            press(&mut drawn, rune::Key::Enter);
            assert_eq!(renamed(&drawn), [(chat.to_owned(), format!("N{letter}"))]);
            assert_eq!(texts(&drawn), ["half a thought", "the other one"], "{chat} {height}");
        }
    }
    assert_eq!(texts(&drawn), ["half a thought", "the other one"]);
    // It is deleted under whoever writes. What they type next is in the message.
    host::click(&mut drawn, "channel-ses_other");
    frames(&mut drawn, 1);
    host::click(&mut drawn, "channel-ses_other");
    frames(&mut drawn, 6);
    press(&mut drawn, rune::Key::Text("Z".into()));
    drawn.state.agents.hear_event("session.deleted", &json!({"sessionID": "ses_other"}));
    frames(&mut drawn, 6);
    press(&mut drawn, rune::Key::Text("q".into()));
    let here = drawn.state.writing().edit.text.clone();
    assert!(here.starts_with("the other one") && here.ends_with('q') && !here.contains('Z'), "{here}");
    assert!(!drawn.state.problem.as_ref().is_some_and(|problem| problem.contains("rename")));
}

/// Whoever looks for a service on the settings page finds the page that connects it.
#[test]
fn the_settings_find_what_is_on_the_pages_behind_them() {
    use ::projects::ProjectsHost;
    let app = app();
    let on = |place: Place| app.stands_on(&place).to_lowercase();
    assert!(on(Place::Accounts(None)).contains("openrouter"));
    assert!(on(Place::Setup(None)).contains("secrets"));
    let more = app.more_settings();
    let computer = more.iter().find(|more| more.key == "computer").expect("it has a section");
    assert!(computer.words.contains("email"), "{}", computer.words);
}

#[test]
fn a_click_and_a_letter_take_the_marks_of_the_search_away() {
    let on = types::tracker::MessageRef { session: ROOT.into(), message: "msg_1".into() };
    let marks = |drawn: &rune::Runtime<App>| drawn.elements().iter().filter(|element| element.role == "mark").count();
    for clicks in [true, false] {
        let mut app = app();
        exists(&mut app);
        let says = types::UserMessage { id: "msg_1".into(), text: "The lamp is out.".into(), ..Default::default() };
        let messages = vec![types::Message::User(says)];
        app.store.apply(Update::Messages { session: ROOT.into(), messages, older: false });
        let mut drawn = in_window(app, (1200.0, 900.0));
        drawn.update(|s, tx| {
            ::projects::ProjectsHost::marks(s, "lamp");
            s.go(Place::Message(on.clone()), tx);
        });
        (0..30).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        assert_eq!(marks(&drawn), 1);
        if clicks {
            drawn.pointer_down(700.0, 400.0);
            drawn.pointer_up(700.0, 400.0);
        } else {
            drawn.key(rune::KeyEvent { key: rune::Key::Text("a".into()), mods: rune::Mods::NONE });
        }
        (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        assert_eq!(marks(&drawn), 0, "clicks: {clicks}");
    }
}
