//! The adapter against a real OpenCode server with the stand-in model. They need `bun` and `bun install` in `team/`:
//! `cargo test -p opencode --features live --test live`.

use opencode::testing::live::Live;
use serde_json::{Value, json};
use types::agents::{DisplayRefusal, When};
use types::{Agents, Answer, Ask, Command, Message, Outcome, Prompt, QuestionKind, Refusal, Reply, StepState, Update};

fn turns(said: &str, turns: Value) -> Value {
    json!({"title": "A chat", "rules": [{"said": said, "turns": turns}]})
}

fn start(script: &Value) -> Live {
    Live::start(script, "project", &[("notes.md", "# Notes\n")])
}

fn replies<'a>(live: &'a Live, session: &str) -> Vec<&'a Reply> {
    let messages = live.store.talk(session).map(|talk| talk.messages.as_slice()).unwrap_or_default();
    let replies = messages.iter().filter_map(|message| match message {
        Message::Reply(reply) => Some(&**reply),
        _ => None,
    });
    replies.collect()
}

#[test]
fn a_first_message_starts_a_conversation_and_the_reply_streams_in() {
    let text = "A reply that comes in more than one piece, because it is long enough for that.";
    let mut live = start(&turns("Hello", json!([{"think": "What to say?", "text": text}])));
    let session = live.say_first("Hello");
    live.until_quiet(&session);
    assert_eq!(replies(&live, &session)[0].text(), text);
    let pieces = live.told.iter().filter(|told| matches!(told.update, Update::Text { .. })).count();
    assert!(pieces > 2, "{pieces} pieces");
    let info = live.store.session(&session).unwrap();
    assert_eq!((info.outcome, info.directory.clone()), (Some(Outcome::Succeeded), live.folder()));
    assert!(info.unread());
    let until = info.idle.unwrap();
    live.send(Command::Viewed { session: session.clone(), until });
    live.until("the server's word that it was read", |live| !live.store.session(&session).unwrap().unread());
}

#[test]
fn the_picked_model_and_effort_answer() {
    let rules = json!({"rules": [{"model": "other", "turns": [{"text": "The other one."}]}]});
    let mut live = start(&rules);
    let directory = live.folder();
    live.send(Command::Catalog { directory: directory.clone() });
    live.until("the models", |live| matches!(live.store.catalog(&directory), Some(Ok(all)) if all.models.len() == 2));
    let catalog = live.store.catalog(&directory).unwrap().clone().unwrap();
    assert_eq!(catalog.default_model.unwrap().id, "standin");
    let standin = catalog.models.iter().find(|model| model.id == "standin").unwrap();
    assert_eq!((standin.name.as_str(), standin.efforts.as_slice()), ("Stand-in", &["low".into(), "high".into()][..]));
    let session = live.opencode.session_id();
    live.send(Command::Open { session: session.clone(), directory: directory.clone() });
    let model = Some(types::ModelChoice { provider: "standin".into(), id: "other".into(), effort: None });
    let prompt = Prompt { id: live.opencode.message_id(), text: "Hello".into(), model, ..Prompt::default() };
    let place = types::agents::Place::Folder(directory);
    let start = types::agents::Start { session: session.clone(), place, parent: None, permissions: None, prompt };
    live.send(Command::Start(Box::new(start)));
    live.until_quiet(&session);
    let reply = replies(&live, &session)[0];
    assert_eq!((reply.text().as_str(), reply.model.as_ref().unwrap().id.as_str()), ("The other one.", "other"));
}

#[test]
fn an_approval_and_a_question_are_answered() {
    let question = json!({"questions": [{"header": "Color", "question": "Which color?",
        "options": [{"label": "Blue", "description": "Like the sea"}]}]});
    let shell = json!({"command": "cat notes.md", "description": "Read the notes"});
    let script = json!([
        {"tools": [{"name": "shell", "input": shell}]},
        {"tools": [{"name": "question", "input": question}]},
        {"text": "Done."},
    ]);
    let mut live = start(&turns("Go", script));
    let session = live.say_first("Go");
    live.until("the approval", |live| !live.store.requests().is_empty());
    let approval = live.store.requests()[0].clone();
    assert_eq!(approval.session.as_ref(), Some(&session));
    assert!(matches!(&approval.ask, Ask::Approval(asked) if asked.action == "shell"));
    live.send(Command::Answer { request: approval.id, answer: Answer::Once });

    let asked = |live: &Live| live.store.requests().iter().any(|request| matches!(request.ask, Ask::Questions(_)));
    live.until("the question", asked);
    let question = live.store.requests()[0].clone();
    let Ask::Questions(questions) = &question.ask else { panic!("the approval is still there") };
    let first = &questions.questions[0];
    assert_eq!((first.kind, first.text.as_str()), (QuestionKind::Text, "Which color?"));
    let answer = Answer::Answers(json!({ first.key.clone(): first.options[0].value }));
    live.send(Command::Answer { request: question.id, answer });
    live.until_quiet(&session);

    let replies = replies(&live, &session);
    let steps: Vec<_> = replies.iter().flat_map(|reply| reply.steps()).collect();
    assert_eq!(steps.iter().map(|step| &*step.tool).collect::<Vec<_>>(), ["shell", "question"]);
    assert!(steps.iter().all(|step| step.state == StepState::Done), "{steps:#?}");
    assert!(steps[0].output.contains("# Notes") && steps[1].output.contains("Blue"), "{steps:#?}");
    assert_eq!(replies.last().unwrap().text(), "Done.");
}

#[test]
fn a_run_can_be_stopped() {
    let mut live = start(&turns("Talk", json!([{"text": "And so on. ".repeat(500)}])));
    let session = live.say_first("Talk");
    live.until("some text", |live| replies(live, &session).first().is_some_and(|reply| !reply.text().is_empty()));
    live.send(Command::Stop { session: session.clone() });
    live.until_quiet(&session);
    assert_eq!(live.store.session(&session).unwrap().outcome, Some(Outcome::Stopped));
}

#[test]
fn a_thread_belongs_to_the_conversation_that_started_it() {
    let input = json!({"agent": "general", "description": "Look around", "prompt": "Look around, please"});
    let script = json!({"rules": [
        {"said": "Send someone", "turns": [{"tools": [{"name": "subagent", "input": input}]}, {"text": "Sent."}]},
        {"said": "Look around, please", "turns": [{"text": "All quiet."}]},
        {"said": "<background-result", "turns": [{"text": "It is quiet."}]},
    ]});
    let mut live = start(&script);
    let session = live.say_first("Send someone");
    live.until("the report", |live| replies(live, &session).last().is_some_and(|reply| reply.text() == "It is quiet."));
    let threads = live.store.threads(&session);
    assert_eq!((threads.len(), &*threads[0].title), (1, "Look around"));
    let thread = threads[0].id.clone();
    assert!(
        replies(&live, &session)
            .iter()
            .flat_map(|reply| reply.steps())
            .any(|step| step.thread.as_ref() == Some(&thread))
    );
    let directory = live.folder();
    live.send(Command::Open { session: thread.clone(), directory });
    live.until("its messages", |live| replies(live, &thread).iter().any(|reply| reply.text() == "All quiet."));
}

#[test]
fn the_displays_plugin_is_reached_from_both_sides() {
    let show = json!([{"tools": [{"name": "canvas_show", "input": {"file": "notes.md"}}]}, {"text": "Look."}]);
    let mut live = start(&turns("Show", show));
    let session = live.say_first("Show");
    let shown = |live: &Live| {
        live.told.iter().any(|told| {
            matches!(&told.update, Update::Display { ticket: None, answer: Ok(canvas), .. }
            if canvas["sides"][0]["tabs"][0]["item"]["path"] == "notes.md")
        })
    };
    live.until("what the agent shows", shown);
    let (directory, method) = (live.folder(), "show".to_owned());
    let input = json!({"session": session, "item": {"kind": "file", "path": "gone.md"}, "beside": false});
    let ticket = live.send(Command::Display { session, directory, method, input });
    let answer = move |live: &Live| {
        live.told.iter().find_map(|told| match &told.update {
            Update::Display { ticket: Some(about), answer, .. } if *about == ticket => Some(answer.clone()),
            _ => None,
        })
    };
    live.until("the plugin's answer", |live| answer(live).is_some());
    assert_eq!(answer(&live), Some(Err(DisplayRefusal::Refused("There is no file \"gone.md\".".into()))));
}

#[test]
fn a_server_that_comes_back_is_caught_up_with() {
    let script = json!({"rules": [{"turns": [{"text": "Before."}, {"text": "After."}]}]});
    let mut live = start(&script);
    let session = live.say_first("One");
    live.until_quiet(&session);
    live.stop_server();
    live.until("the loss", |live| live.store.offline.is_some());
    let prompt = Prompt { id: live.opencode.message_id(), text: "Lost".into(), ..Prompt::default() };
    live.send(Command::Send { session: session.clone(), prompt, when: When::Now });
    live.until("the message to come back", |live| {
        live.told.iter().any(|told| matches!(&told.update, Update::NotSent { text, .. } if text == "Lost"))
    });
    live.start_server();
    live.until("the connection", |live| live.store.offline.is_none());
    let prompt = Prompt { id: live.opencode.message_id(), text: "Two".into(), ..Prompt::default() };
    live.send(Command::Send { session: session.clone(), prompt, when: When::Now });
    live.until("the second reply", |live| replies(live, &session).last().is_some_and(|reply| reply.text() == "After."));
    assert_eq!(replies(&live, &session).len(), 2);
}

#[test]
fn a_model_that_refuses_ends_the_run_with_its_reason() {
    let refusal = json!([{"fail": {"status": 400, "message": "No pictures here."}}]);
    let mut live = start(&turns("Draw", refusal));
    let session = live.say_first("Draw");
    live.until_quiet(&session);
    assert_eq!(live.store.session(&session).unwrap().outcome, Some(Outcome::Failed));
    let failed = replies(&live, &session)
        .iter()
        .any(|reply| reply.failure.as_ref().is_some_and(|failure| failure.message.contains("No pictures here.")));
    assert!(failed, "{:#?}", live.store.talk(&session));
}

#[test]
fn what_the_adapter_can_not_do_yet_is_refused() {
    let mut live = start(&json!({"rules": []}));
    let ticket = live.send(Command::Fork { session: "ses_any".into(), before: None });
    live.listen();
    let refused = |update: &Update| matches!(update, Update::Refused { ticket: about, why: Refusal::NotSupported(_) } if *about == ticket);
    assert!(live.told.iter().any(|told| refused(&told.update)));
}
