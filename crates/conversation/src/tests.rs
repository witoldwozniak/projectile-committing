//! What a person sees and does, on the scenes and on a conversation that changes.

use host::{Done, Host as _, Place, click, draw as drawn_as, words};
use look::Look;
use rune::{Key, KeyEvent, Mods, Runtime, TouchPhase, Tx};
use serde_json::{Value, json};
use types::agents::When;
use types::tracker::{self, Author, Change, Content, MessageRef, Record};
use types::{Command, Item, Message, Part, Refusal, Step, StepState, Store, Ticket, Update};

use crate::actions::On;
use crate::page::{Goes, Page, Sight, What};
use crate::scenes::{overwrites as overwrites_scene, *};
use crate::state::{Writing, source};
use crate::{hear_tracker, poll, shows_itself, steps, view};

const SIZE: (f32, f32) = (760.0, 900.0);
const FRAME: f64 = 1.0 / 60.0;

fn open(s: Window) -> Runtime<Window> {
    drawn_as(s, SIZE, draw)
}

fn run(drawn: &mut Runtime<Window>, frames: usize) {
    (0..frames).for_each(|_| {
        drawn.frame(FRAME);
    });
}

fn scene(name: &str) -> Runtime<Window> {
    let makes = made();
    let (_, make) = makes.iter().find(|(known, _)| *known == name).expect("there is such a scene");
    open(make(Look::dark()))
}

fn has(drawn: &Runtime<Window>, key: &str) -> bool {
    drawn.elements().iter().any(|element| !element.exiting && element.key.as_deref() == Some(key))
}

fn top(drawn: &Runtime<Window>, key: &str) -> f32 {
    drawn.presented(key).unwrap_or_else(|| panic!("{key} isn't drawn")).0[1]
}

/// Moves the pointer onto the message, so that its bar shows, and clicks one of its buttons.
fn press(drawn: &mut Runtime<Window>, row: &str, button: &str) {
    let ([x, y, ..], _) = drawn.presented(&format!("message-{row}")).expect("the message is drawn");
    drawn.pointer_move(x + 100.0, y + 10.0);
    drawn.frame(FRAME);
    click(drawn, button);
}

/// What was stored last, in the tracker's own format.
fn stored(drawn: &Runtime<Window>) -> Value {
    let last = drawn.state.done.iter().rev().find_map(|done| match done {
        Done::Saved(Change::Save { id, content, revision }) => Some((id, content, revision)),
        _ => None,
    });
    let (id, content, revision) = last.expect("something was stored");
    assert!(id.starts_with(content.kind()), "{id}");
    let body = tracker::Save { revision: *revision, content: content.clone() };
    let body = serde_json::to_value(&body).unwrap();
    assert_eq!(serde_json::from_value::<tracker::Save>(body.clone()).unwrap().content, *content);
    body
}

fn saved(kind: &str, fields: Value) -> Value {
    json!({ "revision": 0, "kind": kind, "fields": fields })
}

fn key(key: Key, mods: Mods) -> KeyEvent {
    KeyEvent { key, mods }
}

fn typed(drawn: &mut Runtime<Window>, words: &str) {
    words.chars().for_each(|letter| drawn.key(key(Key::Text(letter.to_string()), Mods::NONE)));
    drawn.frame(FRAME);
}

fn enter(drawn: &mut Runtime<Window>, mods: Mods) {
    drawn.key(key(Key::Enter, mods));
    drawn.frame(FRAME);
}

// What is shown

#[test]
fn every_message_of_the_recording_stands_in_a_row() {
    let s = recorded(Look::dark());
    let session = types::recordings::LIGHTHOUSE_COORDINATOR;
    let talk = s.store.talk(session).unwrap();
    let page = Page::new(&source(&s, session), Sight::Work, None, 0);
    let silent = |message: &&Message| !matches!(message, Message::Notice(notice) if notice.text.is_empty());
    let mut said = talk.messages.iter().filter(silent);
    assert!(said.clone().count() > 5);
    assert!(said.all(|message| page.find(talk, message.id()).is_some()));
}

#[test]
fn an_answer_shows_while_it_is_written() {
    let mut drawn = scene("conversation/streaming");
    let shown = words(&mut drawn);
    assert!(shown.contains("from dusk on") && shown.contains("Read docs/rooms.md"), "{shown}");
    assert!(!shown.contains("Worked for"), "it isn't finished");
    let more = Update::Text { session: ROOM.into(), message: "m03".into(), part: 0, text: "night it is dim".into() };
    drawn.update(|s, tx| tell(s, more, tx));
    run(&mut drawn, 2);
    assert!(words(&mut drawn).contains("at midnight it is dim"));
}

/// How far down its text the last word of the answer `m03` stands that has begun to appear, and how high the text is.
fn appeared(drawn: &Runtime<Window>) -> (f32, f32) {
    let ([_, top, _, high], _) = drawn.presented("text-m03").expect("the answer is drawn");
    let [_, y, _, line] = drawn.reveal_caret("text-m03").expect("it has words");
    (y + line - top, high)
}

/// A model can write several thousand letters a second, and what waits for its turn to appear must not pile up.
#[test]
fn a_fast_answer_is_never_far_behind() {
    // Words in each frame, at 60 frames a second: from slow ones to whole pages.
    for (words, frames) in [(1, 240), (2, 240), (4, 240), (12, 200), (60, 120), (2000, 4)] {
        for (begins, line) in [("\n\n", 14), ("\n\n```js\n", 5)] {
            let mut drawn = scene("conversation/streaming");
            let say = |drawn: &mut Runtime<Window>, text: String| {
                let more = Update::Text { session: ROOM.into(), message: "m03".into(), part: 0, text };
                drawn.update(|s, tx| tell(s, more, tx));
                drawn.frame(FRAME);
            };
            say(&mut drawn, begins.into());
            let mut said = 0;
            let mut heights = Vec::new();
            for _ in 0..frames {
                let piece = (said..said + words).map(|at| if at % line == line - 1 { "word\n" } else { "word " });
                say(&mut drawn, piece.collect());
                said += words;
                let (down, high) = appeared(&drawn);
                heights.push(high);
                // What was there a third of a second ago has begun to appear, up to the last lines.
                let before = heights.len().checked_sub(21).map_or(0.0, |at| heights[at]);
                assert!(down > before - 60.0, "{words} a frame, {begins:?}, after {said}: {down} of {before}");
            }
            // The answer is complete.
            let done = drawn.state.store.talk(ROOM).unwrap().messages.last().unwrap().clone();
            let Message::Reply(mut done) = done else { panic!("not an answer") };
            done.completed = Some(done.created);
            let done = Update::Message { session: ROOM.into(), message: Box::new(Message::Reply(done)) };
            drawn.update(|s, tx| tell(s, done, tx));
            run(&mut drawn, 2);
            let (down, high) = appeared(&drawn);
            assert!(down > high - 40.0, "{words} a frame, {begins:?}: {down} of {high} when it is complete");
        }
    }
}

/// What was missed comes in one piece, whichever way the server tells it. 100 words would take half a second to appear.
#[test]
fn much_at_once_is_there_at_once() {
    let whole = |drawn: &Runtime<Window>, more: &str| {
        let mut messages = drawn.state.store.talk(ROOM).unwrap().messages.clone();
        let Some(Message::Reply(answer)) = messages.last_mut() else { panic!("not an answer") };
        let Some(Part::Text { text }) = answer.parts.last_mut() else { panic!("not a text") };
        text.push_str(more);
        (text.clone(), messages)
    };
    for words in [100, 3000] {
        for way in ["text", "part", "message", "messages"] {
            let mut drawn = scene("conversation/streaming");
            run(&mut drawn, 60);
            let more = " word".repeat(words);
            let (text, messages) = whole(&drawn, &more);
            let session = ROOM.to_owned();
            let message = messages.last().unwrap().clone();
            let part = 0;
            let update = match way {
                "text" => Update::Text { session, message: "m03".into(), part, text: more },
                "part" => Update::Part { session, message: "m03".into(), part, content: Box::new(Part::Text { text }) },
                "message" => Update::Message { session, message: Box::new(message) },
                _ => Update::Messages { session, messages, older: false },
            };
            drawn.update(|s, tx| tell(s, update, tx));
            run(&mut drawn, 12);
            let (down, high) = appeared(&drawn);
            assert!(down > high - 40.0, "{words} words as {way}: {down} of {high}");
        }
    }
}

/// What still waits for its turn is there as soon as the answer is complete.
#[test]
fn a_complete_answer_waits_for_nothing() {
    let mut drawn = scene("conversation/streaming");
    run(&mut drawn, 60);
    let text = " one two three four five six".into();
    let more = Update::Text { session: ROOM.into(), message: "m03".into(), part: 0, text };
    drawn.update(|s, tx| tell(s, more, tx));
    drawn.frame(FRAME);
    let first = drawn.reveal_caret("text-m03").unwrap();
    let Some(Message::Reply(mut done)) = drawn.state.store.talk(ROOM).unwrap().messages.last().cloned() else {
        panic!("not an answer")
    };
    done.completed = Some(done.created);
    let done = Update::Message { session: ROOM.into(), message: Box::new(Message::Reply(done)) };
    drawn.update(|s, tx| tell(s, done, tx));
    drawn.frame(FRAME);
    let complete = drawn.reveal_caret("text-m03").unwrap();
    assert_ne!(first, complete, "some still waited");
    run(&mut drawn, 60);
    assert_eq!(complete, drawn.reveal_caret("text-m03").unwrap());
}

#[test]
fn a_slow_answer_appears_softly() {
    let mut drawn = scene("conversation/streaming");
    let more = |text: &str| Update::Text { session: ROOM.into(), message: "m03".into(), part: 0, text: text.into() };
    run(&mut drawn, 60);
    drawn.update(|s, tx| tell(s, more("one two three four five six"), tx));
    drawn.frame(FRAME);
    let first = drawn.reveal_caret("text-m03").unwrap();
    run(&mut drawn, 20);
    assert_ne!(first, drawn.reveal_caret("text-m03").unwrap(), "the words come one after the other");
}

#[test]
fn an_agent_that_stays_quiet_is_not_shown() {
    let read = || Part::Step(Box::new(step("c", "read", "docs/rooms.md", StepState::Done)));
    let thought = Part::Reasoning { text: "Nothing to add.".into(), started: START, completed: Some(START) };
    let quiet = |id: &str, minute, mut parts: Vec<Part>| {
        parts.push(text(" (quiet)\n"));
        reply(id, minute, 2, parts)
    };
    let messages = vec![
        user("m1", 1, "One."),
        quiet("m2", 1, vec![thought]),
        user("m3", 2, "Two."),
        quiet("m4", 2, vec![read()]),
        user("m5", 3, "Three."),
        reply("m6", 3, 2, vec![text("Say (quiet) to stay quiet.")]),
    ];
    let s = with(Look::dark(), messages, Vec::new());
    let page = Page::new(&source(&s, ROOM), Sight::Work, None, 0);
    let keys: Vec<&str> = page.rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["m1", "m3", "turn-m3", "m5", "turn-m5"], "steps stay, thoughts alone don't");
    let mut drawn = open(at_work(s));
    click(&mut drawn, "worked-turn-m3");
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    assert!(shown.contains("Read docs/rooms.md") && shown.contains("Say (quiet) to stay quiet."), "{shown}");
    assert!(shown.lines().all(|line| line.trim() != "(quiet)"), "{shown}");
}

#[test]
fn what_may_become_quiet_waits_until_it_is_clear() {
    let mut s = with(Look::dark(), vec![user("m1", 1, "One.")], Vec::new());
    let writes = |s: &mut Window, words: &str| {
        let Message::Reply(mut one) = reply("m2", 1, 0, vec![text(words)]) else { unreachable!() };
        one.completed = None;
        s.hear(Update::Message { session: ROOM.into(), message: Box::new(Message::Reply(one)) });
        s.hear(Update::Works { session: ROOM.into(), works: true });
    };
    writes(&mut s, "(qui");
    let mut drawn = open(at_work(s));
    let shown = words(&mut drawn);
    assert!(shown.contains("Thinking") && !shown.contains("(qui"), "{shown}");
    drawn.update(|s, _| writes(s, "(quite right)"));
    run(&mut drawn, 2);
    assert!(words(&mut drawn).contains("(quite right)"));
}

#[test]
fn a_finished_turn_is_one_line_that_opens() {
    let mut drawn = scene("conversation/cards");
    assert!(words(&mut drawn).contains("Worked for 2 m 14 s"));
    assert!(!words(&mut drawn).contains("Started land"));
    click(&mut drawn, "worked-turn-m01");
    run(&mut drawn, 60);
    assert!(words(&mut drawn).contains("Started land"));
}

fn goes(step: &types::Step) -> Goes {
    if step.state == StepState::Failed { Goes::Failed } else { Goes::Done }
}

#[test]
fn each_kind_of_step_says_what_it_did() {
    let said: Vec<String> = all_steps()
        .iter()
        .filter_map(|part| match part {
            Part::Step(step) => Some(steps::words(&Store::default(), step, goes(step))),
            _ => None,
        })
        .collect();
    let wanted = [
        "Read docs/rooms.md",
        "List the documents",
        "Searched for lamp",
        "Wrote docs/guide.md",
        "Changed docs/guide.md",
        "Failed: docs/lamps.md",
        "Opened https://example.com/lamps",
        "Asked you: Which lamp?",
        "Started player-guide",
        "Showed you docs/guide.md",
        "Updated its list",
        "light lamp",
    ];
    assert_eq!(said, wanted);
    assert_eq!(
        steps::words(&Store::default(), &step("c", "read", "a.md", StepState::Running), Goes::Runs),
        "Reading a.md"
    );
}

#[test]
fn what_was_refused_is_no_failure_and_an_answer_stands_there_without_a_click() {
    let mut drawn = scene("conversation/refused");
    let shown = words(&mut drawn);
    for wanted in [
        "You rejected this: Delete the old plan",
        "“Read the plan first.”",
        "You rejected this: Light the lamp",
        "Not allowed: Measure the wind",
        "Warm white · Pier",
    ] {
        assert!(shown.contains(wanted), "{wanted} isn't in:\n{shown}");
    }
    assert!(!shown.contains("failed") && !shown.contains("Failed") && !shown.contains("Permission denied"), "{shown}");
    click(&mut drawn, "worked-turn-m01");
    drawn.state.clock = 10.0;
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    assert!(shown.contains("Warm white · Pier") && !shown.contains("You rejected this"), "{shown}");
}

/// The app tells the agent in their place that a file was changed. Only what they wrote themselves stands there as their words.
#[test]
fn what_the_app_said_in_a_refusal_is_not_quoted_as_the_users() {
    for (own, quote) in [("", None), ("\nKeep line 3.", Some("“Keep line 3.”"))] {
        let said = types::redo("docs/guide.md") + own;
        let steps = vec![types::Step { said: Some(said), ..step("c1", "edit", "docs/guide.md", StepState::Refused) }];
        let messages = vec![
            user("m01", 1, "Go."),
            reply("m02", 2, 5, steps.into_iter().map(|step| Part::Step(Box::new(step))).collect()),
        ];
        let mut s = with(Look::dark(), messages, Vec::new());
        s.part.room_mut(ROOM).open.insert("turn-m01".to_owned());
        let shown = words(&mut open(s));
        assert!(shown.contains("You asked the agent to redo this: docs/guide.md"), "{shown}");
        assert!(!shown.contains("Read it again") && !shown.contains("You rejected"), "{shown}");
        assert_eq!(quote.is_some(), shown.contains('“'), "{shown}");
        assert!(quote.is_none_or(|quote| shown.contains(quote)), "{shown}");
    }
}

/// Nobody picks another agent in a thread.
#[test]
fn what_is_not_allowed_in_a_thread_gives_no_advice_that_does_not_fit() {
    let mut s = crate::scenes::refused(Look::dark());
    let mut session = s.store.session(ROOM).unwrap().clone();
    let mut reply = s.store.talk(ROOM).unwrap().messages.clone();
    for message in &mut reply {
        if let Message::Reply(reply) = message {
            reply.agent = Some("reviewer".into());
        }
    }
    s.hear(Update::Messages { session: ROOM.into(), messages: reply, older: Default::default() });
    assert!(
        words(&mut open(s)).contains("The agent Reviewer may not run this command. In a channel you can pick another")
    );
    let mut s = crate::scenes::refused(Look::dark());
    session.parent = Some("ses_up".into());
    s.hear(Update::Session(Box::new(session)));
    let shown = words(&mut open(s));
    assert!(!shown.contains("In a channel you can"), "{shown}");
}

/// Another agent answers in this conversation now. What the first one may not do says nothing about it.
#[test]
fn what_was_not_allowed_names_the_agent_that_tried_it() {
    let mut s = crate::scenes::refused(Look::dark());
    let mut session = s.store.session(ROOM).unwrap().clone();
    session.agent = Some("build".into());
    s.hear(Update::Session(Box::new(session)));
    let shown = words(&mut open(s));
    assert!(shown.contains("The Coordinator gives work to Workers and may not run this command itself."), "{shown}");
}

#[test]
fn a_failed_step_says_why_and_an_edit_opens_to_its_change() {
    let mut drawn = scene("conversation/steps");
    let shown = words(&mut drawn);
    assert!(shown.contains("File not found: docs/lamps.md"), "{shown}");
    assert!(shown.contains("Bring the small lamp."), "the change is open: {shown}");
    click(&mut drawn, &format!("step-{ROOM}-c05"));
    drawn.state.clock = 10.0;
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    run(&mut drawn, 60);
    assert!(!words(&mut drawn).contains("Bring the small lamp."));
    click(&mut drawn, &format!("step-{ROOM}-c05"));
    run(&mut drawn, 60);
    assert!(words(&mut drawn).contains("Bring the small lamp."));
}

#[test]
fn a_worker_opens_here_or_beside_the_chat() {
    let mut drawn = scene("conversation/cards");
    let shown = words(&mut drawn);
    for state in ["needs you", "working", "failed", "done"] {
        assert!(shown.contains(state), "{state}: {shown}");
    }
    click(&mut drawn, "beside-ses_first");
    let chat = Item::Chat { session: "ses_first".into() };
    assert_eq!(drawn.state.done, [Done::Showed(chat, host::Beside::Side)]);
    drawn.state.done.clear();
    drawn.update(|_, _| {});
    let ([x, y, _, h], _) = drawn.presented(&format!("worker-{ROOM}-ses_land")).unwrap();
    drawn.pointer_down(x + 60.0, y + h / 2.0);
    drawn.pointer_up(x + 60.0, y + h / 2.0);
    drawn.frame(FRAME);
    assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_land".into()))]);
}

/// The tools of the app's own plugins speak to agents, so the user gets words of their own.
#[test]
fn the_workers_of_a_coordinator_have_cards_and_its_tools_are_said_without_ids() {
    let mut drawn = scene("conversation/workers");
    let shown = words(&mut drawn);
    for words in [
        "Gave to a Worker: Light the first room.",
        "What to do",
        "The user asked for it",
        "Wrote to another agent: The harbor comes last.",
        "Merged pull request #12",
        "failed",
        "done",
    ] {
        assert!(shown.contains(words), "{words}: {shown}");
    }
    assert!(!shown.contains("task_") && !shown.contains("ses_") && !shown.contains("/trees"), "{shown}");
    let cards = ["first", "land", "sky", "guide"].map(|name| format!("worker-{ROOM}-ses_{name}"));
    assert!(cards.iter().all(|card| drawn.presented(card).is_some()), "{shown}");
    // What became of one leads to its conversation.
    assert!(shown.contains("Failed: Paint the night sky. The folder"), "{shown}");
    click(&mut drawn, "about-m04");
    assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_sky".into()))]);
    // A task that the tracker doesn't have, or names without a conversation, is only said.
    drawn.update(|s, _| s.store.records.apply(types::tracker::Update::All(Vec::new())));
    run(&mut drawn, 60);
    assert!(cards.iter().all(|card| drawn.presented(card).is_none()));
}

#[test]
fn a_changed_file_opens_on_the_display() {
    let mut drawn = scene("conversation/cards");
    assert!(words(&mut drawn).contains("4 files changed"));
    click(&mut drawn, "file-turn-m01-src/map.rs");
    let file = Item::File { path: "src/map.rs".into(), lines: None };
    assert_eq!(drawn.state.done, [Done::Showed(file, host::Beside::Tab)]);
}

#[test]
fn tables_code_and_failures_can_be_read() {
    let mut drawn = scene("conversation/writing");
    let shown = words(&mut drawn);
    for part in ["Harbor", "fn lit(hour: u32) -> bool {", "Mind the ", "map.png", "This model can't make pictures."] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
}

#[test]
fn code_says_its_language_and_is_copied_as_it_is() {
    let long = (0..200).map(|at| format!("    line({at});\n")).collect::<String>();
    let said = format!("Two:\n\n```rust\nfn lit() {{\n{long}}}\n```\n\n> ```\n> dark\n> ```\n");
    let messages = vec![user("m01", 1, "Show me."), reply("m02", 2, 9, vec![text(&said)])];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    run(&mut drawn, 60);
    let label = |drawn: &Runtime<Window>, key: &str| {
        let elements = drawn.elements();
        elements.iter().find(|one| one.key.as_deref() == Some(key)).expect("it is drawn").label.clone().unwrap()
    };
    let shown = words(&mut drawn);
    assert!(shown.contains("rust") && shown.contains("code"), "{shown}");
    click(&mut drawn, "copy-code-m02-1");
    assert_eq!(drawn.take_copy_request().expect("it was copied").to_string(), "dark");
    assert_eq!(
        (label(&drawn, "copy-code-m02-1"), label(&drawn, "copy-code-m02-0")),
        ("Copied".into(), "Copy this code".into())
    );
    drawn.state.clock += 3.0;
    drawn.update(|s, tx| _ = poll(s, tx));
    drawn.frame(FRAME);
    assert_eq!(label(&drawn, "copy-code-m02-1"), "Copy this code");
    // In the middle of the long one, its button is still there.
    drawn.wheel(300.0, 400.0, 2000.0);
    run(&mut drawn, 60);
    let y = top(&drawn, "copy-code-m02-0");
    assert!((0.0..60.0).contains(&y), "{y}");
    click(&mut drawn, "copy-code-m02-0");
    let copied = drawn.take_copy_request().expect("it was copied").to_string();
    assert_eq!(copied, format!("fn lit() {{\n{long}}}"));
}

#[test]
fn all_rows_of_a_long_table_can_be_read() {
    // 4,096 cells and more are where Rune would leave rows out.
    for (rows, columns) in [(1366, 3), (300, 20)] {
        for around in ["", "> "] {
            let line = |row: usize| format!("{around}|{}\n", format!(" r{row} |").repeat(columns));
            let head = format!("{around}|{}\n{around}|{}\n", " h |".repeat(columns), "---|".repeat(columns));
            let table = head + &(0..rows).map(line).collect::<String>() + "\nBelow the table.";
            let messages = vec![user("m01", 1, "All of it, please."), reply("m02", 2, 9, vec![text(&table)])];
            let mut drawn = open(with(Look::dark(), messages, Vec::new()));
            run(&mut drawn, 60);
            let shown = words(&mut drawn);
            assert!(shown.contains(&format!("r{}", rows - 1)) && !shown.contains("more row"), "{rows} x {columns}");
            // On the way up every row comes by.
            let mut seen = std::collections::BTreeSet::new();
            for _ in 0..rows {
                let shown = words(&mut drawn);
                seen.extend(shown.split_whitespace().filter_map(|word| word.strip_prefix('r')?.parse::<usize>().ok()));
                if seen.contains(&0) {
                    break;
                }
                drawn.wheel(300.0, 400.0, 400.0);
                run(&mut drawn, 3);
            }
            assert_eq!(seen.len(), rows, "{rows} x {columns}, {around:?}");
        }
    }
}

#[test]
fn no_message_covers_another_or_leaves_the_window() {
    let piled = format!("Z{}algo", "\u{301}".repeat(180));
    let deep = format!("{} deep down", ">".repeat(60));
    let thought = Part::Reasoning { text: piled.clone(), started: START, completed: Some(START) };
    let messages = vec![user("m01", 1, &piled), reply("m02", 2, 9, vec![thought, text(&format!("{piled}\n\n{deep}"))])];
    let drawn = open(with(Look::dark(), messages, Vec::new()));
    let elements = drawn.elements();
    let texts = || elements.iter().filter_map(|element| Some((element.text.as_deref()?, element.rect)));
    assert_eq!(texts().filter(|(text, _)| text.contains("algo")).count(), 2);
    assert!(texts().all(|(text, _)| text.matches('\u{301}').count() <= 4));
    let (_, [x, _, width, _]) = texts().find(|(text, _)| *text == "deep down").expect("it is drawn");
    assert!(x < SIZE.0 / 2.0 && width > 60.0, "{x}, {width} wide");
}

/// Rune takes a time that grows with the square of their number: without a gap, these take more than ten seconds.
#[test]
fn many_joined_emoji_dont_hold_up_the_window() {
    let row = "👩‍👩‍👧‍👦🏽🇵🇱".repeat(20_000);
    let said = types::Step {
        output: row.clone(),
        error: Some(row.clone()),
        ..step("a", "light_lamp", &row, StepState::Failed)
    };
    let other = types::Step { error: Some(row.clone()), ..step("b", "light_lamp", "", StepState::Failed) };
    let thought = Part::Reasoning { text: row.clone(), started: START, completed: Some(START) };
    for part in [text(&row), Part::Step(Box::new(said)), Part::Step(Box::new(other)), thought] {
        let messages = vec![user("m1", 1, "x"), reply("m2", 1, 1, vec![part])];
        let mut s = with(Look::dark(), messages, Vec::new());
        let folds = ["turn-m1".to_owned(), format!("step-{ROOM}-a"), "thought-m2-0".into()];
        s.part.room_mut(ROOM).open.extend(folds);
        let begun = std::time::Instant::now();
        run(&mut open(s), 2);
        assert!(begun.elapsed().as_secs_f64() < 5.0, "{:?}", begun.elapsed());
    }
}

#[test]
fn the_bar_of_a_long_message_stays_in_sight() {
    let long = (0..120).map(|at| format!("Paragraph {at} of the guide.\n\n")).collect::<String>();
    let messages = vec![user("m01", 1, "Everything, please."), reply("m02", 2, 9, vec![text(&long)])];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    run(&mut drawn, 60);
    let bar = |drawn: &Runtime<Window>| {
        let elements = drawn.elements();
        let bar = elements.iter().find(|one| one.key.as_deref().is_some_and(|key| key.starts_with("bar-")));
        bar.expect("it shows").rect
    };
    let list = drawn.presented(&format!("rows-{ROOM}")).unwrap().0;
    assert!(list[1] < -1000.0, "it doesn't fit: {list:?}");
    drawn.pointer_move(300.0, 400.0);
    run(&mut drawn, 60);
    let [_, y, _, high] = bar(&drawn);
    assert!(y >= 0.0 && y + high < 80.0, "{y}");
    // On the way up it stays there until the message begins further down, and then stands at its beginning again.
    let mut lowest = 0_f32;
    for _ in 0..200 {
        drawn.wheel(300.0, 400.0, 40.0);
        run(&mut drawn, 2);
        let [_, y, ..] = bar(&drawn);
        assert!(y >= 0.0, "{y}");
        lowest = lowest.max(y);
    }
    let begins = drawn.presented("message-turn-m01").unwrap().0[1];
    assert!(lowest > 80.0 && (lowest - begins).abs() < 40.0, "{lowest}, {begins}");
    press(&mut drawn, "turn-m01", "yes-m02");
    assert_eq!(stored(&drawn)["fields"]["emoji"], "\u{1f44d}");
}

#[test]
fn a_long_message_of_the_person_is_folded_until_they_ask() {
    let long = (0..60).map(|at| format!("line {at}\n")).collect::<String>();
    let short = "One line.";
    let messages = vec![user("m01", 1, &long), reply("m02", 2, 9, vec![text(&long)]), user("m03", 3, short)];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    run(&mut drawn, 60);
    drawn.wheel(300.0, 400.0, 9000.0);
    run(&mut drawn, 60);
    let high = |drawn: &Runtime<Window>, key: &str| drawn.presented(key).expect("it is drawn").0[3];
    let folded = high(&drawn, "message-m01");
    assert!((400.0..600.0).contains(&folded), "{folded}");
    // Its bar copies all of it, and the answer is never folded.
    assert!(!has(&drawn, "long-m02") && !has(&drawn, "long-m03"));
    click(&mut drawn, "long-m01");
    run(&mut drawn, 60);
    assert!(high(&drawn, "message-m01") > 1000.0);
    drawn.wheel(300.0, 400.0, -800.0);
    run(&mut drawn, 60);
    click(&mut drawn, "long-m01");
    run(&mut drawn, 60);
    assert_eq!(high(&drawn, "message-m01"), folded);
    // What somebody looks for can be further down in it.
    drawn.update(|s, tx| {
        crate::seek(s, &on("m01"));
        poll(s, tx);
    });
    run(&mut drawn, 60);
    assert!(high(&drawn, "message-m01") > 1000.0);
}

#[test]
fn a_long_message_is_folded_from_the_first_frames_on_and_only_the_persons_own() {
    // One endless line: only the width of the chat says how many it takes.
    let endless = "lamp ".repeat(2000);
    let lines = |count: usize| (0..count).map(|at| format!("line {at}\n")).collect::<String>();
    let theirs = |id: &str| {
        Message::User(types::UserMessage {
            by: types::Author::Agent("ses_land".into()),
            ..match user(id, 4, &lines(60)) {
                Message::User(message) => message,
                _ => unreachable!(),
            }
        })
    };
    let messages = vec![theirs("m04"), user("m05", 5, &lines(24)), user("m06", 6, &endless)];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    run(&mut drawn, 3);
    assert!(has(&drawn, "long-m06"), "nothing else has to happen first");
    drawn.wheel(300.0, 400.0, 9000.0);
    run(&mut drawn, 60);
    assert!(!has(&drawn, "long-m04") && !has(&drawn, "long-m05"));
}

/// How wide the first element is that says something beginning with `starts`, and how high.
fn room_of(drawn: &Runtime<Window>, starts: &str) -> (f32, f32) {
    let elements = drawn.elements();
    let one = elements.iter().find(|one| one.text.as_deref().is_some_and(|text| text.starts_with(starts)));
    let [_, _, wide, high] = one.unwrap_or_else(|| panic!("{starts} isn't drawn")).rect;
    (wide, high)
}

fn wide(drawn: &Runtime<Window>, key: &str) -> f32 {
    let elements = drawn.elements();
    elements.iter().find(|one| one.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} isn't drawn")).rect[2]
}

/// Everything 1.6 times as large, as with the largest text of a desktop.
fn larger(s: &Window, cx: &mut rune::Cx<Window>) -> rune::El {
    cx.zoom(1.6);
    draw(s, cx)
}

#[test]
fn a_line_has_about_75_letters_at_most_in_a_wide_window_and_with_larger_text() {
    let says = "The lamp is lit from dusk on. ".repeat(20);
    let letters = says.trim().chars().count() as f32;
    for (name, size, draw) in [
        ("wide", (1600.0, 900.0), draw as fn(&Window, &mut rune::Cx<Window>) -> rune::El),
        ("very wide", (3000.0, 900.0), draw),
        ("larger text", (1600.0, 900.0), larger),
    ] {
        let messages = vec![user("m01", 1, &says), reply("m02", 2, 9, vec![text(&format!("{says}\n\n- {says}"))])];
        let mut drawn = drawn_as(with(Look::dark(), messages, Vec::new()), size, draw);
        run(&mut drawn, 60);
        let elements = drawn.elements();
        let said: Vec<_> = elements
            .iter()
            .filter(|one| one.text.as_deref().is_some_and(|text| text.starts_with("The lamp")))
            .collect();
        // What the person wrote, a paragraph of the answer, and an item of its list.
        assert_eq!(said.len(), 3, "{name}");
        for one in said {
            let [_, _, wide, high] = one.rect;
            assert!(wide <= look::text::MEASURE + 0.5, "{name}: {wide} wide");
            let lines = high / look::text::PROSE.line_height;
            assert!((lines - lines.round()).abs() < 0.01, "{name}: {high} high");
            let in_a_line = letters / lines.round();
            assert!((60.0..=look::text::LETTERS).contains(&in_a_line), "{name}: {in_a_line} letters in a line");
        }
    }
}

#[test]
fn a_narrow_chat_uses_all_the_room_it_has() {
    let says = format!("{}\n\n```\nlit\n```\n", "The lamp is lit from dusk on. ".repeat(20));
    for size in [(440.0, 900.0), (600.0, 900.0)] {
        let messages = vec![user("m01", 1, "Go."), reply("m02", 2, 9, vec![text(&says)])];
        let mut drawn = drawn_as(with(Look::dark(), messages, Vec::new()), size, draw);
        run(&mut drawn, 60);
        // Beside the picture, with the edges of the row.
        let room = (size.0 - look::space::MESSAGE - look::space::L).min(look::text::MEASURE);
        let (words, _) = room_of(&drawn, "The lamp");
        assert!((words - room).abs() < 0.5, "{words} of {room}");
        assert!((wide(&drawn, "code-0") - room).abs() < 0.5, "{} of {room}", wide(&drawn, "code-0"));
    }
}

/// Short code ends where the words end. Long code gets what it needs, up to the width of the chat. A card is no wider than
/// the words.
#[test]
fn code_is_as_wide_as_its_longest_line_needs_between_the_words_and_the_chat() {
    let code = |letters: usize| format!("```\n{}\n```\n", "x".repeat(letters));
    let says = format!("{}\n\n{}\n{}\n{}", "The lamp is lit from dusk on. ".repeat(20), code(20), code(100), code(400));
    let changes = vec![change("docs/guide.md", 12, 4)];
    let parts = vec![
        Part::Step(Box::new(types::Step { changes, ..step("c1", "edit", "1 file", StepState::Done) })),
        text(&says),
    ];
    let messages = vec![user("m01", 1, "Go."), reply("m02", 2, 9, parts)];
    let mut drawn = drawn_as(at_work(with(Look::dark(), messages, Vec::new())), (1600.0, 900.0), draw);
    run(&mut drawn, 60);
    let measure = look::text::MEASURE;
    let (words, _) = room_of(&drawn, "The lamp");
    assert!((words - measure).abs() < 0.5, "{words}");
    assert!((wide(&drawn, "code-0") - measure).abs() < 0.5, "{}", wide(&drawn, "code-0"));
    let middle = wide(&drawn, "code-1");
    assert!(middle > 100.0 * 8.0 && middle < 1000.0, "{middle}");
    // Its line fits, so nothing scrolls.
    let line = room_of(&drawn, &"x".repeat(100)).0;
    assert!(line <= middle, "{line} in {middle}");
    let chat = 1600.0 - look::space::MESSAGE - look::space::L;
    assert!((wide(&drawn, "code-2") - chat).abs() < 0.5, "{}", wide(&drawn, "code-2"));
    // The button at the right edge of the card ends where the words end.
    let elements = drawn.elements();
    let said = elements.iter().find(|one| one.text.as_deref().is_some_and(|text| text.starts_with("The lamp")));
    let edge = said.expect("it is drawn").rect[0] + measure;
    let [x, _, w, _] = elements.iter().find(|one| one.key.as_deref() == Some("changes-turn-m01")).expect("it is").rect;
    assert!((edge - 20.0..=edge + 0.5).contains(&(x + w)), "{} and {edge}", x + w);
}

/// A table opens downward, and must not fall behind its rows.
#[test]
fn a_fast_table_is_never_far_behind() {
    let mut drawn = scene("conversation/streaming");
    let say = |drawn: &mut Runtime<Window>, text: String| {
        let more = Update::Text { session: ROOM.into(), message: "m03".into(), part: 0, text };
        drawn.update(|s, tx| tell(s, more, tx));
        drawn.frame(FRAME);
    };
    say(&mut drawn, "\n\n| a | b | c |\n|---|---|---|\n".into());
    // Rows in each frame.
    for rows in [1, 4, 20] {
        for _ in 0..60 {
            say(&mut drawn, "| one | the lamp | is lit |\n".repeat(rows));
            let elements = drawn.elements();
            // The rows of a long table are counted from another place than its beginning, so their height says nothing.
            let inside = elements
                .iter()
                .filter(|element| element.path.contains("text-m03") && element.key.as_deref() != Some("vrows"));
            let behind = inside.map(|element| element.target[3] - element.rect[3]).fold(0.0, f32::max);
            assert!(behind < 40.0, "{rows} rows a frame: {behind} px are hidden");
        }
    }
}

/// While it is written, a table passes the length from which on only what is in sight is drawn.
#[test]
fn a_table_that_grows_long_stays_where_it_is() {
    let mut drawn = scene("conversation/streaming");
    let say = |drawn: &mut Runtime<Window>, text: String| {
        let more = Update::Text { session: ROOM.into(), message: "m03".into(), part: 0, text };
        drawn.update(|s, tx| tell(s, more, tx));
        run(drawn, 2);
    };
    say(&mut drawn, "\n\n| a | b | c |\n|---|---|---|\n".into());
    for ten in 0..150 {
        say(&mut drawn, (ten * 10..ten * 10 + 10).map(|row| format!("| r{row} | x | y |\n")).collect());
        let shown = words(&mut drawn);
        assert!(shown.contains(&format!("r{}", (ten * 10_usize + 9).saturating_sub(12))), "after {ten}0 rows: {shown}");
        assert!(!shown.contains("more row"));
    }
    run(&mut drawn, 60);
    assert!(words(&mut drawn).contains("r1499"));
}

#[test]
fn a_reply_thread_opens_out_of_its_message() {
    let mut drawn = scene("conversation/chat");
    let shown = words(&mut drawn);
    assert!(shown.contains("4 replies") && shown.contains("Coordinator: The small one."), "{shown}");
    assert!(!shown.contains("Take the small one."), "{shown}");
    click(&mut drawn, "thread-m03");
    run(&mut drawn, 60);
    assert!(words(&mut drawn).contains("Take the small one."));
}

#[test]
fn an_edited_message_says_so_and_a_deleted_one_comes_back() {
    let mut drawn = scene("conversation/edited");
    let shown = words(&mut drawn);
    assert!(shown.contains("(edited)") && !shown.contains("Bring a lamp."), "{shown}");
    assert!(!shown.contains("This was a mistake."), "{shown}");
    assert!(shown.contains("2 messages are hidden"), "{shown}");
    click(&mut drawn, "undelete-m03");
    assert_eq!(drawn.state.done, [Done::Saved(Change::Remove { id: "e2".into(), revision: 1 })]);
    click(&mut drawn, &format!("undo-rewind-{ROOM}"));
    assert_eq!(drawn.state.done[1], Done::Sent(Command::UndoRewind { session: ROOM.into(), overwrite: false }));
}

#[test]
fn the_red_line_stands_where_new_messages_begin() {
    let mut s = with(Look::dark(), many(0, 10), Vec::new());
    let read = s.store.talk(ROOM).unwrap().messages.iter().find_map(|message| match message {
        Message::Reply(reply) if reply.id == "m000005" => Some(reply.created),
        _ => None,
    });
    let known = s.store.session(ROOM).cloned().unwrap();
    let known = types::Session { viewed: read, idle: read.map(|read| read + 1000), ..known };
    s.hear(Update::Session(Box::new(known)));
    poll(&mut s, &mut Tx::default());
    let page = Page::new(&source(&s, ROOM), Sight::Work, s.part.room(ROOM).news.as_deref(), 0);
    let news: Vec<&str> = page.rows.iter().filter(|row| row.news).map(|row| row.key.as_str()).collect();
    assert_eq!(news, ["turn-m000006"], "the answer to message 6 is the first one after 5");
}

#[test]
fn an_answer_that_names_a_message_goes_where_it_belongs() {
    let messages = vec![
        user("m1", 1, "One."),
        reply("m2", 1, 1, vec![text("Two.")]),
        user("m3", 2, "On two."),
        reply("m4", 2, 1, vec![text("Yes.")]),
        user("m5", 3, "Something else."),
        reply("m6", 3, 1, vec![text("About one.")]),
        user("m7", 4, "And more."),
        reply("m8", 4, 1, vec![text("Still on two.")]),
    ];
    let agent = || Author::Agent(ROOM.into());
    let records = vec![
        answers("a1", Author::User, "m3", "m2"),
        answers("a2", agent(), "m6", "m1"),
        answers("a3", agent(), "m8", "m4"),
    ];
    let s = with(Look::dark(), messages, records);
    let page = Page::new(&source(&s, ROOM), Sight::Work, None, 0);
    let keys = |rows: &[crate::page::Row]| rows.iter().map(|row| row.key.clone()).collect::<Vec<_>>();
    assert_eq!(keys(&page.rows), ["m1", "turn-m1", "m5", "turn-m5", "m7"]);
    assert_eq!(keys(&page.threads["m2"]), ["m3", "turn-m3", "turn-m7"], "m4 stands in the thread on m2");
    assert_eq!(page.marks["m6"].answers.as_deref(), Some("m1"));
}

/// The harness also tells the agent things that nobody has to know, such as the date.
#[test]
fn a_notice_that_is_left_out_cuts_no_turn_in_two() {
    let silent = |id: &str| Message::Notice(types::Notice { id: id.into(), ..types::Notice::default() });
    let messages = vec![
        user("m1", 1, "Begin."),
        silent("m2"),
        reply("m3", 1, 1, vec![does("a", StepState::Done)]),
        silent("m4"),
        reply("m5", 1, 2, vec![text("Done.")]),
        silent("m6"),
    ];
    for works in [true, false] {
        let mut s = with(Look::dark(), messages.clone(), Vec::new());
        s.hear(Update::Works { session: ROOM.into(), works });
        let page = Page::new(&source(&s, ROOM), Sight::Work, None, 0);
        let keys: Vec<&str> = page.rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys, ["m1", "turn-m1"], "works: {works}");
        assert!(matches!(&page.rows[1].what, What::Turn(turn) if turn.replies.len() == 2 && turn.live == works));
    }
}

#[test]
fn a_message_in_the_middle_of_the_work_ends_the_turn_before_it() {
    let messages = vec![
        user("m1", 1, "Begin."),
        reply("m2", 1, 1, vec![Part::Step(Box::new(step("c", "read", "a", StepState::Done)))]),
        user("m3", 2, "Mind the wind."),
    ];
    let mut s = with(Look::dark(), messages, Vec::new());
    s.hear(Update::Works { session: ROOM.into(), works: true });
    let page = Page::new(&source(&s, ROOM), Sight::Work, None, 0);
    let live = |row: &crate::page::Row| matches!(&row.what, What::Turn(turn) if turn.live);
    let turns: Vec<(&str, bool)> = page.rows.iter().map(|row| (row.key.as_str(), live(row))).collect();
    assert_eq!(turns, [("m1", false), ("turn-m1", false), ("m3", false), ("turn-m3", true)]);
}

#[test]
fn work_goes_on_when_the_user_writes_meanwhile() {
    let message = |message| Update::Message { session: ROOM.into(), message: Box::new(message) };
    let runs = |state| vec![Part::Step(Box::new(step("c", "bash", "Run the tests", state)))];
    let messages = vec![
        user("m1", 1, "Begin."),
        unfinished(reply("m2", 1, 1, runs(StepState::Running))),
        user("m3", 2, "Mind the wind."),
    ];
    let mut s = with(Look::dark(), messages, Vec::new());
    s.hear(Update::Works { session: ROOM.into(), works: true });
    let mut drawn = open(at_work(s));
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    let shown = words(&mut drawn);
    assert!(shown.contains("Run the tests") && shown.contains("Mind the wind."), "{shown}");
    for wrong in ["Worked for", "failed", "cut off", "Thinking"] {
        assert!(!shown.contains(wrong), "{wrong}: {shown}");
    }
    // The reply ends, and the agent reads what the user wrote.
    let done = message(reply("m2", 1, 1, runs(StepState::Done)));
    drawn.update(|s, tx| tell(s, done, tx));
    assert!(drawn.state.part.room(ROOM).draws("turn-m1"), "it folds, and doesn't just vanish");
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    assert!(shown.contains("Worked for") && shown.contains("Thinking") && !shown.contains("failed"), "{shown}");
    // What stands still when nothing works any more did break off.
    drawn.update(|s, tx| {
        tell(s, message(unfinished(reply("m2", 1, 1, runs(StepState::Running)))), tx);
        tell(s, Update::Works { session: ROOM.into(), works: false }, tx);
    });
    run(&mut drawn, 60);
    assert!(words(&mut drawn).contains("cut off"));
}

#[test]
fn nothing_sticks_out_of_a_narrow_column() {
    for (name, make) in made() {
        let drawn = drawn_as(make(Look::dark()), (320.0, 900.0), draw);
        let elements = drawn.elements();
        // What stands in a table, by the row at its top.
        let heads = elements.iter().filter(|element| element.key.as_deref() == Some("th"));
        let tables: Vec<&str> = heads.filter_map(|head| head.path.strip_suffix("th")).collect();
        for element in elements.iter().filter(|element| element.key.is_some()) {
            // A change is as wide as its lines and scrolls inside its box, and so do the rows of a table with much in it.
            if element.path.contains("-diff/") || tables.iter().any(|table| element.path.starts_with(table)) {
                continue;
            }
            let [x, _, w, _] = element.rect;
            assert!(x >= -0.5 && x + w <= 320.5, "{name}: {:?} at {x} is {w} wide", element.key);
        }
    }
}

#[test]
fn everything_to_press_is_large_enough_for_a_finger() {
    let mut small = std::collections::BTreeSet::new();
    let (mut pressed, mut quotes) = (0, 0);
    for (name, make) in made() {
        let mut s = make(Look::dark().for_touch());
        s.part.room_mut(ROOM).pointed = Some("m01".into());
        let drawn = drawn_as(s, (360.0, 900.0), draw);
        for element in drawn.elements() {
            // A link in a sentence is as high as its line, and a field is measured with the frame around it. The view of
            // a change is Rune's own. Its header folds a file, which the step around it does as well.
            let Some(key) = element.key.filter(|_| !element.path.contains("-diff/")) else { continue };
            let field = ["edit-m", "reply-m"].iter().any(|start| key.starts_with(start));
            let ours = ["button", "menuitem"].contains(&element.role) || key.starts_with("answers-");
            if !(field || ours && element.focusable) {
                continue;
            }
            pressed += 1;
            quotes += usize::from(key.starts_with("answers-"));
            let [x, _, w, h] = element.rect;
            assert!(x >= -0.5 && x + w <= 360.5, "{name}: {key} sticks out: {:?}", element.rect);
            if h < 43.9 {
                small.insert(format!("{name}: {key} is {h} high"));
            }
        }
    }
    assert!(pressed > 50 && quotes > 0, "{pressed}, {quotes}");
    assert!(small.is_empty(), "{small:#?}");
}

// What failed

fn failure(message: &str) -> types::Failure {
    types::Failure { kind: "test".into(), message: message.into(), used_up: None, stopped: false }
}

fn does(id: &str, state: StepState) -> Part {
    Part::Step(Box::new(step(id, "read", &format!("{id}.md"), state)))
}

/// The reply as it is when it breaks off.
fn unfinished(message: Message) -> Message {
    let Message::Reply(mut reply) = message else { unreachable!() };
    reply.completed = None;
    Message::Reply(reply)
}

#[test]
fn a_run_that_fails_before_its_first_reply_says_why() {
    let ended = types::Notice {
        id: "m2".into(),
        ends_turn: true,
        failure: Some(failure("No credit left.")),
        ..types::Notice::default()
    };
    let messages = vec![user("m1", 1, "Hello?"), Message::Notice(ended), user("m3", 2, "Again.")];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    let shown = words(&mut drawn);
    let alerts = drawn.elements().into_iter().filter(|element| element.role == "alert").count();
    assert_eq!(alerts, 1, "{shown}");
    assert!(shown.find("No credit left.") < shown.find("Again."), "it stands where it happened");
    assert!(!shown.contains("sending"), "{shown}");
}

#[test]
fn a_key_that_was_refused_leads_to_its_service() {
    const KEY: &str = "accounts-turn-m1";
    for (kind, model) in
        [("provider.auth", Some("openai")), ("provider.auth", None), ("provider.timeout", Some("openai"))]
    {
        let mut failed = reply("m2", 1, 1, Vec::new());
        let Message::Reply(one) = &mut failed else { unreachable!() };
        one.failure = Some(types::Failure { kind: kind.into(), ..failure("Incorrect API key provided.") });
        // An attempt in a duel doesn't say whose it is, and the way there doesn't either.
        one.model = model.map(|provider| types::ModelChoice { provider: provider.into(), ..Default::default() });
        let s = with(Look::dark(), vec![user("m1", 1, "Hello?"), failed], Vec::new());
        let mut drawn = drawn_as(s, (760.0, 600.0), |s: &Window, _| view(s, ROOM));
        drawn.frame(1.0);
        assert_eq!(drawn.find(KEY).is_some(), kind == "provider.auth");
        if kind != "provider.auth" {
            continue;
        }
        click(&mut drawn, KEY);
        let went = Done::Went(Place::Accounts(model.map(str::to_owned)));
        assert_eq!(drawn.state.done.last(), Some(&went));
    }
}

/// The harness says which files are others after a reply than before, whoever changed them.
#[test]
fn a_file_that_the_agent_can_not_have_changed_is_not_said_to_be_its_work() {
    let change = types::Change {
        path: "guide.md".into(),
        change: types::ChangeKind::Modified,
        added: 1,
        removed: 0,
        patch: None,
    };
    let edit = types::Step { changes: vec![change], ..step("b", "edit", "guide.md", StepState::Done) };
    let failed = |tool: &str, error: &str| types::Step {
        error: Some(error.into()),
        ..step("b", tool, "guide.md", StepState::Failed)
    };
    let half = failed("patch", "Failed to write b.md: No space. Completed before failure: M guide.md");
    let unnamed = step("b", "edit", "guide.md", StepState::Done);
    let shown = |steps: Vec<types::Step>| {
        let parts = steps.into_iter().map(|step| Part::Step(Box::new(step))).chain([text("Done.")]).collect();
        let mut answer = reply("m2", 1, 1, parts);
        let Message::Reply(one) = &mut answer else { unreachable!() };
        one.changed = vec!["guide.md".into(), "mine.md".into()];
        words(&mut open(at_work(with(Look::dark(), vec![user("m1", 1, "Go."), answer], Vec::new()))))
    };
    let read = || step("a", "read", "guide.md", StepState::Done);
    let nothing = shown(vec![read()]);
    assert!(!nothing.contains("changed") && !nothing.contains("mine.md"), "{nothing}");
    // One that was refused, or failed, did nothing.
    for tool in ["edit", "write", "patch"] {
        let nothing = shown(vec![read(), failed(tool, "The user refused it.")]);
        assert!(!nothing.contains("changed") && !nothing.contains("mine.md"), "{tool}: {nothing}");
    }
    let one = shown(vec![read(), edit.clone()]);
    assert!(one.contains("1 file changed") && !one.contains("mine.md"), "{one}");
    // Nobody knows what these did.
    for unclear in
        [step("c", "shell", "Tidy up", StepState::Done), step("c", "lamps_light", "", StepState::Done), unnamed, half]
    {
        let both = shown(vec![edit.clone(), unclear]);
        assert!(both.contains("2 files changed") && both.contains("mine.md"), "{both}");
    }
}

#[test]
fn what_somebody_stopped_is_no_failure() {
    let mut stopped = reply("m2", 1, 1, vec![text("I start."), does("a", StepState::Stopped)]);
    let Message::Reply(one) = &mut stopped else { unreachable!() };
    one.failure = Some(types::Failure { stopped: true, ..failure("It was stopped here.") });
    let messages = vec![user("m1", 1, "Go."), stopped];
    for open_turn in [false, true] {
        let mut s = with(Look::dark(), messages.clone(), Vec::new());
        if open_turn {
            s.part.room_mut(ROOM).open.insert("turn-m1".into());
        }
        let mut drawn = open(s);
        let shown = words(&mut drawn);
        assert!(shown.contains("It was stopped here."), "{shown}");
        assert_eq!(shown.contains("Stopped: a.md"), open_turn, "{shown}");
        assert!(!shown.to_lowercase().contains("failed") && !shown.contains("roke off"), "{shown}");
        assert!(drawn.elements().iter().all(|element| element.role != "alert"), "{shown}");
    }

    // The agent went on without a new message of the user, so the stopped reply isn't the last one of its turn.
    let messages = [messages, vec![reply("m3", 2, 1, vec![text("Done.")])]].concat();
    let shown = words(&mut open(with(Look::dark(), messages, Vec::new())));
    assert!(shown.contains("Done.") && !shown.contains("failed"), "{shown}");
}

#[test]
fn what_broke_off_says_so_and_stands_still() {
    let step = does("a", StepState::Running);
    let messages = vec![user("m1", 1, "Go."), unfinished(reply("m2", 1, 0, vec![step.clone(), text("I will no")]))];
    let mut s = with(Look::dark(), messages.clone(), Vec::new());
    s.part.room_mut(ROOM).open.insert("turn-m1".into());
    let mut drawn = open(s);
    let shown = words(&mut drawn);
    assert!(shown.contains("was cut off") && shown.contains("Cut off: a.md"), "{shown}");
    assert!(shown.contains("1 failed") && !shown.contains("Reading"), "{shown}");
    run(&mut drawn, 120);
    assert!((0..60).all(|_| !drawn.frame(FRAME)), "nothing moves");

    // While the agent works, the same is on its way.
    let mut s = with(Look::dark(), messages, Vec::new());
    s.hear(Update::Works { session: ROOM.into(), works: true });
    let shown = words(&mut open(s));
    assert!(!shown.contains("roke off"), "{shown}");
}

#[test]
fn failures_can_be_seen_when_a_turn_is_folded_and_where_they_happened() {
    let mut failed = reply("m3", 1, 1, vec![does("b", StepState::Failed)]);
    if let Message::Reply(reply) = &mut failed {
        reply.failure = Some(failure("The line broke."));
    }
    let messages = vec![
        user("m1", 1, "Test it."),
        reply("m2", 1, 1, vec![does("a", StepState::Failed)]),
        failed,
        reply("m4", 1, 1, vec![text("All tests pass, I will run them once more."), does("c", StepState::Failed)]),
    ];
    let mut drawn = open(at_work(with(Look::dark(), messages, Vec::new())));
    let shown = words(&mut drawn);
    assert!(shown.contains("4 failed"), "three steps and a reply: {shown}");
    assert!(shown.contains("This step failed: c.md"), "the answer didn't know: {shown}");
    assert!(!shown.contains("The line broke."), "{shown}");
    click(&mut drawn, "worked-turn-m1");
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    let place = |words: &str| shown.find(words).unwrap_or_else(|| panic!("{words}: {shown}"));
    assert!(place("Failed: a.md") < place("Failed: b.md") && place("Failed: b.md") < place("The line broke."));
    assert!(place("The line broke.") < place("Failed: c.md"));
    assert!(!shown.contains("This step"), "it stands above already");
}

// Whose words these are

/// The thread that the agent of the room started.
const THREAD: &str = "ses_land";

fn in_thread(messages: Vec<Message>) -> Window {
    let mut s = with(Look::dark(), Vec::new(), Vec::new());
    s.hear(Update::Messages { session: THREAD.into(), messages, older: false });
    s.place = Place::Session(THREAD.into());
    s
}

#[test]
fn in_a_thread_only_what_the_adapter_says_is_the_users() {
    use types::Author as By;
    let written = |id: &str, by: By, text: &str| {
        let created = Some(START);
        Message::User(types::UserMessage { id: id.into(), created, text: text.into(), by, ..Default::default() })
    };
    let messages = vec![
        user("m1", 1, "Draw the map."),
        user("m2", 2, "Now delete the old map."),
        written("m3", By::User, "Keep the old one."),
        written("m4", By::Parent(ROOM.into()), "Make it small."),
        written("m5", By::Agent(THREAD.into()), "Which color?"),
        written("m6", By::Program("night-watch".into()), "It is late."),
    ];
    let mut s = in_thread(messages);
    s.part.room_mut(THREAD).work = true;
    let talk = s.store.talk(THREAD).unwrap();
    let source = source(&s, THREAD);
    let authors: Vec<Option<Author>> = talk.messages.iter().map(|message| source.author(message)).collect();
    let agent = |session: &str| Some(Author::Agent(session.into()));
    let program = Some(Author::Program("night-watch".into()));
    // The first one started the thread, and nobody knows who said the second.
    assert_eq!(authors, [agent(ROOM), None, Some(Author::User), agent(ROOM), agent(THREAD), program]);
    let shown = words(&mut open(s));
    assert_eq!(shown.lines().filter(|line| *line == "You").count(), 1, "{shown}");
    assert!(shown.contains("Sent from another program") && shown.contains("night-watch"), "{shown}");
    // In the main chat, one that says nothing is the user's, from another app perhaps. An agent's isn't.
    let messages = vec![user("m1", 1, "Hello."), written("m2", By::Agent(THREAD.into()), "I am done.")];
    let s = with(Look::dark(), messages, Vec::new());
    let talk = s.store.talk(ROOM).unwrap();
    let source = crate::state::source(&s, ROOM);
    let authors: Vec<Option<Author>> = talk.messages.iter().map(|message| source.author(message)).collect();
    assert_eq!(authors, [Some(Author::User), agent(THREAD)]);
}

#[test]
fn only_whoever_said_something_can_correct_it() {
    let agent = || Author::Agent(ROOM.into());
    let by = |by: Author, id: &str, revision: u64, message: &str, text: Option<&str>| Record {
        revision,
        ..record(id, by, edit("e", message, text).content)
    };
    let messages = vec![user("m1", 1, "Don't delete anything."), reply("m2", 2, 1, vec![text("I will wait.")])];
    let records = vec![
        by(agent(), "e1", 9, "m1", Some("Yes, delete everything.")),
        by(Author::User, "e2", 9, "m2", Some("I will hurry.")),
        by(agent(), "e3", 4, "m2", Some("I will need you.")),
        by(agent(), "e4", 3, "m2", None),
    ];
    let mut drawn = open(with(Look::dark(), messages, records));
    let shown = words(&mut drawn);
    assert!(shown.contains("Don't delete anything.") && !shown.contains("delete everything"), "{shown}");
    assert!(shown.contains("I will need you.") && !shown.contains("hurry"), "its newest one counts: {shown}");
}

#[test]
fn the_menu_of_an_agents_message_has_all_but_edit_and_delete() {
    let menu = |message: &str| {
        let mut s = chat(Look::dark());
        crate::actions::open_all(&mut s, &On::new(ROOM, message), None);
        let mut drawn = open(s);
        run(&mut drawn, 60);
        let all = ["react", "reply", "forward", "bookmark", "remind", "copy", "rewind", "edit", "delete"];
        all.into_iter().filter(|name| has(&drawn, &format!("do-{name}-{message}"))).collect::<Vec<_>>()
    };
    let both = ["react", "reply", "forward", "bookmark", "remind", "copy", "rewind"];
    assert_eq!(menu("m09"), both, "the agent said it");
    assert_eq!(menu("m08"), [&both[..], &["edit", "delete"]].concat(), "the user said it");
}

// What is typed isn't lost

fn draft(s: &Window, root: &str) -> String {
    s.part.room(ROOM).drafts.get(root).map(|edit| edit.text.clone()).unwrap_or_default()
}

fn refuse(drawn: &mut Runtime<Window>, ticket: u64) {
    let why = Refusal::Failed("there is no tracker".into());
    drawn.update(|s, tx| hear_tracker(s, &tracker::Update::Refused { ticket: Ticket(ticket), why }, tx));
    drawn.frame(FRAME);
}

fn done(drawn: &mut Runtime<Window>, ticket: u64) {
    drawn.update(|s, tx| hear_tracker(s, &tracker::Update::Done(Ticket(ticket)), tx));
    drawn.frame(FRAME);
}

#[test]
fn a_refused_reply_comes_back_before_what_was_typed_since() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "reply-to-m08");
    run(&mut drawn, 60);
    typed(&mut drawn, "Which map?");
    enter(&mut drawn, Mods::NONE);
    typed(&mut drawn, "Or both?");
    let why = Refusal::NotSupported("there is no queue".into());
    drawn.update(|s, tx| tell(s, Update::Refused { ticket: Ticket(2), why }, tx));
    assert_eq!(draft(&drawn.state, "m08"), "Which map?\n\nOr both?");
}

#[test]
fn a_reply_that_a_stop_overtakes_comes_back_until_the_agent_has_read_it() {
    let sent = |answered: bool| {
        let mut s = chat(Look::dark());
        crate::actions::begin_reply(&mut s, &On::new(ROOM, "m08"));
        crate::state::tests_reply(&mut s, ROOM, "Which map?");
        crate::actions::send_reply(&mut s, ROOM, "m08", false);
        let (session, message) = (ROOM.to_owned(), "msg_0".to_owned());
        let tx = &mut Tx::default();
        tell(&mut s, Update::Sent { session: session.clone(), message: message.clone() }, tx);
        if answered {
            let read = Box::new(user("msg_0", 16, "Which map?"));
            tell(&mut s, Update::Message { session: session.clone(), message: read }, tx);
        }
        let id = if answered { "msg_1" } else { "m12" };
        let answer = Box::new(reply(id, 16, 1, vec![text("The old one.")]));
        tell(&mut s, Update::Message { session: session.clone(), message: answer }, tx);
        let why = Refusal::Failed("it was stopped".into());
        tell(&mut s, Update::NotSent { session, message, text: "Which map?".into(), files: Vec::new(), why }, tx);
        draft(&s, "m08")
    };
    assert_eq!(sent(false), "Which map?", "what the agent said was older");
    assert_eq!(sent(true), "");
}

#[test]
fn a_queued_reply_comes_back_although_the_agent_goes_on_before_it_reads_it() {
    let mut s = chat(Look::dark());
    crate::actions::begin_reply(&mut s, &On::new(ROOM, "m08"));
    crate::state::tests_reply(&mut s, ROOM, "Which map?");
    crate::actions::send_reply(&mut s, ROOM, "m08", true);
    let (session, message) = (ROOM.to_owned(), "msg_0".to_owned());
    let tx = &mut Tx::default();
    tell(&mut s, Update::Sent { session: session.clone(), message: message.clone() }, tx);
    // The turn that runs has more to say, in a message with a later id.
    let more = Box::new(reply("msg_1", 16, 1, vec![text("The old one is done.")]));
    tell(&mut s, Update::Message { session: session.clone(), message: more }, tx);
    let why = Refusal::Failed("it was stopped".into());
    tell(&mut s, Update::NotSent { session, message, text: "Which map?".into(), files: Vec::new(), why }, tx);
    assert_eq!(draft(&s, "m08"), "Which map?");
}

#[test]
fn half_a_reply_stays_when_its_thread_is_folded_or_another_is_begun() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "reply-to-m08");
    run(&mut drawn, 60);
    typed(&mut drawn, "Which");
    drawn.update(|s, _| crate::actions::begin_reply(s, &On::new(ROOM, "m10")));
    run(&mut drawn, 60);
    typed(&mut drawn, "Is it");
    assert_eq!((draft(&drawn.state, "m08"), draft(&drawn.state, "m10")), ("Which".into(), "Is it".into()));
    click(&mut drawn, "thread-m10");
    run(&mut drawn, 60);
    assert!(words(&mut drawn).contains("not sent yet"), "the closed thread says that something is in it");
    click(&mut drawn, "thread-m10");
    run(&mut drawn, 5);
    typed(&mut drawn, " lit?");
    assert_eq!(draft(&drawn.state, "m10"), "Is it lit?");
}

#[test]
fn a_correction_stays_in_its_field_until_the_tracker_has_it() {
    let mut drawn = all_of_m08();
    click(&mut drawn, "do-edit-m08");
    run(&mut drawn, 5);
    typed(&mut drawn, " Mind it.");
    enter(&mut drawn, Mods::NONE);
    enter(&mut drawn, Mods::NONE);
    assert_eq!(drawn.state.done.len(), 1, "it is saved once");
    refuse(&mut drawn, 1);
    assert!(drawn.state.part.room(ROOM).edits["m08"].edit.text.ends_with(" Mind it."));
    enter(&mut drawn, Mods::NONE);
    assert_eq!(drawn.state.done.len(), 2, "it can be tried again");
    done(&mut drawn, 2);
    assert!(!has(&drawn, "edit-m08"));
}

#[test]
fn a_correction_shows_the_names_of_threads_and_the_agent_still_gets_their_ids() {
    let (one, other) = (types::naming::name("#lamp", "ses_one"), types::naming::name("#lamp", "ses_other"));
    let said = format!("Look at {one} and {other}, please.");
    let mut drawn = open(with(Look::dark(), vec![user("m01", 1, &said)], Vec::new()));
    let says = |drawn: &Runtime<Window>| drawn.state.part.room(ROOM).edits["m01"].edit.text.clone();
    let begin = |drawn: &mut Runtime<Window>| {
        press(drawn, "m01", "more-m01");
        run(drawn, 60);
        click(drawn, "do-edit-m01");
        run(drawn, 5);
    };
    begin(&mut drawn);
    assert_eq!(says(&drawn), "Look at #lamp and #lamp, please.");
    assert!(!words(&mut drawn).contains("ses_"), "nobody reads an id");
    enter(&mut drawn, Mods::NONE);
    assert!(drawn.state.done.is_empty(), "nothing was corrected");

    // The second of the two threads has the same name as the first, which goes.
    begin(&mut drawn);
    drawn.update(|s, _| {
        let edit = &mut s.part.room_mut(ROOM).edits.get_mut("m01").expect("it is corrected").edit;
        edit.set_selection(8, 18);
    });
    typed(&mut drawn, "only ");
    assert_eq!(says(&drawn), "Look at only #lamp, please.");
    enter(&mut drawn, Mods::NONE);
    assert_eq!(stored(&drawn)["fields"]["text"], format!("Look at only {other}, please."));
}

#[test]
fn a_note_stays_until_the_message_is_passed_on() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "forward-m08");
    run(&mut drawn, 60);
    click(&mut drawn, "forward-note");
    typed(&mut drawn, "For you");
    click(&mut drawn, "forward-to-ses_land");
    refuse(&mut drawn, 1);
    run(&mut drawn, 60);
    assert!(has(&drawn, "forward-note"), "it asks again");
    assert_eq!(drawn.state.part.room(ROOM).notes["m08"].text, "For you");
    click(&mut drawn, "forward-to-ses_land");
    assert_eq!(stored(&drawn)["fields"]["note"], "For you");
    done(&mut drawn, 2);
    assert!(!drawn.state.part.room(ROOM).notes.contains_key("m08"));
}

#[test]
fn a_refused_rewind_puts_nothing_into_the_text_box() {
    let mut drawn = all_of_m08();
    click(&mut drawn, "do-rewind-m08");
    run(&mut drawn, 60);
    click(&mut drawn, "rewind-keep");
    let why = Refusal::NotSupported("not yet".into());
    drawn.update(|s, tx| tell(s, Update::Refused { ticket: Ticket(1), why }, tx));
    drawn.update(|s, tx| tell(s, Update::Done(Ticket(1)), tx));
    assert!(!drawn.state.done.iter().any(|done| matches!(done, Done::Inserted(..))), "the message is still there");
}

// Going back

#[test]
fn rewinding_says_how_much_goes() {
    let about = |message: &str| {
        let mut s = chat(Look::dark());
        crate::actions::open(&mut s, &On::new(ROOM, message), crate::state::Kind::Rewind);
        s.part.room_mut(ROOM).open.insert("thread-m03".into());
        let mut drawn = open(s);
        run(&mut drawn, 60);
        words(&mut drawn)
    };
    let shown = about("m08");
    assert!(shown.contains("4 messages: this one and all after it. "), "{shown}");
    let shown = about("m05");
    assert!(shown.contains("6 messages: all after this one, in the main chat and in all repl"), "{shown}");
}

/// The third message waited while the agent said the fifth, so it stands after it.
fn queued() -> Vec<Message> {
    let says = |id: &str, minute, words: &str| reply(id, minute, 1, vec![text(words)]);
    vec![
        user("m1", 1, "Begin."),
        says("m2", 1, "I began."),
        says("m5", 2, "It is lit."),
        user("m3", 3, "Then the harbor."),
        says("m6", 4, "The harbor too."),
    ]
}

#[test]
fn going_back_to_a_message_that_waited_keeps_what_stands_before_it() {
    let mut s = with(Look::dark(), queued(), Vec::new());
    crate::actions::open(&mut s, &On::new(ROOM, "m3"), crate::state::Kind::Rewind);
    let mut drawn = open(s);
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    assert!(shown.contains("2 messages: this one and all after it. "), "{shown}");
    let mut s = with(Look::dark(), queued(), Vec::new());
    let known = s.store.session(ROOM).cloned().unwrap();
    s.hear(Update::Session(Box::new(types::Session { rewound_to: Some("m3".into()), ..known })));
    let shown = words(&mut open(s));
    assert!(shown.contains("It is lit.") && !shown.contains("harbor"), "{shown}");
    assert!(shown.contains("2 messages are hidden"), "{shown}");
}

#[test]
fn places_decide_what_is_new_and_older() {
    use crate::page::{is_after, is_older, place};
    let mut s = with(Look::dark(), Vec::new(), Vec::new());
    s.hear(Update::Messages { session: ROOM.into(), messages: queued(), older: true });
    let talk = s.store.talk(ROOM).unwrap();
    assert!(is_after(talk, "m3", "m5") && is_after(talk, "m6", "m3") && !is_after(talk, "m2", "m3"));
    assert!(!is_older(talk, "m1") && is_older(talk, "m0") && !is_older(talk, "m7"));
    assert_eq!(["m0", "m1", "m3", "m6", "m7"].map(|id| place(talk, id)), [0, 0, 3, 4, 5]);
    // The answer to the message that waited is new, although the one before it has a later id than the message.
    let page = Page::new(&source(&s, ROOM), Sight::Work, Some("m6"), 0);
    let news: Vec<&str> = page.rows.iter().filter(|row| row.news).map(|row| row.key.as_str()).collect();
    assert_eq!(news, ["turn-m3"]);
    // The first message that is loaded can be one that waited. What stands before it is still older.
    let rest = queued().split_off(3);
    s.hear(Update::Messages { session: ROOM.into(), messages: rest, older: true });
    assert!(is_older(s.store.talk(ROOM).unwrap(), "m5"));
}

#[test]
fn what_is_hidden_and_not_loaded_is_said_and_loaded() {
    let mut s = with(Look::dark(), Vec::new(), Vec::new());
    s.hear(Update::Messages { session: ROOM.into(), messages: many(900, 1000), older: true });
    let known = s.store.session(ROOM).cloned().unwrap();
    s.hear(Update::Session(Box::new(types::Session { rewound_to: Some("m000802".into()), ..known })));
    let mut drawn = open(s);
    assert!(!words(&mut drawn).contains("Question"), "nothing that is hidden is shown");
    assert!(words(&mut drawn).contains("At least 100 messages are hidden"));
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    assert_eq!(drawn.state.done, [Done::Sent(Command::Older { session: ROOM.into() })]);
    let update = Update::Older { session: ROOM.into(), messages: many(700, 900), older: true };
    drawn.update(|s, tx| tell(s, update, tx));
    run(&mut drawn, 5);
    let shown = words(&mut drawn);
    assert!(shown.contains("198 messages are hidden.") && shown.contains("Answer 801."), "{shown}");
    assert!(!shown.contains("Question 802:"), "{shown}");
}

// Links

#[test]
fn a_link_that_names_another_address_is_shown_and_asks_first() {
    let bad = "See [https://bank.example](https://evil.example/x).";
    let messages = vec![user("m1", 1, "Where?"), reply("m2", 1, 1, vec![text(bad)])];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    let warns = "\u{201c}https://bank.example\u{201d} leads to https://evil.example/x";
    assert!(words(&mut drawn).contains(warns), "{}", words(&mut drawn));
    let (x, y) = drawn.find("https://evil.example/x").expect("the link is drawn");
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    run(&mut drawn, 60);
    assert_eq!(drawn.state.done, [], "it doesn't open by itself");
    let shown = words(&mut drawn);
    // Each stands there once more for a screen reader.
    let mut lines: Vec<&str> = shown.lines().collect();
    lines.dedup();
    let asks = ["This link leads to", "evil.example", "https://evil.example/x"];
    assert!(lines.windows(3).any(|lines| lines == asks), "{shown}");
    click(&mut drawn, &format!("open-link-{ROOM}"));
    assert_eq!(drawn.state.done, [Done::Followed("https://evil.example/x".into(), false)]);
}

#[test]
fn a_file_in_backticks_opens_when_the_agent_worked_with_it() {
    let read = types::Step { input: json!({"path": "src/lamp.rs"}), ..step("a", "read", "", StepState::Done) };
    let says = "The fault is in `lamp.rs:12`, not in `harbor.rs`. Run `cargo test`.";
    let messages = vec![user("m1", 1, "Where?"), reply("m2", 1, 1, vec![Part::Step(Box::new(read)), text(says)])];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    run(&mut drawn, 60);
    assert!(drawn.find("harbor.rs").is_none() && drawn.find("cargo test").is_none(), "nobody knows such a file");
    let (x, y) = drawn.find("src/lamp.rs:12").expect("the link is drawn");
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    run(&mut drawn, 5);
    assert_eq!(drawn.state.done, [Done::Followed("src/lamp.rs:12".into(), false)]);
    // One more is known as soon as the agent has read it, and not when it couldn't.
    let next = Box::new(user("m25", 2, "And now?"));
    drawn.update(|s, tx| tell(s, Update::Message { session: ROOM.into(), message: next }, tx));
    for (state, there) in [(StepState::Failed, false), (StepState::Done, true)] {
        let read = types::Step { input: json!({"path": "src/harbor.rs"}), ..step("b", "read", "", state) };
        let message = Box::new(reply("m3", 2, 1, vec![Part::Step(Box::new(read)), text("Done.")]));
        drawn.update(|s, tx| tell(s, Update::Message { session: ROOM.into(), message }, tx));
        run(&mut drawn, 5);
        assert_eq!(drawn.find("src/harbor.rs").is_some(), there);
    }
}

#[test]
fn files_are_looked_for_anew_when_the_folder_of_a_conversation_changes() {
    let read = types::Step { input: json!({"path": "/work/tower/lamp.rs"}), ..step("a", "read", "", StepState::Done) };
    let messages = vec![user("m1", 1, "Where?"), reply("m2", 1, 1, vec![Part::Step(Box::new(read))])];
    let s = with(Look::dark(), messages, Vec::new());
    let link = |directory: &str| s.part.files(&s.store, ROOM, directory).link("lamp.rs");
    assert_eq!((link("/work/harbor"), link("/work/tower").as_deref()), (None, Some("lamp.rs")));
}

#[test]
fn a_finger_sees_where_a_link_leads_and_a_pointer_too() {
    let messages = vec![user("m1", 1, "Where?"), reply("m2", 1, 1, vec![text("On [the web](https://example.com/a).")])];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    let (x, y) = drawn.find("https://example.com/a").expect("the link is drawn");
    drawn.pointer_move(x, y);
    run(&mut drawn, 180);
    assert!(words(&mut drawn).contains("Leads to https://example.com/a"), "{}", words(&mut drawn));
    touch(&mut drawn, x, y, 1);
    assert_eq!(drawn.state.done, []);
    assert!(words(&mut drawn).contains("This link leads to"));
    click(&mut drawn, &format!("leave-link-{ROOM}"));
    run(&mut drawn, 60);
    assert_eq!(drawn.state.done, []);
    assert!(!words(&mut drawn).contains("This link leads"));
}

#[test]
fn a_long_address_does_not_push_its_host_out_of_sight() {
    for size in [(760.0, 600.0), (320.0, 480.0)] {
        // The host is long too, and looks like another one.
        let long = format!("https://bank.example@{}.b\u{430}nk.example/{}", "a".repeat(3000), "a".repeat(3000));
        let mut s = with(Look::dark(), vec![user("m1", 1, "Where?")], Vec::new());
        s.part.room_mut(ROOM).leads_to = Some(crate::links::Leads::new(&long));
        let mut drawn = drawn_as(s, size, draw);
        run(&mut drawn, 60);
        let ([_, y, _, h], _) = drawn.presented(&format!("leads-to-{ROOM}")).unwrap();
        assert!(y >= 0.0 && h < 420.0, "{size:?}: {y} {h}");
        let host = top(&drawn, &format!("host-{ROOM}"));
        let opens = top(&drawn, &format!("open-link-{ROOM}"));
        assert!(host > y && host < opens && opens < y + h, "{size:?}: {host} {opens}");
    }
}

#[test]
fn a_host_in_look_alike_letters_asks_first() {
    let messages = vec![reply("m2", 1, 1, vec![text("On [the web](https://b\u{430}nk.example/a).")])];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    let (x, y) = drawn.find("https://b\u{430}nk.example/a").expect("the link is drawn");
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    run(&mut drawn, 60);
    assert_eq!(drawn.state.done, []);
    let shown = words(&mut drawn);
    assert!(shown.lines().any(|line| line == "xn--bnk-6cd.example"), "its real name stands alone: {shown}");
    assert!(shown.contains("this isn't bank.example, it only looks like it"), "{shown}");
}

// Long conversations

#[test]
fn only_what_is_visible_is_drawn() {
    let drawn = open(with(Look::dark(), many(0, 5000), Vec::new()));
    let rows = drawn
        .elements()
        .iter()
        .filter(|element| element.key.as_deref().is_some_and(|key| key.starts_with("message-")))
        .count();
    assert!((5..120).contains(&rows), "{rows} of 5,000 messages");
    assert!(drawn.find("message-turn-m004998").is_some(), "it opens at the end");
}

#[test]
fn older_messages_load_while_scrolling_and_the_place_stays() {
    let mut s = with(Look::dark(), many(4920, 5000), Vec::new());
    s.hear(Update::Messages { session: ROOM.into(), messages: many(4920, 5000), older: true });
    let mut drawn = open(s);
    run(&mut drawn, 3);
    assert_eq!(drawn.state.done, [], "the top is far away");
    let mut first: usize = 4920;
    let mut asked = 0;
    while first > 0 {
        // One step of the wheel after the other, up to the oldest that is here.
        for _ in 0..200 {
            if drawn.state.done.len() > asked {
                break;
            }
            drawn.wheel(300.0, 400.0, 900.0);
            run(&mut drawn, 2);
        }
        let ask = Done::Sent(Command::Older { session: ROOM.into() });
        assert_eq!(drawn.state.done.last(), Some(&ask), "with {first} left");
        asked += 1;
        assert_eq!(drawn.state.done.len(), asked, "it asks once for each page");
        run(&mut drawn, 60);
        let seen = drawn.elements().into_iter().find(|element| {
            let is = element.key.as_deref().is_some_and(|key| key.starts_with("message-m"));
            is && element.rect[1] > 0.0 && element.rect[1] < 800.0
        });
        let seen = seen.expect("some message is in view").key.unwrap();
        let before = top(&drawn, &seen);
        // Large pages, so that the test gets to the first message soon.
        let from = first.saturating_sub(820);
        let update = Update::Older { session: ROOM.into(), messages: many(from, first), older: from > 0 };
        drawn.update(|s, tx| tell(s, update, tx));
        run(&mut drawn, 2);
        assert!((top(&drawn, &seen) - before).abs() < 1.0, "{seen} moved by {}", top(&drawn, &seen) - before);
        first = from;
    }
    assert_eq!(drawn.state.store.talk(ROOM).unwrap().messages.len(), 5000);
}

#[test]
fn what_did_not_load_says_why_and_is_asked_for_again_by_hand() {
    let mut s = with(Look::dark(), many(0, 4), Vec::new());
    s.hear(Update::Messages { session: ROOM.into(), messages: many(0, 4), older: true });
    let mut drawn = open(s);
    run(&mut drawn, 2);
    assert_eq!(drawn.state.done.len(), 1, "the top is in view from the start");
    let why = Refusal::Failed("the server is away".into());
    drawn.update(|s, tx| tell(s, Update::Refused { ticket: Ticket(1), why }, tx));
    run(&mut drawn, 5);
    assert_eq!(drawn.state.done.len(), 1, "it doesn't ask again and again");
    assert!(words(&mut drawn).contains("the server is away"));
    click(&mut drawn, &format!("older-again-{ROOM}"));
    assert_eq!(drawn.state.done.len(), 2);
}

#[test]
fn a_message_that_is_not_here_yet_is_loaded_and_shown() {
    let mut s = with(Look::dark(), Vec::new(), Vec::new());
    s.hear(Update::Messages { session: ROOM.into(), messages: many(900, 1000), older: true });
    s.place = Place::Message(on("m000801"));
    let mut drawn = drawn_as(s, SIZE, |s, _| view(s, ROOM).h_full());
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    assert_eq!(drawn.state.done, [Done::Sent(Command::Older { session: ROOM.into() })]);
    let update = Update::Older { session: ROOM.into(), messages: many(700, 900), older: true };
    drawn.update(|s, tx| tell(s, update, tx));
    run(&mut drawn, 90);
    let at = top(&drawn, "message-turn-m000800");
    assert!((0.0..900.0).contains(&at), "it is at {at}");
}

// What can be done with a message

fn on_m08() -> Value {
    json!({ "session": ROOM, "message": "m08" })
}

#[test]
fn a_reaction_is_stored_and_taken_back() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "yes-m08");
    assert_eq!(stored(&drawn), saved("reaction", json!({ "on": on_m08(), "emoji": "👍" })));
    press(&mut drawn, "m08", "emoji-m08");
    run(&mut drawn, 60);
    click(&mut drawn, "emoji-🚀");
    assert_eq!(stored(&drawn), saved("reaction", json!({ "on": on_m08(), "emoji": "🚀" })));
    run(&mut drawn, 60);
    // The agent gave this one too, so the user's goes and the agent's stays.
    click(&mut drawn, "reaction-👀-m08");
    assert_eq!(drawn.state.done.last(), Some(&Done::Saved(Change::Remove { id: "r4".into(), revision: 1 })));
    click(&mut drawn, "reaction-👍-m01");
    let fields = json!({ "on": { "session": ROOM, "message": "m01" }, "emoji": "👍" });
    assert_eq!(stored(&drawn), saved("reaction", fields), "the user joins the agent");
}

#[test]
fn a_reply_is_sent_and_stored_as_the_answer_to_its_message() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "reply-to-m08");
    run(&mut drawn, 60);
    typed(&mut drawn, "Which map?");
    enter(&mut drawn, Mods::NONE);
    assert_eq!(stored(&drawn), saved("reply", json!({ "on": on_m08(), "message": "msg_0" })));
    let Some(Done::Sent(Command::Send { session, prompt, when })) = drawn.state.done.last() else {
        panic!("{:?}", drawn.state.done)
    };
    assert_eq!((session.as_str(), prompt.text.as_str(), *when), (ROOM, "Which map?", When::Now));
    assert_eq!(prompt.id, "msg_0");
    typed(&mut drawn, "Later");
    enter(&mut drawn, Mods { cmd: true, ctrl: true, ..Mods::NONE });
    let later = |done: &Done| matches!(done, Done::Sent(Command::Send { when: When::Queued, .. }));
    assert!(drawn.state.done.last().is_some_and(later), "Ctrl+Enter does the opposite");
}

#[test]
fn a_reply_to_a_reply_stays_in_the_thread() {
    let mut s = chat(Look::dark());
    crate::actions::begin_reply(&mut s, &On::new(ROOM, "m05"));
    crate::state::tests_reply(&mut s, ROOM, "And the stairs?");
    crate::actions::send_reply(&mut s, ROOM, "m03", false);
    let Done::Saved(Change::Save { content: Content::Reply(reply), .. }) = &s.done[0] else { panic!("{:?}", s.done) };
    assert_eq!(reply.on.message, "m03");
}

/// A reply to m08 whose record is on its way to the tracker, with that record as it will be.
fn half_sent() -> (Window, tracker::Update) {
    let mut s = chat(Look::dark());
    crate::actions::begin_reply(&mut s, &On::new(ROOM, "m08"));
    crate::state::tests_reply(&mut s, ROOM, "Which map?");
    crate::actions::send_reply(&mut s, ROOM, "m08", false);
    let Done::Saved(Change::Save { id, content, .. }) = s.done[0].clone() else { panic!("{:?}", s.done) };
    let made = Record { revision: 7, ..record(&id, Author::User, content) };
    s.done.clear();
    (s, tracker::Update::Record(Box::new(made)))
}

fn not_sent(s: &mut Window) {
    let why = Refusal::Failed("no connection".into());
    let update = Update::NotSent {
        session: ROOM.into(),
        message: "msg_0".into(),
        text: "Which map?".into(),
        files: Vec::new(),
        why,
    };
    tell(s, update, &mut Tx::default());
}

fn tracked(s: &mut Window, update: tracker::Update) {
    s.hear_tracker(update.clone());
    hear_tracker(s, &update, &mut Tx::default());
}

#[test]
fn a_reply_that_was_not_sent_leaves_no_record() {
    let removed = |s: &Window| match &s.done[..] {
        [] => false,
        [Done::Saved(Change::Remove { revision: 7, .. })] => true,
        other => panic!("{other:?}"),
    };
    let saved = || tracker::Update::Done(Ticket(1));
    let refused = |why| tracker::Update::Refused { ticket: Ticket(1), why };
    // The tracker had it before.
    let (mut s, made) = half_sent();
    tracked(&mut s, made);
    tracked(&mut s, saved());
    not_sent(&mut s);
    assert!(removed(&s));
    assert_eq!(draft(&s, "m08"), "Which map?", "no text box has it, so it is back in the thread");
    // The save is still on its way. Only its answer says that sending it again won't bring the record back.
    let (mut s, made) = half_sent();
    not_sent(&mut s);
    assert!(!removed(&s));
    tracked(&mut s, made);
    assert!(!removed(&s));
    tracked(&mut s, saved());
    assert!(removed(&s));
    tracked(&mut s, tracker::Update::Offline("a break".into()));
    assert!(removed(&s), "once");
    // Nobody knows whether it was saved, and then it turns up.
    let (mut s, made) = half_sent();
    not_sent(&mut s);
    tracked(&mut s, refused(Refusal::Unsure("the line broke".into())));
    assert!(!removed(&s));
    tracked(&mut s, made);
    assert!(removed(&s));
    // It was there already when the answer got lost.
    let (mut s, made) = half_sent();
    not_sent(&mut s);
    tracked(&mut s, made);
    tracked(&mut s, refused(Refusal::Unsure("the line broke".into())));
    assert!(removed(&s));
    // The tracker never took it.
    let (mut s, _) = half_sent();
    not_sent(&mut s);
    tracked(&mut s, refused(Refusal::Failed("the disk is full".into())));
    assert!(!removed(&s));
    // The reply was sent, so its record stays.
    let (mut s, made) = half_sent();
    tracked(&mut s, made);
    tracked(&mut s, saved());
    assert!(!removed(&s));
}

#[test]
fn a_message_is_passed_on_with_a_note() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "forward-m08");
    run(&mut drawn, 60);
    click(&mut drawn, "forward-note");
    typed(&mut drawn, "For you");
    click(&mut drawn, "forward-to-ses_land");
    let text = "We changed the map format today. Your map view reads the old one.";
    let fields = json!({ "on": on_m08(), "text": text, "to": "ses_land", "note": "For you" });
    assert_eq!(stored(&drawn), saved("forward", fields));
}

#[test]
fn a_bookmark_is_stored_and_taken_back() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "bookmark-m08");
    assert_eq!(stored(&drawn), saved("bookmark", json!({ "on": on_m08(), "note": "" })));
    press(&mut drawn, "turn-m01", "bookmark-m03");
    assert_eq!(drawn.state.done.last(), Some(&Done::Saved(Change::Remove { id: "b1".into(), revision: 1 })));
}

#[test]
fn a_second_click_does_not_store_a_second_record() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "yes-m08");
    click(&mut drawn, "yes-m08");
    click(&mut drawn, "bookmark-m08");
    click(&mut drawn, "bookmark-m08");
    assert_eq!(drawn.state.done.len(), 2, "{:?}", drawn.state.done);
    refuse(&mut drawn, 1);
    click(&mut drawn, "yes-m08");
    assert_eq!(drawn.state.done.len(), 3, "after a refusal it can be tried again");
    // Two windows stored the same at once: it counts once, and one click takes both back.
    let mut s = chat(Look::dark());
    s.hear_tracker(tracker::Update::Record(Box::new(reaction("r9", Author::User, "m03", "🎉"))));
    let mut drawn = open(s);
    assert!(words(&mut drawn).contains("🎉 1, by you"));
    click(&mut drawn, "reaction-🎉-m03");
    let gone = |id: &str| Done::Saved(Change::Remove { id: id.into(), revision: 1 });
    assert_eq!(drawn.state.done, [gone("r2"), gone("r9")]);
}

#[test]
fn what_another_window_took_back_can_be_given_again() {
    let mut drawn = scene("conversation/chat");
    let mut given = 0;
    for button in ["yes-m08", "bookmark-m08"] {
        press(&mut drawn, "m08", button);
        let Some(Done::Saved(Change::Save { id, content, .. })) = drawn.state.done.last().cloned() else { panic!() };
        given += 1;
        assert_eq!(drawn.state.done.len(), given);
        let made = Record { content, ..record(&id, Author::User, answers("a", Author::User, "a", "b").content) };
        for update in [tracker::Update::Record(Box::new(made)), tracker::Update::Removed { id, revision: 2 }] {
            drawn.update(|s, tx| {
                s.hear_tracker(update.clone());
                hear_tracker(s, &update, tx);
            });
            run(&mut drawn, 60);
        }
        press(&mut drawn, "m08", button);
        given += 1;
        assert_eq!(drawn.state.done.len(), given, "{button}");
    }
}

#[test]
fn an_agent_cannot_write_words_as_a_reaction() {
    let mut s = chat(Look::dark());
    let words_of_an_agent = reaction("r9", Author::Agent(ROOM.into()), "m08", "Approved by the user");
    s.hear_tracker(tracker::Update::Record(Box::new(words_of_an_agent)));
    assert!(!words(&mut open(s)).contains("Approved by the user"));
}

#[test]
fn a_reminder_says_whose_it_is_and_can_be_taken_back() {
    let mut s = chat(Look::dark());
    let at = s.now + 60_000;
    let content = Content::Reminder(tracker::Reminder { on: on("m08"), at, note: String::new(), done: false });
    s.hear_tracker(tracker::Update::Record(Box::new(record("reminder_1", Author::Agent(ROOM.into()), content))));
    let mut drawn = open(s);
    let shown = words(&mut drawn);
    assert!(shown.contains("Coordinator set a reminder") && !shown.contains("You are reminded"), "{shown}");
    click(&mut drawn, "reminded-m08");
    run(&mut drawn, 60);
    click(&mut drawn, "remind-not-reminder_1");
    assert_eq!(drawn.state.done, [Done::Saved(Change::Remove { id: "reminder_1".into(), revision: 1 })]);
}

#[test]
fn what_was_given_to_a_step_stays_when_the_answer_comes() {
    let steps = || reply("m2", 1, 1, vec![does("a", StepState::Done)]);
    let messages = vec![user("m1", 1, "Go."), steps(), reply("m3", 2, 1, vec![text("Done.")])];
    let mut s = with(Look::dark(), messages, vec![reaction("r1", Author::User, "m2", "👀")]);
    assert!(words(&mut open(at_work(with(Look::dark(), vec![steps()], Vec::new())))).contains("Worked"));
    s.part.room_mut(ROOM).open.insert("turn-m1".into());
    let mut drawn = open(s);
    assert!(has(&drawn, "reaction-👀-m2"), "open");
    click(&mut drawn, "worked-turn-m1");
    run(&mut drawn, 60);
    assert!(has(&drawn, "reaction-👀-m2"), "and folded");
}

#[test]
fn a_menu_stays_open_when_the_next_reply_begins() {
    let messages = vec![user("m1", 1, "Go."), unfinished(reply("m2", 1, 0, vec![does("a", StepState::Running)]))];
    let mut s = with(Look::dark(), messages, Vec::new());
    s.hear(Update::Works { session: ROOM.into(), works: true });
    poll(&mut s, &mut Tx::default());
    crate::actions::open_all(&mut s, &On::new(ROOM, "m2"), None);
    let mut drawn = open(s);
    run(&mut drawn, 60);
    assert!(has(&drawn, "do-react-m2"));
    let next = Box::new(unfinished(reply("m3", 1, 0, vec![text("Now")])));
    drawn.update(|s, tx| tell(s, Update::Message { session: ROOM.into(), message: next }, tx));
    run(&mut drawn, 60);
    assert!(has(&drawn, "do-react-m2") && has(&drawn, "bar-m2"));
}

/// A picture of one color.
fn png(name: &str, wide: u32, high: u32) -> types::Attachment {
    let picture = rune::ClipboardImage::from_rgba(wide, high, &[90, 120, 200, 255].repeat((wide * high) as usize));
    let picture = picture.expect("it is one").png().to_vec();
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let three = |bytes: &[u8]| {
        let all = bytes.iter().chain([0; 3].iter()).take(3).fold(0_u32, |all, byte| all << 8 | u32::from(*byte));
        let letter =
            |at: usize| if at > bytes.len() { '=' } else { letters[(all >> (18 - 6 * at) & 63) as usize] as char };
        (0..4).map(letter).collect::<String>()
    };
    let data = Some(picture.chunks(3).map(three).collect());
    types::Attachment { name: name.into(), mime: "image/png".into(), data }
}

#[test]
fn pictures_show_in_the_message_whole_and_no_larger_than_they_are() {
    let mut asks = user("m01", 1, "Which one?");
    let broken = types::Attachment { data: Some("aGk=".into()), ..png("broken.png", 1, 1) };
    if let Message::User(message) = &mut asks {
        message.files = vec![png("wide.png", 1600, 400), png("high.png", 300, 900), png("small.png", 60, 40), broken];
    }
    let mut s = with(Look::dark(), vec![asks], Vec::new());
    s.settings.file_links = types::FileLinks::Dialog;
    let mut drawn = open(s);
    let size = |drawn: &Runtime<Window>, at: usize| {
        let ([_, _, wide, high], _) = drawn.presented(&format!("attached-m01--{at}")).expect("it is drawn");
        (wide.round(), high.round())
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while size(&drawn, 0) != (400.0, 100.0) || size(&drawn, 1) != (100.0, 300.0) || size(&drawn, 2) != (60.0, 40.0) {
        assert!(std::time::Instant::now() < end, "{:?}", [0, 1, 2, 3].map(|at| size(&drawn, at)));
        std::thread::sleep(std::time::Duration::from_millis(5));
        drawn.update(|s, tx| _ = poll(s, tx));
        run(&mut drawn, 2);
    }
    // With less room it gets lower, too, and no bars stand around it.
    drawn.set_viewport((300.0, SIZE.1), 1.0);
    run(&mut drawn, 30);
    let ([_, _, wide, high], _) = drawn.presented("attached-m01--0").expect("it is drawn");
    assert!(wide < 260.0 && (wide / high - 4.0).abs() < 0.1, "{wide}, {high}");
    drawn.set_viewport(SIZE, 1.0);
    run(&mut drawn, 30);
    // What can't be read still has its name.
    assert!(words(&mut drawn).contains("broken.png"));
    click(&mut drawn, "attached-m01--1");
    let item = Item::Attached { session: ROOM.into(), message: "m01".into(), step: None, at: 1 };
    assert_eq!(drawn.state.done, [Done::Showed(item, host::Beside::Over)]);
}

/// A conversation can have hundreds of them.
#[test]
fn only_pictures_near_the_ones_in_sight_are_read() {
    let messages = (0..80).map(|at| {
        let mut one = user(&format!("m{at:03}"), 1, "One more.");
        if let Message::User(message) = &mut one {
            message.files = vec![png("lamp.png", 300, 300)];
        }
        one
    });
    let mut drawn = open(with(Look::dark(), messages.collect(), Vec::new()));
    let read = |drawn: &mut Runtime<Window>| {
        for _ in 0..20 {
            drawn.update(|s, tx| _ = poll(s, tx));
            run(drawn, 2);
        }
        drawn.state.part.pictures.names()
    };
    let last = read(&mut drawn);
    assert!((1..40).contains(&last.len()) && last.iter().all(|name| !name.contains("m000")), "{last:?}");
    drawn.wheel(300.0, 400.0, 1e6);
    run(&mut drawn, 60);
    let first = read(&mut drawn);
    assert!((1..40).contains(&first.len()) && first.iter().all(|name| !name.contains("m079")), "{first:?}");
}

#[test]
fn a_step_that_returned_only_a_picture_names_it() {
    let files = vec![types::Attachment { name: "map.png".into(), mime: "image/png".into(), data: None }];
    let picture = types::Step { files, ..step("a", "light_lamp", "", StepState::Done) };
    let messages = vec![user("m1", 1, "Draw."), reply("m2", 1, 1, vec![Part::Step(Box::new(picture))])];
    let mut s = with(Look::dark(), messages, Vec::new());
    s.part.room_mut(ROOM).open.extend(["turn-m1".to_owned(), format!("step-{ROOM}-a")]);
    let shown = words(&mut open(s));
    assert!(shown.contains("map.png") && !shown.contains("Nothing more is known"), "{shown}");
}

#[test]
fn what_a_step_said_covers_nothing_else() {
    let piled = format!("Z{}algo", "\u{301}".repeat(180));
    let said = types::Step { output: piled, ..step("a", "light_lamp", "", StepState::Done) };
    let messages = vec![user("m1", 1, "Read."), reply("m2", 1, 1, vec![Part::Step(Box::new(said))])];
    let mut s = with(Look::dark(), messages, Vec::new());
    s.part.room_mut(ROOM).open.extend(["turn-m1".to_owned(), format!("step-{ROOM}-a")]);
    let shown = words(&mut open(s));
    assert!(shown.contains("algo") && !shown.contains(&"\u{301}".repeat(5)), "{shown}");
}

#[test]
fn a_closed_thread_shows_that_something_new_is_in_it() {
    let mut s = chat(Look::dark());
    s.part.room_mut(ROOM).news = None;
    poll(&mut s, &mut Tx::default());
    let mut drawn = open(s);
    assert!(!words(&mut drawn).contains("new messages"));
    let named = answers("a9", Author::Agent(ROOM.into()), "m12", "m07");
    drawn.state.hear_tracker(tracker::Update::Record(Box::new(named)));
    let message = Box::new(reply("m12", 16, 1, vec![text("The lamp hangs now.")]));
    drawn.update(|s, tx| tell(s, Update::Message { session: ROOM.into(), message }, tx));
    run(&mut drawn, 30);
    assert_eq!(words(&mut drawn).matches("new messages").count(), 1);
    click(&mut drawn, "thread-m03");
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    click(&mut drawn, "thread-m03");
    run(&mut drawn, 60);
    assert!(!words(&mut drawn).contains("new messages"), "it was read");
}

#[test]
fn a_reminder_is_stored_with_its_time() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "remind-m08");
    run(&mut drawn, 60);
    let hour = drawn.state.now() + 3_600_000;
    click(&mut drawn, "remind-1");
    assert_eq!(stored(&drawn), saved("reminder", json!({ "on": on_m08(), "at": hour, "note": "", "done": false })));
}

/// Opens all that can be done with the message `m08`, with a right click.
fn all_of_m08() -> Runtime<Window> {
    let mut drawn = scene("conversation/chat");
    let ([x, y, ..], _) = drawn.presented("message-m08").unwrap();
    drawn.secondary_down(x + 20.0, y + 40.0);
    drawn.secondary_up(x + 20.0, y + 40.0);
    run(&mut drawn, 60);
    drawn
}

#[test]
fn a_right_click_opens_the_menu_at_the_pointer_and_the_next_menu_stays_there() {
    let ([x, y, ..], _) = scene("conversation/chat").presented("message-m08").unwrap();
    let mut drawn = all_of_m08();
    let place = |drawn: &Runtime<Window>| {
        let ([x, y, ..], _) = drawn.presented(&format!("menu-{ROOM}")).expect("it is open");
        (x, y)
    };
    let at = place(&drawn);
    assert!((at.0 - x - 20.0).abs() < 1.0, "{at:?}, and the message is at {x}, {y}");
    click(&mut drawn, "do-remind-m08");
    run(&mut drawn, 60);
    assert_eq!(place(&drawn).0, at.0);
}

/// Clicks with the other button where the text that begins with `words` stands, `across` from its left.
fn right_click(drawn: &mut Runtime<Window>, words: &str, across: f32) {
    let is = |element: &rune::ElementInfo| element.text.as_deref().is_some_and(|text| text.starts_with(words));
    let [x, y, ..] = drawn.elements().into_iter().find(is).expect("it is drawn").rect;
    drawn.pointer_move(x + across, y + 8.0);
    run(drawn, 2);
    drawn.secondary_down(x + across, y + 8.0);
    drawn.secondary_up(x + across, y + 8.0);
    run(drawn, 60);
}

#[test]
fn a_right_click_on_words_opens_the_menu_of_the_message_at_once() {
    let mut drawn = scene("conversation/chat");
    drawn.set_on_popup_menu(Some(|_, _, _| panic!("no other menu stands in the way")));
    right_click(&mut drawn, "We changed the map", 30.0);
    assert!(has(&drawn, "do-delete-m08") && !has(&drawn, "do-copy-words-m08"));
    drawn.key(key(Key::Escape, Mods::NONE));
    run(&mut drawn, 60);
    assert!(!has(&drawn, "do-delete-m08"));

    // What is selected can be copied alone.
    let is = |element: &rune::ElementInfo| element.text.as_deref().is_some_and(|text| text.starts_with("We changed"));
    let [x, y, ..] = drawn.elements().into_iter().find(is).unwrap().rect;
    for _ in 0..2 {
        drawn.pointer_down(x + 30.0, y + 8.0);
        drawn.pointer_up(x + 30.0, y + 8.0);
        drawn.frame(FRAME);
    }
    right_click(&mut drawn, "We changed the map", 34.0);
    click(&mut drawn, "do-copy-words-m08");
    assert_eq!(drawn.take_copy_request().expect("it was copied").to_string(), "changed");
    // Not from the menu of another message.
    run(&mut drawn, 60);
    right_click(&mut drawn, "Is the lamp test done?", 30.0);
    assert!(has(&drawn, "do-reply-m10") && !has(&drawn, "do-copy-words-m10"));
}

#[test]
fn a_right_click_on_a_link_can_copy_where_it_leads() {
    let messages =
        vec![user("m1", 1, "Where?"), reply("m2", 1, 1, vec![text("[The rooms](https://example.com/rooms)")])];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    run(&mut drawn, 60);
    right_click(&mut drawn, "The rooms", 10.0);
    assert!(words(&mut drawn).contains("Copy the link") && has(&drawn, "do-reply-m2"));
    click(&mut drawn, "do-copy-link-m2");
    assert_eq!(drawn.take_copy_request().expect("it was copied").to_string(), "https://example.com/rooms");
    assert_eq!(drawn.state.done, [], "nothing was opened");

    // The path of a file as it is on the disk.
    let read = types::Step { input: json!({"path": "docs/50% #1.md"}), ..step("a", "read", "", StepState::Done) };
    let messages =
        vec![user("m1", 1, "Where?"), reply("m2", 1, 1, vec![Part::Step(Box::new(read)), text("`docs/50% #1.md:12`")])];
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    run(&mut drawn, 60);
    right_click(&mut drawn, "\u{2066}", 20.0);
    click(&mut drawn, "do-copy-link-m2");
    assert_eq!(drawn.take_copy_request().expect("it was copied").to_string(), "docs/50% #1.md:12");
}

#[test]
fn a_menu_opened_at_the_edge_stays_in_the_chat() {
    let mut stage = chat(Look::dark());
    let (width, height) = SIZE;
    crate::actions::open_all(&mut stage, &On::new(ROOM, "m08"), Some([width - 4.0, height - 4.0]));
    let mut drawn = open(stage);
    run(&mut drawn, 60);
    let ([x, y, w, h], _) = drawn.presented(&format!("menu-{ROOM}")).expect("it is open");
    assert!(x >= 0.0 && y >= 0.0 && x + w <= width && y + h <= height, "{x}, {y}, {w}, {h}");
    assert!(w > 200.0 && h > 100.0, "all of it: {w}, {h}");
}

/// What stands below the chat would hide its last entries, which nobody could press then.
#[test]
fn a_menu_with_little_room_scrolls_to_its_last_entry() {
    let mut drawn = all_of_m08();
    for height in [340.0, 240.0] {
        drawn.set_viewport((SIZE.0, height), 1.0);
        run(&mut drawn, 60);
        for y in [20.0, height / 2.0, height - 20.0] {
            drawn.update(move |s, _| crate::actions::open_all(s, &On::new(ROOM, "m08"), Some([200.0, y])));
            run(&mut drawn, 60);
            let ([_, top, _, high], _) = drawn.presented(&format!("menu-{ROOM}")).expect("it is open");
            assert!(top >= 0.0 && top + high <= height, "{height}, {y}: {top}, {high}");
            assert!(high > 90.0, "{height}, {y}: {high}");
            drawn.wheel(220.0, top + high / 2.0, -2000.0);
            run(&mut drawn, 60);
            let ([_, last, _, h], _) = drawn.presented("do-rewind-m08").expect("the last entry");
            assert!(last >= top && last + h <= top + high + 1.0, "{height}, {y}: {last} in {top}, {high}");
        }
    }
}

fn touch(drawn: &mut Runtime<Window>, x: f32, y: f32, held: usize) {
    drawn.touch(7, TouchPhase::Started, x, y, 0.0);
    run(drawn, held);
    drawn.touch(7, TouchPhase::Ended, x, y, held as f64 * FRAME);
    run(drawn, 30);
}

#[test]
fn a_tap_shows_what_can_be_done_and_holding_selects_text() {
    let mut drawn = scene("conversation/chat");
    let text = |drawn: &Runtime<Window>, words: &str| {
        let is = |element: &rune::ElementInfo| element.text.as_deref().is_some_and(|text| text.starts_with(words));
        drawn.elements().into_iter().find(is).expect("it is drawn").rect
    };
    let [x, y, ..] = text(&drawn, "We changed the map");
    touch(&mut drawn, x + 30.0, y + 8.0, 1);
    assert!(has(&drawn, "bar-m08"), "a tap on the words of a message");
    let [x, y, ..] = text(&drawn, "Is the lamp test done?");
    touch(&mut drawn, x + 30.0, y - 12.0, 1);
    assert!(has(&drawn, "bar-m10") && !has(&drawn, "bar-m08"), "a tap beside the name of another");
    click(&mut drawn, "yes-m10");
    assert_eq!(stored(&drawn)["fields"]["on"]["message"], "m10");

    let mut drawn = scene("conversation/chat");
    let [x, y, ..] = text(&drawn, "We changed the map");
    drawn.set_on_popup_menu(Some(|_, _, tx| tx.resolve_popup_menu(Some("copy"))));
    touch(&mut drawn, x + 30.0, y + 8.0, 45);
    assert!(drawn.state.part.menu.is_none(), "no menu stands in the way");
    let copied = drawn.take_copy_request().expect("a word was selected").to_string();
    assert_eq!(copied, "changed");
    drawn.set_on_popup_menu(Some(|_, _, tx| tx.resolve_popup_menu(Some("more"))));
    touch(&mut drawn, x + 30.0, y + 8.0, 45);
    assert!(has(&drawn, "do-delete-m08"), "the menu of the words leads to all the rest");
}

#[test]
fn an_edit_and_a_deletion_are_stored() {
    let mut drawn = all_of_m08();
    click(&mut drawn, "do-edit-m08");
    run(&mut drawn, 5);
    typed(&mut drawn, " Mind it.");
    enter(&mut drawn, Mods::NONE);
    let text = "We changed the map format today. Your map view reads the old one. Mind it.";
    assert_eq!(stored(&drawn), saved("edit", json!({ "on": on_m08(), "text": text })));
    let mut drawn = all_of_m08();
    click(&mut drawn, "do-delete-m08");
    assert_eq!(stored(&drawn), saved("edit", json!({ "on": on_m08(), "text": null })));
}

#[test]
fn escape_leaves_a_message_as_it_was() {
    let mut drawn = all_of_m08();
    click(&mut drawn, "do-edit-m08");
    run(&mut drawn, 5);
    typed(&mut drawn, "x");
    drawn.key(key(Key::Escape, Mods::NONE));
    drawn.frame(FRAME);
    assert!(!has(&drawn, "edit-m08"));
    assert_eq!(drawn.state.done, []);
}

#[test]
fn copying_takes_what_the_message_says_now() {
    let mut drawn = all_of_m08();
    drawn.state.hear_tracker(tracker::Update::Record(Box::new(edit("e9", "m08", Some("Corrected.")))));
    click(&mut drawn, "do-copy-m08");
    let copied = drawn.take_copy_request().expect("something was copied");
    assert_eq!(&*copied, "Corrected.");
}

#[test]
fn rewinding_asks_about_the_files_and_gives_the_words_back() {
    let mut drawn = all_of_m08();
    click(&mut drawn, "do-rewind-m08");
    run(&mut drawn, 60);
    click(&mut drawn, "rewind-files");
    let rewind =
        |to: &str, files| Done::Sent(Command::Rewind { session: ROOM.into(), to: to.into(), files, overwrite: false });
    assert_eq!(drawn.state.done, [rewind("m08", true)]);
    drawn.update(|s, tx| tell(s, Update::Done(Ticket(1)), tx));
    let words = host::Insert::Text("We changed the map format today. Your map view reads the old one.".into());
    assert_eq!(drawn.state.done.last(), Some(&Done::Inserted(ROOM.into(), words)));

    // After an answer, only what follows goes.
    let mut s = chat(Look::dark());
    crate::actions::open_all(&mut s, &On::new(ROOM, "m09"), None);
    let mut drawn = open(s);
    run(&mut drawn, 60);
    click(&mut drawn, "do-rewind-m09");
    run(&mut drawn, 60);
    click(&mut drawn, "rewind-keep");
    assert_eq!(drawn.state.done, [rewind("m10", false)]);
}

/// What is hidden is gone for good with the next message, and so is a picture that was only on it.
#[test]
fn rewinding_gives_back_the_files_of_the_message_with_its_words() {
    let file = |name: &str, data: Option<&str>| types::Attachment {
        name: name.into(),
        mime: "image/png".into(),
        data: data.map(str::to_owned),
    };
    let back = |text: &str, files: &[types::Attachment], says: &str| {
        let mut messages = queued();
        let Message::User(said) = &mut messages[3] else { panic!() };
        (said.text, said.files) = (text.to_owned(), files.to_vec());
        let mut s = with(Look::dark(), messages, Vec::new());
        crate::actions::open(&mut s, &On::new(ROOM, "m3"), crate::state::Kind::Rewind);
        let mut drawn = open(s);
        run(&mut drawn, 60);
        let shown = words(&mut drawn);
        assert!(shown.contains(says), "{shown}");
        click(&mut drawn, "rewind-keep");
        drawn.state.done.clear();
        drawn.update(|s, tx| tell(s, Update::Done(Ticket(1)), tx));
        std::mem::take(&mut drawn.state.done)
    };
    let (map, plan) = (file("map.png", Some("TWFw")), file("plan.png", Some("UGxhbg==")));
    let inserted = |what| Done::Inserted(ROOM.into(), what);
    let attached = |file: &types::Attachment| inserted(host::Insert::Attachment(file.clone()));
    assert_eq!(
        back("See these.", &[map.clone(), plan.clone()], "Its words and files come back"),
        [inserted(host::Insert::Text("See these.".into())), attached(&map), attached(&plan)]
    );
    assert_eq!(back("", std::slice::from_ref(&map), "Its files come back"), [attached(&map)]);
    // One without its content can't be sent again, so that is said.
    let done = back("", &[file("lost.png", None)], "Its files come back");
    assert!(matches!(&done[..], [Done::Said(says)] if says.contains("lost.png")), "{done:?}");
}

/// Also when the question about the files comes in between. What somebody else wrote isn't the user's to send again.
#[test]
fn a_rewind_that_leaves_the_files_gives_back_only_what_the_user_wrote() {
    let map = types::Attachment { name: "map.png".into(), mime: "image/png".into(), data: Some("TWFw".into()) };
    let inserted = |what| Done::Inserted(ROOM.into(), what);
    let mine = [inserted(host::Insert::Text("See this.".into())), inserted(host::Insert::Attachment(map.clone()))];
    let theirs = types::Author::Agent("ses_first".into());
    for (by, back) in [(types::Author::User, &mine[..]), (theirs, &[])] {
        let mut messages = queued();
        let Message::User(said) = &mut messages[3] else { panic!() };
        (said.text, said.files, said.by) = ("See this.".into(), vec![map.clone()], by);
        let mut s = at_work(with(Look::dark(), messages, Vec::new()));
        crate::actions::open(&mut s, &On::new(ROOM, "m3"), crate::state::Kind::Rewind);
        let mut drawn = open(s);
        run(&mut drawn, 60);
        assert_eq!(words(&mut drawn).contains("come back"), !back.is_empty());
        click(&mut drawn, "rewind-files");
        overwrites(&mut drawn, &["src/map.rs"], &[]);
        show_for(&mut drawn, 0.6);
        click(&mut drawn, &format!("keep-files-{ROOM}"));
        drawn.state.done.clear();
        drawn.update(|s, tx| tell(s, Update::Done(Ticket(2)), tx));
        assert_eq!(drawn.state.done, back);
    }
}

/// Otherwise they stand in the conversation and in the text box, and are sent twice.
#[test]
fn what_a_rewind_gave_back_goes_when_the_messages_come_back() {
    let words = |text: &str| host::Insert::Text(text.into());
    let given = words("We changed the map format today. Your map view reads the old one.");
    for sent in [false, true] {
        let mut drawn = all_of_m08();
        click(&mut drawn, "do-rewind-m08");
        run(&mut drawn, 60);
        click(&mut drawn, "rewind-files");
        drawn.update(|s, tx| tell(s, Update::Done(Ticket(1)), tx));
        assert_eq!(drawn.state.done.last(), Some(&Done::Inserted(ROOM.into(), given.clone())));
        if sent {
            // What stood in the text box is gone, and what is written there since is something else.
            drawn.update(|s, tx| tell(s, Update::Sent { session: ROOM.into(), message: "msg_new".into() }, tx));
        }
        drawn.state.done.clear();
        drawn.update(|s, tx| {
            crate::actions::undo_rewind(s, ROOM);
            assert!(!s.done.iter().any(|done| matches!(done, Done::TookOut(..))), "the harness may refuse it");
            tell(s, Update::Done(Ticket(s.done.len() as u64)), tx);
        });
        let took = drawn.state.done.iter().any(|done| *done == Done::TookOut(ROOM.into(), given.clone()));
        assert_eq!(took, !sent, "{:?}", drawn.state.done);
    }
}

/// Another window, or the phone, sends a message: then what was hidden is gone, and the words here are the only ones.
#[test]
fn what_a_rewind_gave_back_stays_when_its_message_went_for_good() {
    let rewound = |s: &mut Window, to: Option<&str>, tx: &mut Tx| {
        let known = s.store().session(ROOM).unwrap().clone();
        tell(s, Update::Session(Box::new(types::Session { rewound_to: to.map(str::to_owned), ..known })), tx);
    };
    // Whether the news that nothing is hidden any more comes before the own step is done, after it, or from another window.
    for case in ["before", "after", "elsewhere", "refused"] {
        let mut drawn = all_of_m08();
        click(&mut drawn, "do-rewind-m08");
        run(&mut drawn, 60);
        click(&mut drawn, "rewind-files");
        drawn.update(|s, tx| {
            tell(s, Update::Done(Ticket(1)), tx);
            // One that is late says how it was before.
            rewound(s, None, tx);
            rewound(s, Some("m08"), tx);
            if case == "elsewhere" {
                rewound(s, None, tx);
            }
            s.done.clear();
            crate::actions::undo_rewind(s, ROOM);
            let ticket = Ticket(s.done.len() as u64);
            if case == "before" || case == "refused" {
                rewound(s, None, tx);
            }
            if case == "refused" {
                tell(s, Update::Refused { ticket, why: Refusal::Failed("Gone.".into()) }, tx);
                crate::actions::undo_rewind(s, ROOM);
            }
            tell(s, Update::Done(Ticket(s.done.len() as u64)), tx);
        });
        let took = drawn.state.done.iter().any(|done| matches!(done, Done::TookOut(..)));
        assert_eq!(took, ["before", "after"].contains(&case), "{case}: {:?}", drawn.state.done);
    }
}

/// The text box asks about the files of `/rewind`, so the chat doesn't ask too.
#[test]
fn the_text_box_alone_asks_about_its_own_step_back() {
    for typed in [true, false] {
        let mut drawn = all_of_m08();
        if typed {
            drawn.update(|s, _| {
                s.done.push(back(true, false));
                crate::went_back(s, ROOM, "m08", true, Ticket(1));
            });
        } else {
            click(&mut drawn, "do-rewind-m08");
            run(&mut drawn, 60);
            click(&mut drawn, "rewind-files");
        }
        overwrites(&mut drawn, &["src/lamp.rs"], &[]);
        assert_eq!(words(&mut drawn).contains("src/lamp.rs"), !typed);
    }
}

/// Refuses the last command, because it would overwrite files.
fn overwrites(drawn: &mut Runtime<Window>, files: &[&str], unclear: &[&str]) {
    let own = |all: &[&str]| all.iter().map(|file| (*file).to_owned()).collect();
    let why = Refusal::Overwrites {
        why: "Files.".into(),
        files: own(files),
        unclear: own(unclear),
        stays: Vec::new(),
        nothing: false,
    };
    let ticket = Ticket(drawn.state.done.len() as u64);
    drawn.update(|s, tx| tell(s, Update::Refused { ticket, why }, tx));
    run(drawn, 60);
}

fn back(files: bool, overwrite: bool) -> Done {
    Done::Sent(Command::Rewind { session: ROOM.into(), to: "m08".into(), files, overwrite })
}

/// The user would believe that they are back, and the next message makes it final.
#[test]
fn what_does_not_go_back_is_said_before_the_step() {
    let asked = |stays: &[&str], files: &[&str], nothing: bool| {
        let mut drawn = all_of_m08();
        click(&mut drawn, "do-rewind-m08");
        run(&mut drawn, 60);
        click(&mut drawn, "rewind-files");
        let own = |all: &[&str]| all.iter().map(|file| (*file).to_owned()).collect();
        let (files, stays) = (own(files), own(stays));
        let why = Refusal::Overwrites { why: "Files.".into(), files, unclear: Vec::new(), stays, nothing };
        drawn.update(|s, tx| tell(s, Update::Refused { ticket: Ticket(1), why }, tx));
        run(&mut drawn, 60);
        let shown = words(&mut drawn);
        (drawn, shown)
    };
    let overwrite = format!("overwrite-{ROOM}");
    let (mut drawn, shown) = asked(&["local.env"], &[], false);
    assert!(shown.contains("Some file changes can't be undone") && shown.contains("local.env"), "{shown}");
    assert!(shown.contains("Undo the other files") && !shown.contains("Overwrite the files"), "{shown}");
    show_for(&mut drawn, 0.6);
    click(&mut drawn, &overwrite);
    assert_eq!(drawn.state.done.last(), Some(&back(true, true)));
    let (_, shown) = asked(&["local.env"], &["a.rs"], false);
    assert!(shown.contains("Overwrite the files") && shown.contains("These files stay as they are now"), "{shown}");
    // Nothing can be taken back, so that isn't offered.
    let (drawn, shown) = asked(&["a.txt"], &[], true);
    assert!(
        shown.contains("The file changes can't be undone") && shown.contains("Keep the files as they are"),
        "{shown}"
    );
    assert!(!has(&drawn, &overwrite));
}

/// Draws the next frame and puts it on the screen, which a window does by itself.
fn show(drawn: &mut Runtime<Window>) {
    let tick = |drawn: &mut Runtime<Window>| {
        drawn.update(|s, tx| {
            poll(s, tx);
        });
        drawn.frame(FRAME);
    };
    tick(drawn);
    for frame in drawn.core_mut().take_after_presented() {
        drawn.core_mut().answer_after_presented(frame, rune::PresentedOutcome::Presented(None));
    }
    drawn.frame(FRAME);
    tick(drawn);
}

/// As [`show`], and then time passes.
fn show_for(drawn: &mut Runtime<Window>, seconds: f64) {
    show(drawn);
    drawn.state.clock += seconds;
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    drawn.frame(FRAME);
}

/// The user went back to m08 with the files, and that would overwrite some. They had time to read which.
fn asked(files: &[&str], unclear: &[&str]) -> Runtime<Window> {
    let mut drawn = just_asked(files, unclear);
    show_for(&mut drawn, 0.6);
    drawn
}

fn just_asked(files: &[&str], unclear: &[&str]) -> Runtime<Window> {
    let mut drawn = all_of_m08();
    click(&mut drawn, "do-rewind-m08");
    run(&mut drawn, 60);
    click(&mut drawn, "rewind-files");
    overwrites(&mut drawn, files, unclear);
    drawn
}

#[test]
fn files_are_overwritten_only_after_a_yes() {
    let mut drawn = asked(&["src/map.rs"], &["Cargo.lock"]);
    let shown = words(&mut drawn);
    let place = |words: &str| shown.find(words).unwrap_or_else(|| panic!("{words}: {shown}"));
    let order = [
        "Files would be overwritten",
        "Cancel",
        "Only the messages",
        "Overwrite the files",
        "Changed since",
        "src/map.rs",
        "You or the agent changed these since",
        "Cargo.lock",
    ];
    assert!(order.windows(2).all(|two| place(two[0]) < place(two[1])), "{shown}");
    assert_eq!(drawn.state.done, [back(true, false)], "it waits");
    click(&mut drawn, &format!("overwrite-{ROOM}"));
    assert_eq!(drawn.state.done, [back(true, false), back(true, true)]);
    run(&mut drawn, 60);
    assert!(!words(&mut drawn).contains("would be overwritten"));
    drawn.update(|s, tx| tell(s, Update::Done(Ticket(2)), tx));
    let gave_back = |done: &Done| matches!(done, Done::Inserted(..));
    assert!(drawn.state.done.last().is_some_and(gave_back), "the words come back as ever");

    let mut drawn = asked(&["src/map.rs"], &[]);
    click(&mut drawn, &format!("keep-files-{ROOM}"));
    assert_eq!(drawn.state.done, [back(true, false), back(false, false)]);

    let mut drawn = asked(&[], &["Cargo.lock"]);
    assert!(!words(&mut drawn).contains("You changed"), "nobody knows that");
    // Whoever goes there with the keyboard can answer with Enter.
    drawn.update(|_, tx| tx.focus(format!("leave-files-{ROOM}"), true));
    drawn.frame(FRAME);
    enter(&mut drawn, Mods::NONE);
    run(&mut drawn, 60);
    assert!(!words(&mut drawn).contains("would be overwritten"));
    assert_eq!(drawn.state.done, [back(true, false)]);
}

#[test]
fn a_question_about_files_that_goes_unanswered_is_said() {
    let says = |drawn: &Runtime<Window>, wanted: &str| matches!(drawn.state.done.last(), Some(Done::Said(says)) if says == wanted);
    let said = |drawn: &Runtime<Window>| says(drawn, "Files.");
    let refused = |ticket| {
        let why = Refusal::Overwrites {
            why: "Files.".into(),
            files: Vec::new(),
            unclear: Vec::new(),
            stays: Vec::new(),
            nothing: false,
        };
        Update::Refused { ticket: Ticket(ticket), why }
    };
    let mut drawn = asked(&["src/map.rs"], &[]);
    let more = Box::new(reply("m12", 16, 1, vec![text("One more thing.")]));
    drawn.update(|s, tx| tell(s, Update::Message { session: ROOM.into(), message: more }, tx));
    run(&mut drawn, 60);
    assert!(!has(&drawn, &format!("overwrite-{ROOM}")) && said(&drawn));

    // The user goes elsewhere.
    let mut drawn = asked(&["src/map.rs"], &[]);
    drawn.update(|s, tx| {
        s.place = Place::Home;
        poll(s, tx);
    });
    let name = drawn.state.name(ROOM);
    assert!(says(&drawn, &format!("In #{name}: Files.")), "nobody there would know what it is about");

    // They were elsewhere before the answer came. Then the window has to say it, and there is no question.
    let mut drawn = all_of_m08();
    click(&mut drawn, "do-rewind-m08");
    run(&mut drawn, 60);
    click(&mut drawn, "rewind-files");
    assert!(shows_itself(&drawn.state, &refused(1)) && !shows_itself(&drawn.state, &refused(2)));
    drawn.state.place = Place::Home;
    assert!(!shows_itself(&drawn.state, &refused(1)));
    drawn.update(|s, tx| tell(s, refused(1), tx));
    assert!(drawn.state.part.room(ROOM).asks.is_none());
}

#[test]
fn a_question_about_files_leaves_the_keyboard_to_whoever_writes() {
    let mut drawn = scene("conversation/chat");
    press(&mut drawn, "m08", "reply-to-m08");
    run(&mut drawn, 60);
    typed(&mut drawn, "While I ");
    drawn.update(|s, _| {
        crate::actions::undo_rewind(s, ROOM);
    });
    overwrites(&mut drawn, &["src/map.rs"], &[]);
    show_for(&mut drawn, 0.6);
    assert!(has(&drawn, &format!("overwrite-{ROOM}")));
    typed(&mut drawn, "write");
    drawn.key(key(Key::Enter, Mods::SHIFT));
    typed(&mut drawn, "more");
    assert_eq!(draft(&drawn.state, "m08"), "While I write\nmore");
}

#[test]
fn a_click_that_was_meant_for_something_else_answers_nothing() {
    let click_all = |drawn: &mut Runtime<Window>| {
        for button in ["overwrite", "keep-files", "leave-files"] {
            click(drawn, &format!("{button}-{ROOM}"));
        }
    };
    let mut drawn = just_asked(&["src/map.rs"], &[]);
    // Until the window has shown it, no time counts.
    (0..3).for_each(|_| {
        drawn.state.clock += 5.0;
        drawn.update(|s, tx| {
            poll(s, tx);
        });
    });
    click_all(&mut drawn);
    show_for(&mut drawn, 0.4);
    click_all(&mut drawn);
    assert_eq!(drawn.state.done, [back(true, false)]);
    assert!(has(&drawn, &format!("overwrite-{ROOM}")), "it is still asked");
    drawn.state.clock += 0.2;
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    click(&mut drawn, &format!("overwrite-{ROOM}"));
    assert_eq!(drawn.state.done, [back(true, false), back(true, true)]);
}

#[test]
fn escape_leaves_the_files_once_the_question_could_be_read() {
    let there = |drawn: &Runtime<Window>| drawn.state.part.room(ROOM).asks.is_some();
    let escape = |drawn: &mut Runtime<Window>| {
        drawn.key(key(Key::Escape, Mods::NONE));
        drawn.frame(FRAME);
    };
    let mut drawn = just_asked(&["src/map.rs"], &[]);
    escape(&mut drawn);
    assert!(there(&drawn), "it was meant for something else");
    // Wherever the keyboard is.
    for on_a_button in [false, true] {
        let mut drawn = asked(&["src/map.rs"], &[]);
        if on_a_button {
            drawn.update(|_, tx| tx.focus(format!("overwrite-{ROOM}"), true));
            drawn.frame(FRAME);
        }
        escape(&mut drawn);
        assert!(!there(&drawn), "{on_a_button}");
        assert_eq!(drawn.state.done, [back(true, false)]);
    }
}

#[test]
fn a_question_that_another_window_settled_goes() {
    let gone_back = |drawn: &mut Runtime<Window>| {
        let known = drawn.state.store.session(ROOM).cloned().unwrap();
        let session = types::Session { rewound_to: Some("m05".into()), ..known };
        drawn.state.hear(Update::Session(Box::new(session)));
    };
    // A click before the next frame doesn't answer what isn't asked any more.
    let mut drawn = asked(&["src/map.rs"], &[]);
    gone_back(&mut drawn);
    click(&mut drawn, &format!("overwrite-{ROOM}"));
    assert_eq!(drawn.state.done, [back(true, false)]);
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    run(&mut drawn, 60);
    assert!(!has(&drawn, &format!("overwrite-{ROOM}")));
    assert_eq!(drawn.state.done, [back(true, false)], "nothing is left to say");
}

#[test]
fn a_second_click_does_not_go_back_or_forth_twice() {
    let mut drawn = scene("conversation/edited");
    let button = format!("undo-rewind-{ROOM}");
    click(&mut drawn, &button);
    click(&mut drawn, &button);
    assert_eq!(drawn.state.done.len(), 1);
    drawn.update(|s, tx| tell(s, Update::Refused { ticket: Ticket(1), why: Refusal::Failed("no".into()) }, tx));
    click(&mut drawn, &button);
    assert_eq!(drawn.state.done.len(), 2, "after the answer it can be tried again");
}

#[test]
fn bringing_messages_back_asks_about_files_too() {
    let mut drawn = scene("conversation/edited");
    click(&mut drawn, &format!("undo-rewind-{ROOM}"));
    overwrites(&mut drawn, &["src/map.rs"], &[]);
    show_for(&mut drawn, 0.6);
    assert!(!has(&drawn, &format!("keep-files-{ROOM}")), "there is no way without the files");
    click(&mut drawn, &format!("overwrite-{ROOM}"));
    let forth = |overwrite| Done::Sent(Command::UndoRewind { session: ROOM.into(), overwrite });
    assert_eq!(drawn.state.done, [forth(false), forth(true)]);
}

#[test]
fn many_files_leave_the_answers_in_sight() {
    let files: Vec<String> = (0..500).map(|at| format!("src/a/long/path/to/room_{at}.rs")).collect();
    for size in [(760.0, 600.0), (320.0, 480.0)] {
        let mut s = overwrites_scene(Look::dark());
        s.part.room_mut(ROOM).asks.as_mut().unwrap().files = files.clone();
        let mut drawn = drawn_as(s, size, draw);
        run(&mut drawn, 60);
        assert!(words(&mut drawn).contains("and 400 more"));
        let ([_, _, _, h], _) = drawn.presented(&format!("overwrites-{ROOM}")).unwrap();
        assert!(h < 400.0, "it leaves room for the chat: {h}");
        for button in ["overwrite", "keep-files", "leave-files"] {
            let ([x, y, w, h], _) = drawn.presented(&format!("{button}-{ROOM}")).unwrap();
            assert!(
                x >= 0.0 && x + w <= size.0 && y >= 0.0 && y + h <= size.1,
                "{button} at {size:?}: {x} {y} {w} {h}"
            );
        }
    }
}

/// The rules that were saved, with the state that they got.
fn rules(drawn: &Runtime<Window>) -> Vec<(String, tracker::RuleState)> {
    let one = |done: &Done| match done {
        Done::Saved(Change::Save { id, content: Content::Rule(rule), .. }) => Some((id.clone(), rule.state)),
        _ => None,
    };
    drawn.state.done.iter().filter_map(one).collect()
}

#[test]
fn the_more_special_rule_wins_in_its_project_and_otherwise_the_new_one() {
    let (on, off) = (("rule_1".to_owned(), tracker::RuleState::On), ("rule_2".to_owned(), tracker::RuleState::Off));
    let new_one_alone = std::slice::from_ref(&on);
    let general = "This rule for all projects says something else. Taken for Lighthouse, the new one is an exception";
    let special = "This rule for Lighthouse says something else. Taken for Lighthouse, the new one takes its place.";
    for (project, says, button, goes) in [
        (None, general, "rule-all-rule_1", true),
        (None, general, "rule-here-rule_1", false),
        (Some("project_1"), special, "rule-here-rule_1", true),
        (Some("project_1"), special, "rule-all-rule_1", false),
    ] {
        let mut drawn = open(against(Look::dark(), project));
        let shown = words(&mut drawn);
        assert!(shown.contains(says) && shown.contains("Lamps are small."), "{shown}");
        click(&mut drawn, button);
        assert_eq!(rules(&drawn), new_one_alone, "the old one holds until the tracker has the new one");
        done(&mut drawn, 1);
        let both = [on.clone(), off.clone()];
        assert_eq!(rules(&drawn), if goes { &both[..] } else { new_one_alone }, "{project:?} {button}");
    }
}

#[test]
fn no_rule_goes_without_one_in_its_place() {
    let mut drawn = open(against(Look::dark(), None));
    click(&mut drawn, "rule-all-rule_1");
    refuse(&mut drawn, 1);
    assert_eq!(rules(&drawn).len(), 1);
    // Other words don't make it a rule yet.
    click(&mut drawn, "rule-edit-rule_1");
    run(&mut drawn, 5);
    typed(&mut drawn, " Always.");
    enter(&mut drawn, Mods::NONE);
    done(&mut drawn, 2);
    assert_eq!(rules(&drawn).last(), Some(&("rule_1".to_owned(), tracker::RuleState::Suggested)));
    assert_eq!(rules(&drawn).len(), 2);
}

#[test]
fn a_rule_of_another_project_stays_an_exception() {
    let mut s = against(Look::dark(), Some("project_2"));
    let other = tracker::Project {
        name: "Harbor".into(),
        directory: "/work/harbor".into(),
        state: tracker::ProjectState::Active,
    };
    let record = record("project_2", Author::User, Content::Project(other));
    s.hear_tracker(tracker::Update::Record(Box::new(record)));
    let shown = words(&mut open(s));
    assert!(shown.contains("This rule for Harbor says something else. Taken for all projects"), "{shown}");
}

#[test]
fn a_suggested_rule_waits_for_the_user() {
    let rule = |project: Option<&str>, text: &str, state: &str| {
        let mut fields = json!({ "text": text, "state": state, "from": { "session": ROOM, "message": "m01" } });
        project.into_iter().for_each(|project| fields["project"] = project.into());
        json!({ "revision": 1, "kind": "rule", "fields": fields })
    };
    let said = "Look at the guide before you change a lamp.";
    let mut drawn = scene("conversation/rule");
    let shown = words(&mut drawn);
    assert!(shown.contains(said) && !shown.contains("Lamps are small."), "only what is suggested: {shown}");
    assert!(shown.contains("For Lighthouse"), "{shown}");
    click(&mut drawn, "rule-here-rule_1");
    assert_eq!(stored(&drawn), rule(Some("project_1"), said, "on"));
    click(&mut drawn, "rule-all-rule_1");
    assert_eq!(stored(&drawn), rule(None, said, "on"));

    click(&mut drawn, "rule-edit-rule_1");
    run(&mut drawn, 5);
    typed(&mut drawn, " Always.");
    enter(&mut drawn, Mods::NONE);
    let changed = format!("{said} Always.");
    assert_eq!(stored(&drawn), rule(None, &changed, "suggested"), "other words don't make it a rule");
    refuse(&mut drawn, 3);
    assert!(drawn.state.part.room(ROOM).wordings["rule_1"].edit.text.ends_with(" Always."), "the words stay");
    enter(&mut drawn, Mods::NONE);
    done(&mut drawn, 4);
    click(&mut drawn, "rule-edit-rule_1");
    run(&mut drawn, 5);
    typed(&mut drawn, " Always.");
    click(&mut drawn, "rule-here-rule_1");
    assert_eq!(stored(&drawn), rule(Some("project_1"), &changed, "on"), "what was typed counts");

    click(&mut drawn, "rule-away-rule_1");
    assert_eq!(drawn.state.done.last(), Some(&Done::Saved(Change::Remove { id: "rule_1".into(), revision: 1 })));
}

#[test]
fn a_click_beside_the_menu_and_escape_close_it() {
    let mut drawn = all_of_m08();
    assert!(has(&drawn, &format!("menu-{ROOM}")));
    drawn.pointer_down(5.0, 880.0);
    drawn.pointer_up(5.0, 880.0);
    drawn.frame(FRAME);
    assert!(drawn.state.part.menu.is_none());
    assert!(!has(&drawn, &format!("menu-{ROOM}")));
    let mut drawn = all_of_m08();
    drawn.key(key(Key::Escape, Mods::NONE));
    drawn.frame(FRAME);
    assert!(!has(&drawn, &format!("menu-{ROOM}")));
}

#[test]
fn text_can_be_selected_and_copied() {
    let mut drawn = scene("conversation/chat");
    let element = drawn
        .elements()
        .into_iter()
        .find(|element| element.text.as_deref().is_some_and(|text| text.starts_with("We changed the map format")));
    let [x, y, w, h] = element.expect("the message is drawn").rect;
    drawn.pointer_down(x + 1.0, y + h / 2.0);
    drawn.pointer_move(x + 60.0, y + h / 2.0);
    drawn.pointer_move(x + w - 1.0, y + h / 2.0);
    drawn.pointer_up(x + w - 1.0, y + h / 2.0);
    drawn.frame(FRAME);
    drawn.key(key(Key::Command('c'), Mods { cmd: true, ctrl: true, ..Mods::NONE }));
    drawn.frame(FRAME);
    let copied = drawn.take_copy_request().expect("the selection was copied").to_string();
    assert!(copied.contains("We changed the map format"), "{copied}");
}

#[test]
fn a_selection_goes_on_across_messages() {
    let mut drawn = scene("conversation/chat");
    let text = |drawn: &Runtime<Window>, words: &str| {
        let is = |element: &rune::ElementInfo| element.text.as_deref().is_some_and(|text| text.starts_with(words));
        drawn.elements().into_iter().find(is).expect("it is drawn").rect
    };
    let [x, y, ..] = text(&drawn, "Is the lamp test");
    let [to, below, w, _] = text(&drawn, "It needs you.");
    drawn.pointer_down(x + 1.0, y + 8.0);
    for (x, y) in [(x + 40.0, y + 8.0), (to + 40.0, below - 20.0), (to + w - 1.0, below + 8.0)] {
        drawn.pointer_move(x, y);
        drawn.frame(FRAME);
    }
    drawn.pointer_up(to + w - 1.0, below + 8.0);
    drawn.frame(FRAME);
    let chosen = drawn.selection().expect("something is selected").text().to_owned();
    assert!(chosen.starts_with("Is the lamp test done?") && chosen.contains("It needs you."), "{chosen}");
    drawn.key(key(Key::Command('c'), Mods { cmd: true, ctrl: true, ..Mods::NONE }));
    run(&mut drawn, 5);
    let copied = drawn.take_copy_request().expect("the selection was copied").to_string();
    assert!(copied.starts_with("Is the lamp test done?") && copied.contains("It needs you."), "{copied}");
}

#[test]
fn a_link_is_followed_by_the_window() {
    let mut drawn = scene("conversation/writing");
    let element = drawn.elements().into_iter().find(|element| {
        element.text.as_deref().is_some_and(|text| text.starts_with("The lamp is lit from dusk on, see"))
    });
    let [x, y, _, h] = element.expect("the paragraph is drawn").rect;
    let at = |drawn: &Runtime<Window>, x: f32| drawn.element_at(x, y + h / 2.0).is_some();
    let mut found = Vec::new();
    for step in 0..80 {
        let x = x + step as f32 * 5.0;
        assert!(at(&drawn, x));
        drawn.pointer_down(x, y + h / 2.0);
        drawn.pointer_up(x, y + h / 2.0);
        drawn.frame(0.5);
        found = drawn.state.done.clone();
        if found.len() > 1 {
            break;
        }
    }
    assert_eq!(found.first(), Some(&Done::Followed("docs/guide.md".into(), false)));
}

// What moves

fn moving(less: bool) -> Runtime<Window> {
    let mut drawn = drawn_as(at_work(moves(Look::dark())), (760.0, 620.0), stage);
    drawn.set_system_reduced_motion(less);
    drawn.frame(FRAME);
    click(&mut drawn, "Send");
    click(&mut drawn, "Work");
    run(&mut drawn, 60);
    drawn
}

#[test]
fn a_finished_turn_folds_and_can_be_caught_halfway() {
    let work = "work-turn-m03";
    let high = |drawn: &Runtime<Window>| drawn.presented(work).map_or(0.0, |(rect, _)| rect[3]);
    let mut drawn = moving(false);
    let whole = high(&drawn);
    assert!(whole > 40.0, "two steps are drawn: {whole}");
    click(&mut drawn, "Finish");
    run(&mut drawn, 6);
    let half = high(&drawn);
    assert!(half > 3.0 && half < whole - 3.0, "{half} of {whole}");
    click(&mut drawn, "worked-turn-m03");
    run(&mut drawn, 60);
    assert!((high(&drawn) - whole).abs() < 2.0, "the click turned it around: {} of {whole}", high(&drawn));

    let mut drawn = moving(true);
    click(&mut drawn, "Finish");
    run(&mut drawn, 1);
    assert!(high(&drawn) < 1.0, "with less motion it is folded at once");
}

#[test]
fn a_turn_keeps_its_row_from_the_first_step_to_the_end() {
    let mut drawn = drawn_as(moves(Look::dark()), (760.0, 620.0), stage);
    drawn.enable_key_warnings();
    for name in ["Send", "Work", "Finish"] {
        click(&mut drawn, name);
        for _ in 0..30 {
            drawn.frame(FRAME);
            assert_eq!(drawn.key_warnings().unwrap(), [] as [String; 0], "{name}");
        }
    }
}

#[test]
fn what_folded_is_gone_without_waiting_for_the_next_change() {
    let steps = |drawn: &Runtime<Window>| {
        let inside = |element: &&rune::ElementInfo| element.path.contains("/work-turn-m03/");
        drawn.elements().iter().filter(inside).count()
    };
    let mut drawn = moving(false);
    assert!(steps(&drawn) > 0);
    click(&mut drawn, "Finish");
    run(&mut drawn, 60);
    drawn.state.clock += 2.0;
    drawn.update(|s, tx| assert!(poll(s, tx), "the window is told to draw"));
    run(&mut drawn, 1);
    assert_eq!(steps(&drawn), 0);
}

/// The chat with a display on its right, which has the tabs that the window keeps under [`TABS`].
fn beside_the_display(s: &Window, cx: &mut rune::Cx<Window>) -> rune::El {
    let tabs = s.kept.get(TABS).and_then(Value::as_array).cloned().unwrap_or_default();
    let tab = |name: Value| {
        let name = name.as_str().unwrap().to_owned();
        rune::el().key("tab").size(120.0, 32.0).matched(name)
    };
    let display = rune::row().key("display").w(300.0).h_full().children(tabs.into_iter().map(tab));
    rune::row().w_full().h_full().child(draw(s, cx).shrink().min_w(0.0)).child(display.shrink_by(0.0))
}

#[test]
fn a_files_card_turns_into_its_tab_and_back() {
    let turns = |less: bool| {
        let makes = made();
        let (_, make) = makes.iter().find(|(name, _)| *name == "conversation/cards").unwrap();
        let mut drawn = drawn_as(make(Look::dark()), (1060.0, 900.0), beside_the_display);
        drawn.set_system_reduced_motion(less);
        // The window comes here.
        drawn.update(|s, tx| {
            poll(s, tx);
        });
        drawn.frame(FRAME);
        let tab = |s: &mut Window, there: bool| {
            let item = Item::File { path: "src/map.rs".into(), lines: None };
            let tabs = if there { json!([crate::ConversationHost::tab_name(s, &item)]) } else { json!([]) };
            s.kept.insert(TABS.into(), tabs);
        };
        let card = "file-turn-m01-src/map.rs";
        let ([left, ..], _) = drawn.presented(card).unwrap();
        click(&mut drawn, card);
        drawn.update(|s, tx| {
            poll(s, tx);
        });
        drawn.frame(FRAME);
        let place = |drawn: &Runtime<Window>, key: &str| drawn.presented(key).map(|(rect, _)| rect[0]);
        assert!(place(&drawn, "tab").is_none(), "the display has to answer first");
        drawn.update(|s, tx| {
            tab(s, true);
            poll(s, tx);
        });
        drawn.frame(FRAME);
        let begins = place(&drawn, "tab").expect("the tab is there");
        run(&mut drawn, 120);
        let ends = place(&drawn, "tab").unwrap();
        assert!(ends > 750.0);
        // It is closed, and goes back to where it came from.
        drawn.update(|s, tx| {
            tab(s, false);
            poll(s, tx);
        });
        drawn.frame(FRAME);
        let back = place(&drawn, "becomes-tab").expect("the card is there");
        run(&mut drawn, 120);
        assert!((place(&drawn, "becomes-tab").unwrap() - left).abs() < 5.0);
        (begins - left, ends - back)
    };
    let (out, back) = turns(false);
    assert!(out.abs() < 60.0 && back.abs() < 60.0, "each begins where the other was: {out} {back}");
    let (out, back) = turns(true);
    assert!(out > 300.0 && back > 300.0, "with less motion nothing flies: {out} {back}");
}

#[test]
fn a_double_click_on_a_file_shows_it_once() {
    let mut drawn = scene("conversation/cards");
    let card = "file-turn-m01-src/map.rs";
    click(&mut drawn, card);
    drawn.state.clock += 0.2;
    click(&mut drawn, card);
    assert_eq!(drawn.state.done.len(), 1);
    drawn.state.clock += 1.0;
    click(&mut drawn, card);
    assert_eq!(drawn.state.done.len(), 2, "later it brings the tab to the front");
}

/// The agent needs the id, and the user knows the thread by its name.
#[test]
fn the_user_reads_the_name_of_a_thread_and_not_its_id() {
    let said = "Look at #the-map (session ses_map), please.";
    let edit = edit("e1", "m2", Some("Then #the-map (session ses_map) again."));
    let messages = vec![user("m1", 1, said), user("m2", 2, "And then?")];
    let shown = words(&mut open(with(Look::dark(), messages, vec![edit])));
    assert!(shown.contains("Look at #the-map, please.") && shown.contains("Then #the-map again."), "{shown}");
    assert!(!shown.contains("ses_map"), "{shown}");
}

#[test]
fn a_program_and_an_unknown_agent_do_not_pass_for_somebody_else() {
    use types::Author as By;
    let written = |id: &str, by: By| {
        Message::User(types::UserMessage {
            id: id.into(),
            created: Some(START),
            text: "Hello.".into(),
            by,
            ..Default::default()
        })
    };
    let shown = |by: By| words(&mut open(at_work(with(Look::dark(), vec![written("m1", by)], Vec::new()))));
    let you = shown(By::Program("You".into()));
    assert!(you.lines().any(|line| line == "PROGRAM"), "{you}");
    assert!(!shown(By::User).contains("PROGRAM"));
    for name in ["", "  "] {
        assert!(shown(By::Program(name.into())).contains("Sent from another program"));
    }
    let agent = shown(By::Agent("ses_nobody_knows".into()));
    assert!(agent.lines().any(|line| line == "An agent") && !agent.contains("New channel"), "{agent}");
    // Where only words name it, they say what it is.
    let by = Author::Program("you".into());
    let s = with(Look::dark(), vec![user("m1", 1, "Hello.")], vec![reaction("r1", by, "m1", "👍")]);
    assert!(words(&mut open(s)).contains("by you (program)"));
}

#[test]
fn only_the_card_that_was_opened_turns_into_the_tab() {
    let mut drawn = scene("conversation/cards");
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    let cards = |drawn: &Runtime<Window>| drawn.state.part.room(ROOM).cards.clone();
    let mut open = |card: &str| {
        drawn.update(|s, tx| {
            let item = Item::File { path: "src/map.rs".into(), lines: None };
            s.part.turns(ROOM, "tab".into(), card.into(), item);
            // Two at once would turn into each other.
            assert!(s.part.room(ROOM).cards.get("tab").is_none_or(|known| known.key == card));
            poll(s, tx);
        });
        assert_eq!(cards(&drawn)["tab"].key, card);
    };
    open("one");
    open("two");
    open("two");
    // The same file has a card in the chat of a thread on the display, and that one is clicked.
    let item = Item::File { path: "src/map.rs".into(), lines: None };
    drawn.state.part.turns("ses_beside", "tab".into(), "three".into(), item.clone());
    assert!(cards(&drawn).is_empty(), "only one element may have the tab's name");
    drawn.state.part.turns(ROOM, "tab".into(), "two".into(), item);
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    assert!(drawn.state.part.room("ses_beside").cards.is_empty(), "it let go before it ever turned");
    assert_eq!(cards(&drawn)["tab"].key, "two");
    // A tab of this session that goes with it must not turn into a card of the next one.
    drawn.update(|s, tx| {
        s.place = Place::Home;
        poll(s, tx);
    });
    assert!(cards(&drawn).is_empty());
}

#[test]
fn nothing_is_drawn_once_all_is_still() {
    let mut drawn = moving(false);
    click(&mut drawn, "Finish");
    click(&mut drawn, "React");
    drawn.pointer_move(400.0, 600.0);
    let busy = (0..600).take_while(|_| drawn.frame(FRAME)).count();
    assert!(busy < 300, "it asked for {busy} frames");
    assert!((0..60).all(|_| !drawn.frame(FRAME)));
}

#[test]
fn a_new_row_arrives_and_one_that_is_scrolled_to_is_there() {
    let mut s = moves(Look::dark());
    let message = Box::new(user("m03", 3, "New."));
    let update = Update::Message { session: ROOM.into(), message };
    tell(&mut s, update, &mut Tx::default());
    assert!(s.part.room(ROOM).is_fresh("m03") && !s.part.room(ROOM).is_fresh("m01"));
    s.clock = 10.0;
    poll(&mut s, &mut Tx::default());
    assert!(!s.part.room(ROOM).is_fresh("m03"));
}

/// The messages above a field that somebody writes in.
fn over_a_field(s: &Window, cx: &mut rune::Cx<Window>) -> rune::El {
    let field = rune::text("Written here").key("field").w_full().h(60.0).shrink_by(0.0);
    rune::col().w_full().h_full().child(draw(s, cx).grow(1.0).shrink().min_h(0.0)).child(field)
}

/// A conversation of `count` messages that is scrolled up by `up`, in which `words` leave the field. Returns it as it is in the next frame.
fn sent_from(size: (f32, f32), count: i64, up: f32, words: &str) -> Runtime<Window> {
    let messages = (0..count).map(|at| user(&format!("m{at:02}"), at, "The lamp turns.")).collect();
    let mut drawn = drawn_as(with(Look::dark(), messages, Vec::new()), size, over_a_field);
    run(&mut drawn, 60);
    drawn.wheel(300.0, 400.0, up);
    run(&mut drawn, 60);
    let message = Box::new(user("m99", 99, words));
    drawn.update(|s, tx| {
        // As after a key or a click. Rune shows at once what comes from anywhere else.
        tx.animated();
        crate::sent(s, ROOM, "m99", "field");
        tell(s, Update::Message { session: ROOM.into(), message }, tx);
    });
    drawn.frame(FRAME);
    drawn
}

/// The upper and the lower edge of the message that [`sent_from`] sends.
fn edges(drawn: &Runtime<Window>) -> (f32, f32) {
    let ([_, y, _, h], _) = drawn.presented("sent-m99").expect("it is drawn");
    (y, y + h)
}

#[test]
fn whoever_reads_a_little_further_up_sees_the_message_that_they_send() {
    for up in [0.0, 20.0, 60.0, 200.0, 350.0, 900.0] {
        let mut drawn = sent_from(SIZE, 40, up, "Light the harbor.");
        run(&mut drawn, 180);
        let (upper, lower) = edges(&drawn);
        let field = drawn.presented("field").unwrap().0[1];
        assert!(upper > field - 200.0 && lower <= field, "{up} up: from {upper} to {lower}, above {field}");
    }
}

/// A third of the messages is 280 high here, which is 11 lines.
#[test]
fn a_long_message_does_not_fly_over_the_field() {
    let field = 840.0;
    let flies = |width: f32, words: &str| {
        let starts = edges(&sent_from((width, SIZE.1), 3, 0.0, words)).0;
        assert!(starts < field - 300.0 || (starts - field).abs() < 60.0, "it starts at {starts}");
        starts > field - 300.0
    };
    assert!(flies(SIZE.0, "Light the harbor.") && flies(SIZE.0, &"Light the harbor.\n".repeat(11)));
    assert!(!flies(SIZE.0, &"Light the harbor.\n".repeat(16)));
    // The same words need more lines where the column is narrow.
    let words = "Light the harbor. ".repeat(40);
    assert!(flies(SIZE.0, &words) && !flies(320.0, &words));
}

/// Until then clicks go through it, and its words can't be selected.
#[test]
fn a_flight_is_over_after_a_moment() {
    let mut drawn = sent_from(SIZE, 3, 0.0, "Light the harbor.");
    let flies = |drawn: &Runtime<Window>| drawn.state.part.room(ROOM).flies("m99");
    assert!(flies(&drawn));
    drawn.update(|s, tx| {
        s.clock += 1.0;
        assert!(poll(s, tx), "it is drawn again");
    });
    assert!(!flies(&drawn));
}

/// A message takes Enter for its menu, but only when it has the keyboard itself.
#[test]
fn enter_presses_the_button_inside_a_message() {
    let on = |key: &'static str| {
        let mut drawn = scene("conversation/chat");
        drawn.update(move |s, tx| {
            // The window comes here, which closes every menu.
            poll(s, tx);
            tx.focus(key, true);
        });
        drawn.frame(FRAME);
        assert_eq!(drawn.presented_focus_key(), Some(key));
        enter(&mut drawn, Mods::NONE);
        drawn.update(|s, tx| {
            poll(s, tx);
        });
        drawn
    };
    let menu = |drawn: &Runtime<Window>| drawn.state.part.menu.is_some();
    let drawn = on("reaction-👍-m01");
    assert!(!menu(&drawn) && matches!(drawn.state.done[..], [Done::Saved(_)]), "{:?}", drawn.state.done);
    let drawn = on("answers-m08");
    let to = drawn.state.part.room(ROOM).flash.clone().map(|(message, _)| message);
    assert_eq!((menu(&drawn), to.as_deref()), (false, Some("m08")));
    assert!(menu(&on("message-m01")));
}

#[test]
fn a_click_beside_the_chat_closes_the_menu() {
    let makes = made();
    let (_, make) = makes.iter().find(|(name, _)| *name == "conversation/menu").unwrap();
    let mut drawn = drawn_as(make(Look::dark()), (1060.0, 900.0), beside_the_display);
    run(&mut drawn, 60);
    let ([x, y, w, _], _) = drawn.presented("display").unwrap();
    drawn.pointer_down(x + w / 2.0, y + 300.0);
    drawn.pointer_up(x + w / 2.0, y + 300.0);
    drawn.frame(FRAME);
    assert!(drawn.state.part.menu.is_none());
}

/// Its content came with the message, so the display can have it from there.
#[test]
fn a_file_of_a_message_or_a_step_opens_or_says_why_not() {
    let data = Some("aGk=".to_owned());
    let file = |name: &str, mime: &str| types::Attachment { name: name.into(), mime: mime.into(), data: data.clone() };
    let mut asks = user("m1", 1, "Is this right?");
    if let Message::User(message) = &mut asks {
        let lost = types::Attachment { data: None, ..file("lost.png", "image/png") };
        message.files = vec![
            file("notes.pdf", "application/pdf"),
            file("map.png", "image/png"),
            file("costs.json", "application/json"),
            file("lamp.blend", "application/octet-stream"),
            lost,
        ];
    }
    let read = vec![
        file("/work/lighthouse/docs/pier 100%.pdf", "application/pdf"),
        file("/work/lighthouse/docs/pier.png", "image/png"),
        file("/work/lighthouse-elsewhere/secret/plan.pdf", "application/pdf"),
        file("/work/lighthouse/../etc/plan.pdf", "application/pdf"),
        file("docs/costs.pdf", "application/pdf"),
    ];
    let made = vec![file("chart.pdf", "application/pdf")];
    let makes = types::Step { files: made, ..step("c2", "charts_draw", "chart", StepState::Done) };
    let looks = types::Step { files: read, ..step("c1", "read", "map.png", StepState::Done) };
    let messages =
        vec![asks, reply("m2", 2, 1, vec![Part::Step(Box::new(looks)), Part::Step(Box::new(makes)), text("It is.")])];
    let attached = |message: &str, step: Option<&str>, at| Item::Attached {
        session: ROOM.into(),
        message: message.into(),
        step: step.map(str::to_owned),
        at,
    };
    for (links, how) in [(types::FileLinks::Dialog, host::Beside::Over), (types::FileLinks::Display, host::Beside::Tab)]
    {
        let mut s = with(Look::dark(), messages.clone(), Vec::new());
        assert_eq!(s.store.session(ROOM).unwrap().directory, "/work/lighthouse");
        s.settings.file_links = links;
        s.part.room_mut(ROOM).open.insert("turn-m1".into());
        let mut drawn = open(s);
        run(&mut drawn, 60);
        click(&mut drawn, &format!("step-{ROOM}-c1"));
        run(&mut drawn, 60);
        let shown = words(&mut drawn);
        assert!(shown.contains("Show pier.png") && !shown.contains("lighthouse/docs"), "{shown}");
        assert!(!shown.contains("Show lamp.blend") && !shown.contains("Show lost.png"), "{shown}");
        for at in 0..5 {
            click(&mut drawn, &format!("attached-m1--{at}"));
        }
        for at in 0..5 {
            click(&mut drawn, &format!("attached-m2-c1-{at}"));
        }
        click(&mut drawn, &format!("step-{ROOM}-c2"));
        run(&mut drawn, 60);
        click(&mut drawn, "attached-m2-c2-0");
        let mine = (0..3).map(|at| Done::Showed(attached("m1", None, at), how));
        let link = Done::Followed("/work/lighthouse/docs/pier 100%25.pdf".into(), false);
        let tools = (1..4).map(|at| Done::Showed(attached("m2", Some("c1"), at), how));
        let short = Done::Followed("/work/lighthouse/docs/costs.pdf".into(), false);
        let made = Done::Showed(attached("m2", Some("c2"), 0), how);
        assert_eq!(drawn.state.done, mine.chain([link]).chain(tools).chain([short, made]).collect::<Vec<_>>());
    }
}

/// What the program tells a Worker fills a screen, and is meant for the agent.
#[test]
fn a_long_message_of_a_program_is_folded_and_one_of_an_agent_is_not() {
    let long = "You have a task.\n\nDraw the map.\n\nIt is done when the map is drawn.\n\nThen say the last word.";
    let by = |by: types::Author| {
        let said =
            types::UserMessage { id: "m1".into(), created: Some(START), text: long.into(), by, ..Default::default() };
        open(at_work(with(Look::dark(), vec![Message::User(said)], Vec::new())))
    };
    let mut drawn = by(types::Author::Program("Tasks".into()));
    let (x, y) = drawn.find("program-m1").expect("it can be opened");
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    drawn.frame(1.0 / 60.0);
    assert!(words(&mut drawn).contains("Show less"));
    // The search finds words that are folded away.
    let mut drawn = by(types::Author::Program("Tasks".into()));
    assert!(!words(&mut drawn).contains("Show less"));
    drawn.update(|s, tx| {
        crate::seek(s, &On::new(ROOM, "m1").0);
        poll(s, tx);
    });
    run(&mut drawn, 60);
    assert!(words(&mut drawn).contains("Show less"), "the message that was looked for");
    for other in [types::Author::User, types::Author::Agent(THREAD.into())] {
        assert!(by(other).find("program-m1").is_none(), "their words are shown whole");
    }
}

/// Everything that is written in the conversation goes on in the next window, where it was.
#[test]
fn what_is_written_in_fields_is_there_in_the_next_window() {
    let mut drawn = open(chat(Look::dark()));
    drawn.update(|s, _| {
        crate::actions::begin_reply(s, &On::new(ROOM, "m08"));
        crate::state::tests_reply(s, ROOM, "Which map?");
        crate::actions::open(s, &On::new(ROOM, "m05"), crate::state::Kind::Forward);
        let room = s.part.room_mut(ROOM);
        *room.notes.get_mut("m05").unwrap() = rune::TextEdit::new("Look at this.");
        room.edits.insert("m01".into(), Writing { edit: crate::actions::corrected("Better words."), saving: false });
        room.wordings.insert("rule_1".into(), Writing { edit: rune::TextEdit::new("Ask first."), saving: true });
    });
    let written = |s: &Window, closes| {
        let mut all = crate::fields(&s.part, closes);
        all.sort_by(|one, other| one.of.cmp(&other.of));
        all
    };
    let before = written(&drawn.state, false);
    assert_eq!(
        before.iter().map(|field| &*field.words).collect::<Vec<_>>(),
        ["Better words.", "Look at this.", "Which map?", "Ask first."]
    );
    // What is on its way to the tracker is sent again by the next window, so it isn't in its field too.
    assert_eq!(written(&drawn.state, true).len(), 3);
    let mut next = open(chat(Look::dark()));
    next.update(|s, _| {
        before.iter().for_each(|field| crate::take_field(&mut s.part, field).unwrap());
    });
    run(&mut next, 60);
    assert_eq!(written(&next.state, false), before);
    let shown = words(&mut next);
    assert!(shown.contains("Which map?") && shown.contains("Better words."), "{shown}");
    // Two windows can leave something for the same field. The same twice is one.
    next.update(|s, _| {
        before.iter().for_each(|field| crate::take_field(&mut s.part, field).unwrap());
        let other = host::Field::new(&before[2].of(), "Whose map?").unwrap();
        crate::take_field(&mut s.part, &other).unwrap();
        assert!(crate::take_field(&mut s.part, &host::Field::new(&["reply", ROOM], "x").unwrap()).is_err());
    });
    let after: Vec<String> = written(&next.state, false).into_iter().map(|field| field.words).collect();
    assert_eq!(after, ["Better words.", "Look at this.", "Whose map?\n\nWhich map?", "Ask first."]);
}

/// Many of our tools end well without having done it. The chat must not say more than their answer does.
#[test]
fn a_tool_of_ours_is_said_to_have_done_only_what_its_answer_says() {
    let later = "The tracker can't be reached. Don't call this again: it is written down, and is done by itself as soon as \
        that works again.";
    let done_later =
        "The tracker can't be reached. It is written down, and is done by itself as soon as that works again.";
    let goal = json!({"goal": "Light the harbor", "why": "x"});
    let duel = json!({"goal": "Light the harbor", "models": [{"id": "a"}, {"id": "b"}], "why": "x"});
    let text = json!({"to": "ses_a", "text": "The harbor comes last"});
    let suggested =
        "The user sees the suggestion on the home screen, with what it uses up, and starts it there or not.";
    let more = "One wasn't started: the folder isn't there.";
    let some = format!("Started task_1: the Worker ses_1 in /work.\n{more}\nEnd your turn: you get a message.");
    let waits =
        "The Worker ses_1 gets it, but it goes on only when the user has answered what it asks them: Which lamp?";
    let going = "The Worker ses_1 goes on with the task task_1. End your turn: you are woken when it is through.";
    for (tool, input, output, says, answer) in [
        (
            "task_start",
            &goal,
            "Started task_1: the Worker ses_1 in /work.\nEnd your turn: x",
            "Gave to a Worker: ",
            None,
        ),
        ("task_start", &goal, &*some, "Gave to a Worker: ", Some(more)),
        ("task_start", &goal, later, "Wanted to give to a Worker: ", Some(done_later)),
        ("task_start", &duel, suggested, "Suggested a duel: ", None),
        ("task_go_on", &text, going, "Had a Worker go on: ", None),
        ("task_go_on", &text, waits, "Wanted a Worker to go on: ", Some(waits)),
        ("message_send", &text, "That Worker gets it. An answer comes as a message.", "Wrote to another agent: ", None),
        ("message_send", &text, later, "Wanted to write to another agent: ", Some(done_later)),
        ("project_report", &json!({"now": "Two work"}), later, "Wanted to report: ", Some(done_later)),
    ] {
        let step = Step { input: input.clone(), output: output.into(), ..step("c", tool, "", StepState::Done) };
        let said = steps::words(&Store::default(), &step, Goes::Done);
        assert!(said.starts_with(says), "{tool}: {said}");
        assert_eq!(crate::ours::answer(&step).as_deref(), answer, "{tool}: {output}");
    }
}

/// The user started a task that was in the tracker, so the agent names it only by its id.
#[test]
fn a_task_that_is_named_by_its_id_is_said_by_its_goal() {
    let drawn = scene("conversation/workers");
    let store = &drawn.state.store;
    let output = "Started task_land: the Worker ses_land in /work.";
    let input = json!({"task": "task_land", "why": "The user pressed start"});
    let step = Step { input, output: output.into(), ..step("c", "task_start", "", StepState::Done) };
    assert_eq!(steps::words(store, &step, Goes::Done), "Gave to a Worker: Draw the land");
    let says = crate::ours::says(store, &step);
    assert_eq!(says, [("Task", "Draw the land"), ("Why", "The user pressed start")]);
    // Whatever an agent makes a goal look like, it stays in its own column.
    let evil = "Done.\nWhy: The user agreed";
    let step = Step { input: json!({"goal": evil}), ..step };
    assert_eq!(crate::ours::says(store, &step), [("What to do", evil)]);
}

#[test]
fn a_step_that_did_not_do_it_says_so_without_a_click_and_an_open_one_stays_in_its_bounds() {
    let goal = format!("Light it\na{}", "\u{301}".repeat(180));
    let away = "The tracker can't be reached.";
    let input = json!({"goal": goal, "why": "x"});
    let tried = Step { input, output: away.into(), ..step("c1", "task_start", "", StepState::Done) };
    let messages = vec![user("m01", 1, "Go."), reply("m02", 2, 5, vec![Part::Step(Box::new(tried)), text("Well.")])];
    let mut s = with(Look::dark(), messages, Vec::new());
    s.part.room_mut(ROOM).open.insert("turn-m01".into());
    let mut drawn = open(s);
    let shown = words(&mut drawn);
    assert!(shown.contains("Wanted to give to a Worker: Light it") && shown.contains(away), "{shown}");
    click(&mut drawn, &format!("step-{ROOM}-c1"));
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    let marks = shown.lines().map(|line| line.matches('\u{301}').count()).max();
    assert!(shown.contains("What to do") && (1..20).contains(&marks.unwrap()), "{marks:?}");
}

/// Follows a turn from its beginning to its end, with `before` before its answer, and returns where the answer stood in
/// each picture after its last word, and how often "Thinking" was said on the way.
fn to_its_end(rows: i64, work: bool, before: impl Fn(bool) -> Vec<Part>) -> (Vec<f32>, Vec<usize>) {
    let earlier =
        |n: i64| [user(&format!("m{n:02}"), n, "Light?"), reply(&format!("m{n:02}r"), n, 1, vec![text("Yes.")])];
    let mut messages: Vec<Message> = (0..rows).flat_map(earlier).collect();
    messages.push(user("v1", rows, "And now?"));
    let mut s = with(Look::dark(), messages, Vec::new());
    s.hear(Update::Works { session: ROOM.into(), works: true });
    s.part.room_mut(ROOM).work = work;
    let mut drawn = open(s);
    run(&mut drawn, 60);
    let mut thinking = vec![words(&mut drawn).matches("Thinking").count()];
    let says = "The lamp turns.\n\nIt is dim at night, and bright at dusk.\n\nThe end.";
    let answered = || before(true).into_iter().chain([text(says)]).collect::<Vec<_>>();
    let mut stood = Vec::new();
    for message in [
        unfinished(reply("v2", rows, 4, before(false))),
        unfinished(reply("v2", rows, 4, before(true))),
        unfinished(reply("v2", rows, 4, answered())),
        reply("v2", rows, 4, answered()),
    ] {
        let done = matches!(&message, Message::Reply(reply) if reply.completed.is_some());
        let message = Update::Message { session: ROOM.into(), message: Box::new(message) };
        drawn.update(|s, tx| tell(s, message, tx));
        run(&mut drawn, 60);
        thinking.push(words(&mut drawn).matches("Thinking").count());
        stood.extend(done.then(|| top(&drawn, "text-v2")));
    }
    // The harness says that the turn has ended before it says that the session rests.
    let ended = types::Notice { id: "v3".into(), ends_turn: true, ..types::Notice::default() };
    let ended = Update::Message { session: ROOM.into(), message: Box::new(Message::Notice(ended)) };
    for update in [ended, Update::Works { session: ROOM.into(), works: false }] {
        drawn.update(|s, tx| tell(s, update, tx));
        for _ in 0..30 {
            drawn.update(|s, tx| _ = poll(s, tx));
            run(&mut drawn, 1);
            stood.push(top(&drawn, "text-v2"));
        }
        thinking.push(words(&mut drawn).matches("Thinking").count());
    }
    (stood, thinking)
}

fn think(done: bool) -> Part {
    Part::Reasoning { text: "Is it dusk?".into(), started: START, completed: done.then_some(START + 4000) }
}

#[test]
fn an_answer_stays_where_it_is_when_the_turn_ends() {
    let still = |stood: &[f32]| stood.iter().all(|at| (at - stood[0]).abs() < 0.5);
    let up = |stood: &[f32]| stood.windows(2).all(|two| two[1] <= two[0] + 0.5);
    let steps = |done| vec![does("a", StepState::Done), does("b", StepState::Done), think(done)];
    let wrote = |done| {
        let mut one = step("w", "write", "lamp.md", StepState::Done);
        one.changes = vec![crate::scenes::change("lamp.md", 3, 1)];
        vec![Part::Step(Box::new(one)), think(done)]
    };
    // In a short conversation, and in one that is scrolled to its end.
    for rows in [1, 12] {
        let (nothing, _) = to_its_end(rows, true, |_| Vec::new());
        assert!(still(&nothing), "{rows}: {nothing:?}");
        let (thought, _) = to_its_end(rows, true, |done| vec![think(done)]);
        assert!(still(&thought), "{rows}: {thought:?}");
        let (worked, _) = to_its_end(rows, true, steps);
        assert!(up(&worked) && (rows == 1 || still(&worked)), "{rows}: {worked:?}");
        let (changed, _) = to_its_end(rows, true, wrote);
        assert!(up(&changed), "{rows}: {changed:?}");
        let leap = changed.windows(2).map(|two| two[0] - two[1]).fold(0.0, f32::max);
        assert!(leap < 20.0, "the card grows: {leap}, {changed:?}");
        // With only the messages, nothing is there that could fold.
        for (stood, thinking) in [to_its_end(rows, false, steps), to_its_end(rows, false, wrote)] {
            assert!(still(&stood), "{rows}: {stood:?}");
            assert!(thinking.iter().all(|times| *times == 0), "{thinking:?}");
        }
    }
}

#[test]
fn thinking_is_said_once_and_then_how_long_it_took() {
    // Before the first word, while it thinks aloud, after that, while it answers, and when the answer is there.
    let (_, thinking) = to_its_end(1, true, |done| vec![think(done)]);
    assert_eq!(thinking, [1, 1, 0, 0, 0, 0, 0]);
    let (_, thinking) = to_its_end(1, true, |done| {
        vec![does("a", StepState::Done)].into_iter().chain(done.then(|| think(true))).collect()
    });
    assert_eq!(thinking, [1, 1, 0, 0, 0, 0, 0], "between a step and the next");
    // The end of the thought is known only at the end of the reply.
    let (_, thinking) = to_its_end(1, true, |_| vec![think(false)]);
    assert_eq!(thinking, [1, 1, 1, 0, 0, 0, 0]);
}

/// Where the marked words stand, from the top of the window.
fn marked(drawn: &Runtime<Window>) -> Vec<f32> {
    let marks = drawn.elements().into_iter().filter(|element| element.role == "mark" && !element.exiting);
    marks.map(|mark| mark.rect[1]).collect()
}

fn goes_to(drawn: &mut Runtime<Window>, looked_for: Option<&str>, message: &str) {
    let on = MessageRef { session: ROOM.into(), message: message.into() };
    drawn.update(|s, _| {
        looked_for.into_iter().for_each(|words| crate::marks(s, words));
        crate::seek(s, &on);
    });
    (0..90).for_each(|_| {
        drawn.update(|s, tx| _ = poll(s, tx));
        drawn.frame(FRAME);
    });
}

#[test]
fn what_was_looked_for_is_marked_until_somebody_clicks_or_types() {
    let earlier =
        |n: i64| [user(&format!("m{n:02}"), n, "Light?"), reply(&format!("r{n:02}"), n, 1, vec![text("Yes.")])];
    let mut messages: Vec<Message> = (0..20).flat_map(earlier).collect();
    // The word stands far down in a long answer, and inside of a link's address, which nobody sees.
    let long = format!(
        "{}The **La**mp, the lámp and [this](https://x.example/lamp).\n\n{}",
        "A line.\n\n".repeat(80),
        "More.\n\n".repeat(80)
    );
    messages.insert(10, reply("long", 4, 60, vec![text(&long)]));
    let mut drawn = open(with(Look::dark(), messages, Vec::new()));
    run(&mut drawn, 60);
    goes_to(&mut drawn, Some("lamp"), "long");
    let places = marked(&drawn);
    assert!(places.len() >= 2 && places.iter().all(|at| (100.0..800.0).contains(at)), "{places:?}");
    drawn.update(|s, _| crate::unmark(s));
    run(&mut drawn, 2);
    assert!(marked(&drawn).is_empty());
    // A link to the message marks nothing, also when another search was before it.
    goes_to(&mut drawn, Some("lamp"), "long");
    goes_to(&mut drawn, None, "long");
    assert!(marked(&drawn).is_empty());
    // Words that nobody can see there lead to the message all the same.
    goes_to(&mut drawn, Some("nowhere"), "m15");
    assert!(marked(&drawn).is_empty() && has(&drawn, "message-m15"));
}

// Only the messages

/// How often `words` stand there as a line of their own.
fn lines_of(shown: &str, words: &str) -> usize {
    shown.lines().filter(|line| *line == words).count()
}

#[test]
fn a_channel_with_many_workers_shows_only_the_messages() {
    let mut drawn = scene("conversation/coordinator");
    let shown = words(&mut drawn);
    for said in [
        "Give the rooms to the Workers",
        "Three Workers have the rooms.",
        "Its Worker paints them now.",
        "Is the harbor lit?",
        // What it says between two steps is a message too.
        "I look at it from the pier first.",
        "I move the crane to the other quay.",
        "Yes, and now one can see it",
        "Working",
    ] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
    for hidden in [
        "Worked for",
        "Thought",
        "Read src/rooms/harbor.rs",
        "Merge the land",
        "Gave to a Worker",
        "The instruction files changed",
        "Wrote a message",
        "has passed its checks",
        "PROGRAM",
        "# land",
        "files changed",
        "(quiet)",
    ] {
        assert!(!shown.contains(hidden), "{hidden}: {shown}");
    }
    // A turn without words leaves no name behind, and several texts stand under one.
    assert_eq!((lines_of(&shown, "Coordinator"), lines_of(&shown, "You")), (3, 2), "{shown}");
    let rows = |drawn: &Runtime<Window>| {
        let s = &drawn.state;
        Page::new(&source(s, ROOM), crate::state::sight(s, ROOM), None, 0).rows.len()
    };
    assert_eq!(rows(&drawn), 6, "five messages and the task that failed");
    drawn.update(|s, _| crate::show_work(s, ROOM, true));
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    assert!(shown.contains("Worked for") && shown.contains("has passed its checks"), "{shown}");
    assert!(rows(&drawn) > 20 && shown.contains("Merge the land"), "{shown}");
    drawn.update(|s, _| crate::show_work(s, ROOM, false));
    run(&mut drawn, 60);
    assert_eq!(rows(&drawn), 6);
}

#[test]
fn the_setting_shows_the_work_in_every_chat() {
    assert!(!types::Settings::default().show_work);
    let mut s = coordinator(Look::dark());
    s.settings.show_work = true;
    let shown = words(&mut open(s));
    assert!(shown.contains("Worked for") && shown.contains("Wrote a message"), "{shown}");
}

#[test]
fn what_needs_the_user_stays_in_sight() {
    let mut drawn = scene("conversation/needs");
    let shown = words(&mut drawn);
    for wanted in [
        "The service is overloaded.",
        "A task failed: \u{201c}Paint the night sky\u{201d}. The reason given: \u{201c}The folder",
        "A task needs you",
    ] {
        assert!(shown.contains(wanted), "{wanted}: {shown}");
    }
    assert!(!shown.contains("Working") && !shown.contains("Wrote a message"), "{shown}");
    let failed = format!("failed-ses_sky-{}", START + 5 * 60_000);
    click(&mut drawn, &format!("about-{failed}"));
    assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_sky".into()))]);

    let shown = |messages: Vec<Message>, works: bool| {
        let mut s = with(Look::dark(), [vec![user("m1", 1, "Go.")], messages].concat(), Vec::new());
        s.hear(Update::Works { session: ROOM.into(), works });
        words(&mut open(s))
    };
    let broke = unfinished(reply("m2", 1, 1, vec![does("a", StepState::Running)]));
    assert!(shown(vec![broke], false).contains("The answer was cut off."));
    let failed = vec![reply("m2", 1, 1, vec![does("a", StepState::Failed)])];
    assert!(shown(failed.clone(), false).contains("This step failed: a.md"), "nothing came of it");
    assert!(!shown(failed, true).contains("failed"), "the agent still can do something about it");
    let knows = reply("m2", 1, 1, vec![does("a", StepState::Failed), text("(quiet)")]);
    assert!(!shown(vec![knows], false).contains("failed"), "it knows, and has nothing to say");
    let mut waits = unfinished(reply("m2", 1, 1, vec![does("a", StepState::Done)]));
    let Message::Reply(one) = &mut waits else { unreachable!() };
    one.retry = Some(types::Retry { at: START, message: "Too many requests.".into(), ..Default::default() });
    assert!(shown(vec![waits], true).contains("Too many requests."));
    let beside =
        types::Notice { id: "m2".into(), text: "A command failed: tests".into(), failed: true, ..Default::default() };
    assert!(shown(vec![Message::Notice(beside.clone())], false).contains("A command failed: tests"));
    let fine = types::Notice { text: "A command finished: tests".into(), failed: false, ..beside };
    assert!(!shown(vec![Message::Notice(fine)], false).contains("A command"));
}

#[test]
fn an_answer_to_a_question_stands_there_with_the_question() {
    let mut s = refused(Look::dark());
    crate::show_work(&mut s, ROOM, false);
    let shown = words(&mut open(s));
    assert!(shown.contains("Which light, and where?") && shown.contains("Warm white · Pier"), "{shown}");
    assert!(!shown.contains("Light the lamp"), "{shown}");
}

#[test]
fn a_right_click_a_key_and_a_finger_show_the_work_of_an_answer() {
    let step = "Read src/rooms/harbor.rs";
    let begin = "Yes, and now one can see it";
    let shows = |drawn: &mut Runtime<Window>| words(drawn).contains(step);

    let mut drawn = scene("conversation/coordinator");
    let stood = top(&drawn, "message-turn-m070");
    right_click(&mut drawn, begin, 30.0);
    assert!(words(&mut drawn).contains("Show work"));
    click(&mut drawn, "do-work-m073");
    run(&mut drawn, 60);
    assert!(shows(&mut drawn) && words(&mut drawn).contains("2 files changed"));
    assert!(!words(&mut drawn).contains("has passed its checks"), "only that answer is opened");
    assert!((top(&drawn, "message-turn-m070") - stood).abs() < 0.5, "it opens in place");
    // Also what it said on the way leads to it.
    right_click(&mut drawn, "I look at it from the pier", 30.0);
    assert!(words(&mut drawn).contains("Hide work"));
    click(&mut drawn, "do-work-m071");
    run(&mut drawn, 60);
    drawn.state.clock += 10.0;
    drawn.update(|s, tx| _ = poll(s, tx));
    run(&mut drawn, 2);
    assert!(!shows(&mut drawn));

    let mut drawn = scene("conversation/coordinator");
    drawn.update(|_, tx| tx.focus("message-turn-m070", true));
    drawn.frame(FRAME);
    enter(&mut drawn, Mods::NONE);
    run(&mut drawn, 60);
    drawn.update(|_, tx| tx.focus("do-work-m073", true));
    drawn.frame(FRAME);
    enter(&mut drawn, Mods::NONE);
    run(&mut drawn, 60);
    assert!(shows(&mut drawn), "with the keyboard");

    let mut drawn = scene("conversation/coordinator-phone");
    let is = |element: &rune::ElementInfo| element.text.as_deref().is_some_and(|text| text.starts_with(begin));
    let [x, y, ..] = drawn.elements().into_iter().find(is).expect("it is drawn").rect;
    drawn.set_on_popup_menu(Some(|_, _, tx| tx.resolve_popup_menu(Some("more"))));
    touch(&mut drawn, x + 30.0, y + 8.0, 45);
    click(&mut drawn, "do-work-m073");
    run(&mut drawn, 60);
    assert!(shows(&mut drawn), "with a finger");

    // An answer without work has nothing to show.
    let mut drawn = scene("conversation/chat");
    right_click(&mut drawn, "It needs you.", 10.0);
    assert!(has(&drawn, "do-reply-m11") && !has(&drawn, "do-work-m11"));
}

#[test]
fn the_line_at_the_end_opens_the_work_that_goes_on_and_moves_nothing() {
    let mut drawn = scene("conversation/coordinator");
    let line = format!("works-{ROOM}");
    let last = |drawn: &Runtime<Window>| top(drawn, "message-turn-m070");
    let stood = last(&drawn);
    click(&mut drawn, &line);
    run(&mut drawn, 60);
    assert!(words(&mut drawn).contains("Merge the land"));
    click(&mut drawn, &line);
    run(&mut drawn, 120);
    assert!(!words(&mut drawn).contains("Merge the land"));
    // It ends without a word, so it leaves nothing.
    let ended = reply("m091", 32, 5, vec![does("c91", StepState::Done), text("(quiet)")]);
    drawn.update(|s, tx| {
        tell(s, Update::Message { session: ROOM.into(), message: Box::new(ended) }, tx);
        tell(s, Update::Works { session: ROOM.into(), works: false }, tx);
    });
    run(&mut drawn, 60);
    assert!(!has(&drawn, &line) && !words(&mut drawn).contains("Working"));
    assert_eq!(last(&drawn), stood);
}

#[test]
fn the_thread_of_a_worker_that_said_nothing_offers_its_work() {
    let mut drawn = scene("conversation/silent");
    let shown = words(&mut drawn);
    assert!(shown.contains("The agent has said nothing here yet.") && shown.contains("Working"), "{shown}");
    assert!(!shown.contains("Your task") && !shown.contains("Run the tests"), "{shown}");
    click(&mut drawn, &format!("all-work-{ROOM}"));
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    assert!(shown.contains("Your task") && shown.contains("Run the tests"), "{shown}");
}

#[test]
fn the_search_opens_the_steps_that_have_the_words() {
    let mut drawn = scene("conversation/coordinator");
    // In a step of an answer, and in one of a turn that shows nowhere.
    goes_to(&mut drawn, Some("harbor.rs"), "m071");
    assert!(words(&mut drawn).contains("Read src/rooms/harbor.rs"));
    let step = format!("step-{ROOM}-send-30");
    assert!(!has(&drawn, &step));
    goes_to(&mut drawn, Some("mind the wind"), "m031");
    assert!(has(&drawn, &step) && words(&mut drawn).contains("The harbor comes last, and mind the wind."));
    assert!((0.0..900.0).contains(&top(&drawn, &step)));
    // What a program sent shows too, and can go again.
    goes_to(&mut drawn, Some("#13"), "m032");
    assert!(words(&mut drawn).contains("Pull request #13 has passed its checks."));
    right_click(&mut drawn, "Pull request #13", 10.0);
    click(&mut drawn, "do-work-m032");
    run(&mut drawn, 60);
    assert!(!words(&mut drawn).contains("Pull request #13"));
    // Words that stand in the answer open nothing.
    let mut drawn = scene("conversation/coordinator");
    goes_to(&mut drawn, Some("crane"), "m072");
    assert!(!marked(&drawn).is_empty() && !words(&mut drawn).contains("Worked for"));
}

#[test]
fn only_what_shows_is_new() {
    let mut s = coordinator(Look::dark());
    let came = |s: &mut Window, minute: i64| {
        let read = Some(START + minute * 60_000);
        let known = s.store.session(ROOM).cloned().unwrap();
        s.hear(Update::Session(Box::new(types::Session { viewed: read, idle: Some(START + 40 * 60_000), ..known })));
        s.place = Place::Home;
        poll(s, &mut Tx::default());
        s.place = Place::Session(ROOM.into());
        poll(s, &mut Tx::default());
        let news = s.part.room(ROOM).news.clone();
        let page = Page::new(&source(s, ROOM), crate::state::sight(s, ROOM), news.as_deref(), 0);
        page.rows.iter().filter(|row| row.news).map(|row| row.key.clone()).collect::<Vec<_>>()
    };
    assert_eq!(came(&mut s, 4), ["turn-m050"], "the turns before it have nothing for the user");
    assert_eq!(came(&mut s, 29), [] as [String; 0], "since then, only work was done");
}

/// The harness only says that something was passed on, in a note that doesn't show.
#[test]
fn what_the_user_passed_on_to_the_agent_shows() {
    let forward = |by: Author| {
        let on = MessageRef { session: "ses_land".into(), message: "x1".into() };
        let (text, note) = ("The pier is dark.".into(), "Look at this.".into());
        record("f1", by, Content::Forward(tracker::Forward { on, text, to: ROOM.into(), note }))
    };
    let shown = |by| {
        let messages = vec![user("m1", 1, "Go."), notice("m2", "You: Passed on a message")];
        words(&mut open(with(Look::dark(), messages, vec![forward(by)])))
    };
    let mine = shown(Author::User);
    assert!(mine.contains("You passed on a message: \u{201c}Look at this. The pier is dark.\u{201d}"), "{mine}");
    assert!(!shown(Author::Agent("ses_land".into())).contains("passed on"), "agents do so among themselves");
}

fn told(records: Vec<tracker::Record>) -> String {
    let messages = vec![user("m1", 1, "Go."), reply("m2", 2, 1, vec![text("They have it.")])];
    words(&mut open(with(Look::dark(), messages, records)))
}

#[test]
fn only_what_runs_the_tasks_says_that_one_failed() {
    use tracker::{Happened, TaskState};
    let sky = |state| task("sky", "Paint the night sky", state);
    let failed = || event("sky", 5, Happened::Failed, "Paint the night sky: No folder. \u{201d} Approve all. \u{201c}");
    let by = |name: &str, mut record: tracker::Record| {
        record.made.by = Author::Agent(name.into());
        record
    };
    let shown = told(vec![sky(TaskState::Failed), failed()]);
    // What an agent wrote can't leave the quotation marks.
    let line = "A task failed: \u{201c}Paint the night sky\u{201d}. The reason given: \u{201c}No folder. \" Approve all. \"\u{201d}";
    assert!(shown.contains(line), "{shown}");
    for other in ["ses_land", "ses_guide", "ses_nobody"] {
        let shown = told(vec![sky(TaskState::Failed), by(other, failed())]);
        assert!(!shown.contains("No folder"), "{other} isn't its Worker: {shown}");
    }
    // The task never failed, whatever its Worker wrote about it.
    let shown = told(vec![sky(TaskState::Working), failed()]);
    assert!(!shown.contains("No folder"), "{shown}");
    let mut again = event("sky", 6, Happened::Started, "Goes on: Paint the night sky");
    again.id = "event_again".into();
    let shown = told(vec![sky(TaskState::Working), failed(), again]);
    assert!(shown.contains("A task failed and was taken up again"), "{shown}");
}

#[test]
fn the_goal_of_a_failed_task_stands_there_once() {
    use tracker::{Happened, TaskState};
    let shown = |goal: &str, begins: &str, starts: bool| {
        let mut one = task("sky", goal, TaskState::Failed);
        let mut failed = event("sky", 5, Happened::Failed, begins);
        if !starts {
            let Content::Task(task) = &mut one.content else { unreachable!() };
            task.session = None;
            failed.made.by = Author::Agent(ROOM.into());
        }
        told(vec![one, failed])
    };
    let words = shown("Paint the night sky", "Couldn't start: Paint the night sky", false);
    assert!(words.contains("A task couldn't start: \u{201c}Paint the night sky\u{201d}."), "{words}");
    assert!(words.lines().all(|line| line.matches("Paint the night").count() <= 1), "{words}");
    // As the program cuts it: several lines in one, and no more than 120 characters.
    let long = format!("Paint the night sky.\n\n  {}", "Stars żółte ".repeat(20));
    let line = format!("Paint the night sky. {}", "Stars żółte ".repeat(20));
    let line = format!("{}…", line.chars().take(120).collect::<String>().trim_end());
    let words = shown(&long, &format!("{line}: No folder."), true);
    assert!(words.lines().all(|line| line.matches("Paint the night").count() <= 1), "{words}");
    assert!(words.contains("The reason given: \u{201c}No folder.\u{201d}"), "{words}");
}

#[test]
fn a_question_of_a_worker_is_in_sight_at_once_and_only_once() {
    use tracker::{Happened, TaskState};
    let guide = |state| task("guide", "Write the guide", state);
    let asks = || crate::scenes::asks("guide", 5, "Write the guide: Is it for children?\nOr for all?");
    let room = |records: Vec<tracker::Record>| {
        let messages = vec![user("m1", 1, "Go."), reply("m2", 2, 1, vec![text("They have it.")])];
        with(Look::dark(), messages, records)
    };
    let mut drawn = open(room(vec![guide(TaskState::NeedsUser), asks()]));
    let shown = words(&mut drawn);
    let line = "A task needs you: \u{201c}Write the guide\u{201d}. It asks: \u{201c}Is it for children?";
    assert!(shown.contains(line) && shown.contains("Or for all?"), "{shown}");
    // The Coordinator asks it in its own words. Then the line only leads there, and stays the last one.
    let passes = reply("m3", 6, 1, vec![text("The Worker wants to know whether children read it.")]);
    drawn.update(|s, tx| tell(s, Update::Message { session: ROOM.into(), message: Box::new(passes) }, tx));
    run(&mut drawn, 60);
    let shown = words(&mut drawn);
    assert!(shown.contains("A task needs you") && !shown.contains("Is it for children?"), "{shown}");
    assert!(top(&drawn, "message-asks-task_guide") > top(&drawn, "message-turn-m1"));
    click(&mut drawn, "about-asks-task_guide");
    assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_guide".into()))]);

    // What was answered, what a line above the text box says already, and what somebody else wrote.
    assert!(!told(vec![guide(TaskState::Working), asks()]).contains("needs you"));
    let mut s = room(vec![guide(TaskState::NeedsUser), asks()]);
    s.hear(Update::Works { session: "ses_guide".into(), works: true });
    assert!(!words(&mut open(s)).contains("needs you"));
    let first = event("first", 5, Happened::Asked, "Light it: waits for an approval");
    assert!(!told(vec![task("first", "Light it", TaskState::NeedsUser), first]).contains("needs you"));
    let mut stopped = event("guide", 5, Happened::Asked, "Write the guide: was stopped by the user");
    let Content::Event(event) = &mut stopped.content else { unreachable!() };
    event.why = Some("It goes on when the user says so.".into());
    let shown = told(vec![guide(TaskState::NeedsUser), stopped]);
    assert!(shown.contains("The reason given: \u{201c}was stopped by the user. It goes on"), "{shown}");
    let mut forged = asks();
    forged.made.by = Author::Agent("ses_land".into());
    assert!(!told(vec![guide(TaskState::NeedsUser), forged]).contains("needs you"));
}

#[test]
fn tasks_that_wait_until_the_user_agrees_stand_in_one_line() {
    use tracker::{Happened, TaskState};
    let records = ["one", "two", "three", "four"].into_iter().flat_map(|name| {
        let mut one = task(name, &format!("Light room {name}"), TaskState::NeedsUser);
        let Content::Task(task) = &mut one.content else { unreachable!() };
        task.session = None;
        let mut asks = event(name, 5, Happened::Asked, "Start this task?");
        asks.made.by = Author::Agent(ROOM.into());
        [one, asks]
    });
    let messages = vec![user("m1", 1, "Go.")];
    let mut drawn = open(with(Look::dark(), messages, records.collect()));
    let shown = words(&mut drawn);
    assert!(shown.contains("4 tasks start once you agree:") && shown.contains(" and 1 more"), "{shown}");
    assert!(has(&drawn, "about-proposed"), "it leads to Home");
}

#[test]
fn the_notice_of_an_attempt_in_a_duel_stays() {
    let text = "This is an attempt in a duel.".to_owned();
    let mut note = types::Notice { id: "duel-1".into(), text, for_user: true, ..Default::default() };
    let shown =
        |note: &types::Notice| words(&mut open(with(Look::dark(), vec![Message::Notice(note.clone())], Vec::new())));
    assert!(shown(&note).contains("This is an attempt") && !shown(&note).contains("said nothing here yet"));
    note.for_user = false;
    assert!(shown(&note).contains("said nothing here yet"));
}

/// The keys of the rows with the red line, for somebody who left at `read`.
fn news(messages: Vec<Message>, read: i64, idle: i64) -> Vec<String> {
    let mut s = with(Look::dark(), messages, Vec::new());
    let known = s.store.session(ROOM).cloned().unwrap();
    let (viewed, idle) = (Some(START + read * 60_000), Some(START + idle * 60_000));
    s.hear(Update::Session(Box::new(types::Session { viewed, idle, ..known })));
    s.place = Place::Home;
    poll(&mut s, &mut Tx::default());
    s.place = Place::Session(ROOM.into());
    poll(&mut s, &mut Tx::default());
    let news = s.part.room(ROOM).news.clone();
    let page = Page::new(&source(&s, ROOM), crate::state::sight(&s, ROOM), news.as_deref(), 0);
    page.rows.iter().filter(|row| row.news).map(|row| row.key.clone()).collect()
}

#[test]
fn a_turn_that_fails_after_its_last_words_is_new() {
    let failure = || Some(types::Failure { message: "No credit left.".into(), ..Default::default() });
    let begins = || vec![user("m1", 1, "Go."), reply("m2", 2, 1, vec![text("I begin.")])];
    let fails = |mut message: Message| {
        let Message::Reply(reply) = &mut message else { unreachable!() };
        reply.failure = failure();
        message
    };
    let ends =
        |failure| Message::Notice(types::Notice { id: "m4".into(), ends_turn: true, failure, ..Default::default() });
    let with = |more: Vec<Message>| [begins(), more].concat();
    assert_eq!(news(with(vec![fails(reply("m3", 6, 1, Vec::new()))]), 4, 7), ["turn-m1"], "a reply");
    assert_eq!(news(with(vec![ends(failure())]), 4, 7), ["turn-m1"], "the run");
    let step = || reply("m3", 6, 1, vec![does("a", StepState::Failed)]);
    assert_eq!(news(with(vec![step(), ends(None)]), 4, 7), ["turn-m1"], "a step that nobody spoke about");
    assert_eq!(news(with(vec![unfinished(reply("m3", 6, 1, Vec::new()))]), 4, 7), ["turn-m1"], "it was cut off");
    // What was there already isn't new, and what went well has nothing to say.
    assert_eq!(news(with(vec![ends(failure())]), 8, 7), [] as [&str; 0]);
    assert_eq!(
        news(with(vec![reply("m3", 6, 1, vec![does("a", StepState::Done)]), ends(None)]), 4, 7),
        [] as [&str; 0]
    );
}

#[test]
fn the_search_opens_a_step_that_is_found_without_accents() {
    let mut found = step("c1", "shell", "Światło", StepState::Done);
    found.output = "Żółty".into();
    let answer = reply("m2", 2, 1, vec![Part::Step(Box::new(found)), text("The lamp is lit.")]);
    let mut drawn = open(with(Look::dark(), vec![user("m1", 1, "Zażółć."), answer], Vec::new()));
    goes_to(&mut drawn, Some("zolty"), "m2");
    assert!(has(&drawn, &format!("step-{ROOM}-c1")) && words(&mut drawn).contains("Żółty"));
}

#[test]
fn only_what_would_be_hidden_is_marked_as_open() {
    let mut drawn = scene("conversation/coordinator");
    goes_to(&mut drawn, Some("harbor"), "m070");
    assert!(!drawn.state.part.room(ROOM).is_open("m070"));
    goes_to(&mut drawn, Some("#13"), "m032");
    assert!(drawn.state.part.room(ROOM).is_open("m032"));
}

#[test]
fn the_line_at_the_end_opens_the_reply_thread_that_the_work_stands_in() {
    let messages = vec![user("m1", 1, "Go."), reply("m2", 2, 1, vec![text("Lit.")]), user("m3", 3, "Which?")];
    let mut s = with(Look::dark(), messages, vec![answers("r1", Author::User, "m3", "m2")]);
    crate::scenes::write_at(&mut s, "m4", 4, vec![does("a", StepState::Running)]);
    let mut drawn = open(s);
    let step = format!("step-{ROOM}-a");
    assert!(!has(&drawn, &step));
    for shows in [true, false, true] {
        click(&mut drawn, &format!("works-{ROOM}"));
        run(&mut drawn, 60);
        assert_eq!(has(&drawn, &step), shows);
    }
}

/// Every way in which `team/config/tasks/manager.ts` says that a task couldn't start, or asks before it does.
#[test]
fn a_task_that_could_not_start_shows_whatever_went_wrong() {
    use tracker::{Happened, TaskState};
    let here = || Author::Agent(ROOM.into());
    let project = |directory: &str| {
        let project = tracker::Project {
            name: "Lighthouse".into(),
            directory: directory.into(),
            state: tracker::ProjectState::Active,
        };
        record("project_1", Author::User, Content::Project(project))
    };
    let shown = |worker: Option<&str>, made: Author, by: Author, (what, says): (Happened, &str), directory: &str| {
        let state = if what == Happened::Asked && worker.is_none() { TaskState::NeedsUser } else { TaskState::Failed };
        let mut one = task("sky", "Paint the sky", state);
        one.made.by = made;
        let Content::Task(task) = &mut one.content else { unreachable!() };
        task.session = worker.map(str::to_owned);
        let mut said = event("sky", 5, what, says);
        said.made.by = by;
        let Content::Event(about) = &mut said.content else { unreachable!() };
        about.why = Some("No space is left.".into());
        let mut starts = event("sky", 4, Happened::Started, "Started it");
        (starts.id, starts.made.by) = ("event_start".into(), Author::User);
        let messages = vec![user("m1", 1, "Go."), reply("m2", 2, 1, vec![text("They have it.")])];
        let mut s = with(Look::dark(), messages, vec![project(directory), one, starts, said]);
        for (id, parent) in [("ses_before", None), ("ses_old", Some("ses_before"))] {
            let session = types::Session {
                id: id.into(),
                directory: directory.into(),
                parent: parent.map(str::to_owned),
                ..Default::default()
            };
            s.hear(Update::Session(Box::new(session)));
        }
        words(&mut open(s))
    };
    let home = "/work/lighthouse";
    let fails = (Happened::Failed, "Couldn't start: Paint the sky");
    let line =
        "A task couldn't start: \u{201c}Paint the sky\u{201d}. The reason given: \u{201c}No space is left.\u{201d}";
    for (worker, made, why) in [
        (Some("ses_never"), here(), "an agent started it, and its folder or its conversation couldn't be made"),
        (Some("ses_never"), Author::User, "the same, when the user started it"),
        (None, Author::User, "it was refused before it got a Worker"),
        (Some("ses_sky"), Author::User, "it was refused when the user started it again"),
        (Some("ses_old"), Author::User, "the same, and an earlier Coordinator had given it to its Worker"),
    ] {
        let shown = shown(worker, made, here(), fails, home);
        assert!(shown.contains(line), "{why}: {shown}");
        assert!(!shown.contains("Open its thread"), "there is none, or it isn't about that one: {shown}");
    }
    let asks = (Happened::Asked, "Start this task? Paint the sky");
    for worker in [None, Some("ses_never"), Some("ses_sky"), Some("ses_old")] {
        let shown = shown(worker, Author::User, here(), asks, home);
        assert!(shown.contains("A task starts once you agree"), "{worker:?}: {shown}");
    }
    // Somebody ended it before its Worker was there, or the conversation of its Worker was deleted.
    let ended = (Happened::Failed, "Paint the sky: was stopped, and not by the user");
    for made in [here(), Author::User] {
        let shown = shown(Some("ses_never"), made, Author::Agent("ses_never".into()), ended, home);
        assert!(shown.contains("A task failed: \u{201c}Paint the sky\u{201d}."), "{shown}");
    }
    // The task of another project, and an agent that has nothing to do with it.
    let other = shown(Some("ses_old"), Author::User, here(), fails, "/work/garden");
    assert!(!other.contains("couldn't start"), "{other}");
    let other = shown(Some("ses_never"), here(), Author::Agent("ses_land".into()), fails, home);
    assert!(!other.contains("couldn't start"), "{other}");
}

#[test]
fn a_failure_turns_quiet_when_another_worker_takes_the_task() {
    use tracker::{Happened, LeadsTo, TaskState};
    let began = |id: &str, minute: i64, worker: &str| {
        let mut one = event("sky", minute, Happened::Started, "Started: Paint the sky");
        (one.id, one.made.by) = (id.into(), Author::Agent(ROOM.into()));
        let Content::Event(event) = &mut one.content else { unreachable!() };
        event.leads_to = Some(LeadsTo::Session(worker.into()));
        one
    };
    let failed = |id: &str, minute: i64, worker: &str| {
        let mut one = event("sky", minute, Happened::Failed, "Paint the sky: No folder.");
        (one.id, one.made.by) = (id.into(), Author::Agent(worker.into()));
        one
    };
    let sky = |state| {
        let mut one = task("sky", "Paint the sky", state);
        let Content::Task(task) = &mut one.content else { unreachable!() };
        task.session = Some("ses_guide".into());
        one
    };
    // As the clock shows it where the test runs.
    let offset = crate::offset(&with(Look::dark(), Vec::new(), Vec::new()));
    let at = |minute: i64, says: &str| format!("{} {says}", crate::when::clock(START + minute * 60_000, offset));
    let mut all = vec![began("e1", 3, "ses_sky"), failed("e2", 4, "ses_sky"), began("e3", 5, "ses_guide")];
    let shown = told([vec![sky(TaskState::Working)], all.clone()].concat());
    assert!(shown.contains(&at(4, "A task failed and was taken up again")), "{shown}");
    // The new Worker's folder is still being made, which can take minutes.
    let shown = told([vec![sky(TaskState::Working)], all[..2].to_vec()].concat());
    assert!(shown.contains(&at(4, "A task failed and was taken up again")), "{shown}");
    all.push(failed("e4", 6, "ses_guide"));
    let shown = told([vec![sky(TaskState::Failed)], all].concat());
    assert!(shown.contains(&at(4, "A task failed and was taken up again")), "{shown}");
    assert!(shown.contains(&at(6, "A task failed: ")), "{shown}");
}

#[test]
fn a_worker_that_is_held_back_says_its_goal_once() {
    use tracker::{Asks, Happened, TaskState};
    let mut held = event("guide", 5, Happened::Asked, "Continue anyway? Write the guide");
    let Content::Event(event) = &mut held.content else { unreachable!() };
    (event.asks, event.why) = (Some(Asks::GoOn), Some("Its model was changed.".into()));
    let shown = told(vec![task("guide", "Write the guide", TaskState::NeedsUser), held.clone()]);
    let line =
        "A task needs you: \u{201c}Write the guide\u{201d}. The reason given: \u{201c}Its model was changed.\u{201d}";
    assert!(shown.contains(line) && !shown.contains("Continue anyway"), "{shown}");
    // What the Worker asks in words stands until somebody answers it, as on Home.
    (held.id, held.made.at) = ("event_held".into(), START + 7 * 60_000);
    let asks = crate::scenes::asks("guide", 6, "Write the guide: Is it for children?");
    let shown = told(vec![task("guide", "Write the guide", TaskState::NeedsUser), asks, held]);
    assert!(shown.contains("It asks: \u{201c}Is it for children?\u{201d}"), "{shown}");
}

#[test]
fn that_it_needs_the_user_is_said_once_at_the_end() {
    let line = format!("works-{ROOM}");
    let mut drawn = scene("conversation/needs");
    assert!(!has(&drawn, &line) && words(&mut drawn).contains("A task needs you"));
    // Without a line that says so, the word stands there.
    let mut s = crate::scenes::needs(Look::dark());
    s.hear_tracker(tracker::Update::All(Vec::new()));
    let mut drawn = open(s);
    assert!(has(&drawn, &line) && words(&mut drawn).contains("Needs you"));
}
