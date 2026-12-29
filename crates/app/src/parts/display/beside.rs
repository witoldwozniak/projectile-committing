//! Tests of a chat on the display, beside the main one.

use opencode::testing::{Asked, Incoming, approval, session};
use rune::{AppSpec, Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;

use super::*;
use crate::kept::Kept;
use crate::launch::{Conversation, Launch};

const HERE: &str = "ses_here";
/// A conversation, and a thread of the one that is open.
const THERE: &str = "ses_there";
const THREAD: &str = "ses_thread";

/// The whole window on a conversation, with the chat of `beside` on its display. The thread works in `folder`.
fn window(beside: &str, folder: &str) -> (Runtime<App>, Asked) {
    window_of(beside, folder, (1400.0, 900.0))
}

fn window_of(beside: &str, folder: &str, size: (f32, f32)) -> (Runtime<App>, Asked) {
    let (agents, asked) = opencode::testing::opencode();
    let mut app = App::new(Launch {
        agents,
        tracker: Box::new(::tracker::Nowhere::default()),
        directory: "/work".into(),
        conversation: Conversation::Open(HERE.into()),
        by_chance: false,
        start: false,
        kept: Kept::read(crate::kept::tests::nowhere()).unwrap(),
    });
    app.attach(std::sync::Arc::new(|| {}));
    let known =
        [session(HERE, None, "/work", 1), session(THERE, None, "/work", 2), session(THREAD, Some(HERE), folder, 3)];
    known.into_iter().for_each(|info| app.agents.hear_info(info));
    for id in [HERE, THERE, THREAD] {
        app.agents.hear(Incoming::Messages { session: id.into(), messages: Vec::new() });
    }
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        on_key: Some(App::key),
        ..AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
    };
    let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(true, 1.0));
    drawn.window_focus(true);
    drawn.state.focused = true;
    frame(&mut drawn);
    show_chat(&mut drawn, beside);
    asked.take(&drawn.state.agents);
    (drawn, asked)
}

/// The display's plugin says that this chat has a tab, which is in front.
fn show_chat(drawn: &mut Runtime<App>, session: &str) {
    let revision = drawn.state.display.state.canvases.get(HERE).map_or(1, |_| 2);
    let tab = json!({"id": "1", "item": {"kind": "chat", "session": session}, "by": "user", "shown": revision});
    canvas(drawn, revision, json!([{"open": "1", "tabs": [tab]}]));
}

fn canvas(drawn: &mut Runtime<App>, revision: u64, sides: Value) {
    let canvas = json!({"revision": revision, "next": 2, "sides": sides, "front": 0, "ratio": 0.5});
    let data = json!({"session": HERE, "canvas": canvas});
    event(drawn, HERE, "rpc.command-center.canvas.changed", data);
}

fn frame(drawn: &mut Runtime<App>) {
    for _ in 0..4 {
        let now = drawn.state.frame.0 + 0.1;
        drawn.update(|s, tx| {
            s.poll(now, tx);
        });
        drawn.frame(0.1);
    }
}

fn click(drawn: &mut Runtime<App>, key: &str) {
    host::click(drawn, key);
    frame(drawn);
}

fn press(drawn: &mut Runtime<App>, key: Key) {
    press_with(drawn, key, Mods::default());
}

fn press_with(drawn: &mut Runtime<App>, key: Key, mods: Mods) {
    let key = KeyEvent { key, mods };
    drawn.key(key.clone());
    drawn.key_up(key);
    frame(drawn);
}

fn write(drawn: &mut Runtime<App>, words: &str) {
    press(drawn, Key::Text(words.into()));
}

fn text(drawn: &Runtime<App>, session: &str) -> String {
    drawn.state.text_box.state.draft(session).unwrap().edit.text.clone()
}

fn event(drawn: &mut Runtime<App>, session: &str, ty: &str, mut data: Value) {
    data["sessionID"] = session.into();
    drawn.state.agents.hear_event(ty, &data);
    frame(drawn);
}

fn in_text_box(session: &str) -> String {
    format!("text-box-{session}/prompt")
}

#[test]
fn what_is_typed_in_one_chat_never_lands_in_the_other() {
    let (mut drawn, asked) = window(THERE, "/work");
    write(&mut drawn, "for the main one");
    click(&mut drawn, &in_text_box(THERE));
    write(&mut drawn, "for the other");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("for the main one".into(), "for the other".into()));
    press(&mut drawn, Key::Enter);
    let sent: Vec<String> =
        asked.take(&drawn.state.agents).into_iter().filter(|asked| asked.starts_with("send")).collect();
    assert_eq!(sent, [format!("send {THERE}")]);
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("for the main one".into(), String::new()));
    write(&mut drawn, "again");
    click(&mut drawn, &in_text_box(HERE));
    write(&mut drawn, "!");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("for the main one!".into(), "again".into()));
}

#[test]
fn a_question_in_one_chat_leaves_the_keyboard_in_the_other() {
    for (writes, asks) in [(HERE, THERE), (THERE, HERE)] {
        let (mut drawn, _) = window(THERE, "/work");
        click(&mut drawn, &in_text_box(writes));
        write(&mut drawn, "half a");
        event(&mut drawn, asks, "permission.asked", approval(asks));
        assert!(drawn.find(&format!("request-per_{asks}")).is_some() && drawn.find(&in_text_box(asks)).is_none());
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        [Key::Text(" ".into()), Key::Text("word".into())].into_iter().for_each(|key| press(&mut drawn, key));
        assert_eq!(text(&drawn, writes), "half a word", "{asks} asks");
        assert!(!drawn.state.store.answering(&format!("per_{asks}")));
        // Also when its text box comes back.
        event(&mut drawn, asks, "permission.replied", json!({"requestID": format!("per_{asks}")}));
        write(&mut drawn, "!");
        assert_eq!((text(&drawn, writes), text(&drawn, asks)), ("half a word!".into(), String::new()));
    }
}

#[test]
fn a_question_where_somebody_types_loses_no_word_and_answers_nothing() {
    let (mut drawn, _) = window(THERE, "/work");
    click(&mut drawn, &in_text_box(THERE));
    write(&mut drawn, "Hel");
    event(&mut drawn, THERE, "permission.asked", approval(THERE));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    let typed = [Key::Text("p".into()), Key::Backspace, Key::Text("lo".into()), Key::Text(" ".into()), Key::Enter];
    typed.into_iter().for_each(|key| press(&mut drawn, key));
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), (String::new(), "Hello ".into()));
    // A new line and what is pasted belong to the message too.
    press_with(&mut drawn, Key::Enter, Mods { shift: true, ..Mods::default() });
    drawn.paste("to\r\nall of ");
    frame(&mut drawn);
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), (String::new(), "Hello \nto\nall of ".into()));
    assert!(!drawn.state.store.answering("per_ses_there"));
    event(&mut drawn, THERE, "permission.replied", json!({"requestID": "per_ses_there"}));
    write(&mut drawn, "you");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), (String::new(), "Hello \nto\nall of you".into()));
}

/// The request came behind it, so nothing had the keyboard when it closed.
#[test]
fn when_the_search_closes_over_a_request_words_go_on_in_the_draft() {
    for answered in [false, true] {
        let (mut drawn, _) = window(THERE, "/work");
        click(&mut drawn, &in_text_box(HERE));
        write(&mut drawn, "Hel");
        press_with(&mut drawn, Key::Command('k'), Mods { ctrl: true, ..Mods::default() });
        event(&mut drawn, HERE, "permission.asked", approval(HERE));
        if answered {
            event(&mut drawn, HERE, "permission.replied", json!({"requestID": format!("per_{HERE}")}));
        }
        press(&mut drawn, Key::Escape);
        write(&mut drawn, "lo");
        assert_eq!(text(&drawn, HERE), "Hello", "answered: {answered}");
        assert!(!drawn.state.store.answering(&format!("per_{HERE}")));
    }
}

/// Whoever types on the display, in whatever stands there, isn't in the main chat, although no other chat has the keyboard.
#[test]
fn a_request_leaves_the_keyboard_to_whoever_types_on_the_display() {
    // Also one that comes on screen because the window gets wider.
    for narrow in [false, true] {
        let (mut drawn, _) = window(THERE, "/work");
        canvas(&mut drawn, 2, json!([]));
        click(&mut drawn, "display-address");
        write(&mut drawn, "let a");
        if narrow {
            drawn.set_viewport((700.0, 900.0), 1.0);
            frame(&mut drawn);
        }
        event(&mut drawn, HERE, "permission.asked", approval(HERE));
        drawn.set_viewport((1400.0, 900.0), 1.0);
        frame(&mut drawn);
        assert!(drawn.find(&format!("request-per_{HERE}")).is_some());
        write(&mut drawn, " = 1;");
        event(&mut drawn, HERE, "permission.replied", json!({"requestID": format!("per_{HERE}")}));
        write(&mut drawn, " //");
        let tree = drawn.accessibility_tree();
        let values: Vec<&str> = tree.nodes.iter().filter_map(|(_, node)| node.value()).collect();
        assert!(values.contains(&"let a = 1; //"), "narrow: {narrow}, {values:?}");
        assert_eq!(text(&drawn, HERE), "");
    }
}

/// The server took the answer that was given here.
fn taken(drawn: &mut Runtime<App>, request: &str) {
    drawn.update(|s, _| s.store.apply(types::Update::Answered(request.to_owned())));
    frame(drawn);
}

/// The click on a button of the card takes the cursor away from where somebody types, and the answer gives it back.
#[test]
fn whoever_answers_goes_on_where_they_typed() {
    let answers = |drawn: &mut Runtime<App>, id: &str| {
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        click(drawn, &format!("once-{id}"));
        taken(drawn, id);
    };
    let asks = |id: &str| json!({"id": id, "action": "shell", "resources": ["ls"]});
    let has = |drawn: &mut Runtime<App>, words: &str| {
        drawn.accessibility_tree().nodes.iter().any(|(_, node)| node.value() == Some(words))
    };

    // On the display, in the middle of a word, with two requests one after the other.
    let (mut drawn, _) = window(THERE, "/work");
    canvas(&mut drawn, 2, json!([]));
    click(&mut drawn, "display-address");
    write(&mut drawn, "hbor");
    (0..3).for_each(|_| press(&mut drawn, Key::Left));
    ["per_one", "per_two"].into_iter().for_each(|id| event(&mut drawn, HERE, "permission.asked", asks(id)));
    ["per_one", "per_two"].into_iter().for_each(|id| answers(&mut drawn, id));
    write(&mut drawn, "ar");
    assert!(has(&mut drawn, "harbor"));

    // In the other chat.
    let (mut drawn, _) = window(THERE, "/work");
    click(&mut drawn, &in_text_box(THERE));
    write(&mut drawn, "half a ");
    event(&mut drawn, HERE, "permission.asked", asks("per_one"));
    answers(&mut drawn, "per_one");
    write(&mut drawn, "word");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), (String::new(), "half a word".into()));

    // What they typed in is gone by then, so it is the text box.
    let (mut drawn, _) = window(THERE, "/work");
    click(&mut drawn, &in_text_box(THERE));
    event(&mut drawn, HERE, "permission.asked", asks("per_one"));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    click(&mut drawn, "once-per_one");
    canvas(&mut drawn, 2, json!([]));
    taken(&mut drawn, "per_one");
    write(&mut drawn, "here");
    assert_eq!(text(&drawn, HERE), "here");

    // A button isn't a place for words. The keyboard comes to one by itself when a tab is closed, and a space presses it.
    let (mut drawn, _) = window(THERE, "/work");
    canvas(&mut drawn, 2, json!([]));
    click(&mut drawn, "display-address");
    event(&mut drawn, HERE, "permission.asked", asks("per_one"));
    drawn.update(|_, tx| tx.focus("open-changes", false));
    frame(&mut drawn);
    answers(&mut drawn, "per_one");
    write(&mut drawn, " here");
    assert_eq!(text(&drawn, HERE), " here");

    // Whoever went on elsewhere before they answered stays with the chat.
    let (mut drawn, _) = window(THERE, "/work");
    click(&mut drawn, &in_text_box(THERE));
    click(&mut drawn, "swap");
    event(&mut drawn, HERE, "permission.asked", asks("per_one"));
    answers(&mut drawn, "per_one");
    write(&mut drawn, "here");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("here".into(), String::new()));
}

/// The card that stands in each chat on screen.
fn cards(drawn: &Runtime<App>) -> Vec<Option<String>> {
    let s = &drawn.state;
    s.chats().iter().map(|chat| ::approvals::card(s, chat, s.directory_of(chat).unwrap_or_default())).collect()
}

/// Whatever the person does between, after a request came, was answered or went, a space presses nothing.
#[test]
fn a_request_never_leaves_the_keyboard_on_a_button() {
    for seed in 0..12_u64 {
        let (mut drawn, _) = window(THERE, "/work");
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut dice = |sides: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % sides
        };
        let (mut asked, mut revision, mut did) = (0, 2, Vec::new());
        for _ in 0..40 {
            let waits: Vec<String> = drawn.state.store.requests().iter().map(|request| request.id.clone()).collect();
            let step = dice(9);
            did.push(step);
            let before = cards(&drawn);
            let decides = match step {
                0 | 1 => {
                    let key = in_text_box(if step == 0 { HERE } else { THERE });
                    if drawn.find(&key).is_some() {
                        click(&mut drawn, &key);
                    }
                    false
                }
                2 => {
                    // As when the element that had the keyboard is gone.
                    let button = ["swap", "search", "open-changes", "show-display", "show-chat"][dice(5) as usize];
                    drawn.update(|_, tx| tx.focus(button, true));
                    frame(&mut drawn);
                    false
                }
                3 => {
                    revision += 1;
                    let item = json!({"id": "1", "item": {"kind": "chat", "session": THERE}, "by": "user", "shown": 1});
                    let chat = json!([{"open": "1", "tabs": [item]}]);
                    canvas(&mut drawn, revision, if dice(2) == 0 { chat } else { json!([]) });
                    false
                }
                4 => {
                    drawn.set_viewport(([700.0, 1000.0, 1400.0][dice(3) as usize], 900.0), 1.0);
                    frame(&mut drawn);
                    false
                }
                5 if drawn.find("display-address").is_some() => {
                    click(&mut drawn, "display-address");
                    false
                }
                6 if !waits.is_empty() => {
                    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
                    let shown = waits.iter().find(|id| drawn.find(&format!("once-{id}")).is_some());
                    if let Some(id) = shown {
                        click(&mut drawn, &format!("once-{id}"));
                        taken(&mut drawn, id);
                    }
                    shown.is_some()
                }
                7 if !waits.is_empty() => {
                    let id = &waits[dice(waits.len() as u64) as usize];
                    taken(&mut drawn, id);
                    true
                }
                _ => {
                    asked += 1;
                    let session = if dice(2) == 0 { HERE } else { THERE };
                    let data = json!({"id": format!("per_{asked}"), "action": "shell", "resources": ["ls"]});
                    event(&mut drawn, session, "permission.asked", data);
                    true
                }
            };
            // One in a chat that nobody sees, or behind another one, changes nothing on the screen.
            if decides && cards(&drawn) != before {
                let mut at = None;
                drawn.update(|_, tx| {
                    let path = tx.focused_path().map(str::to_owned);
                    let types = tx.text_focused() || path.as_ref().is_some_and(|path| ::approvals::is_card(path));
                    at = path.filter(|_| !types);
                });
                assert_eq!(at, None, "seed {seed}, {did:?}");
            }
        }
    }
}

#[test]
fn a_request_leaves_the_keyboard_to_whoever_searches() {
    let (mut drawn, _) = window(THERE, "/work");
    press_with(&mut drawn, Key::Command('k'), Mods { ctrl: true, ..Mods::default() });
    write(&mut drawn, "har");
    event(&mut drawn, HERE, "permission.asked", approval(HERE));
    write(&mut drawn, "bor");
    event(&mut drawn, HERE, "permission.replied", json!({"requestID": format!("per_{HERE}")}));
    write(&mut drawn, " lamp");
    let tree = drawn.accessibility_tree();
    assert!(tree.nodes.iter().any(|(_, node)| node.value() == Some("harbor lamp")));
    assert_eq!(text(&drawn, HERE), "");
}

/// An agent can show it again at any moment, such as while somebody writes a comment.
#[test]
fn a_chat_that_comes_back_takes_the_keyboard_from_nobody() {
    let (mut drawn, asked) = window(THERE, "/work");
    click(&mut drawn, &in_text_box(THERE));
    write(&mut drawn, "for the other");
    show_chat(&mut drawn, THREAD);
    assert!(drawn.find(&in_text_box(THERE)).is_none(), "another tab is in front");
    click(&mut drawn, &in_text_box(HERE));
    event(&mut drawn, HERE, "permission.asked", approval(HERE));
    show_chat(&mut drawn, THERE);
    assert!(drawn.find(&in_text_box(THERE)).is_some(), "it is back");
    write(&mut drawn, " lost?");
    assert_eq!(text(&drawn, THERE), "for the other");
    // Nor does Escape stop its agent.
    event(&mut drawn, THERE, "session.execution.started", json!({}));
    asked.take(&drawn.state.agents);
    press(&mut drawn, Key::Escape);
    let asked = asked.take(&drawn.state.agents);
    assert!(!asked.iter().any(|asked| asked.starts_with(&format!("stop {THERE}"))), "{asked:?}");
}

/// A narrow window shows the chat or the display.
#[test]
fn the_main_chat_is_on_screen_only_while_it_is_drawn() {
    let (mut drawn, _) = window_of(THERE, "/work", (700.0, 700.0));
    assert_eq!(drawn.state.chats(), [HERE]);
    event(&mut drawn, HERE, "permission.asked", approval(HERE));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    drawn.state.projects.canvas_first = true;
    frame(&mut drawn);
    assert_eq!(drawn.state.chats(), [THERE]);
    drawn.state.projects.canvas_first = false;
    frame(&mut drawn);
    assert_eq!(drawn.state.chats(), [HERE]);
    click(&mut drawn, &format!("once-per_{HERE}"));
    assert!(!drawn.state.store.answering("per_ses_here"), "it has only just come back");
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    click(&mut drawn, &format!("once-per_{HERE}"));
    assert!(drawn.state.store.answering("per_ses_here"));
}

/// Whatever lay over it: nobody could read it there.
#[test]
fn a_request_counts_from_when_nothing_lies_over_it_any_more() {
    let (mut drawn, _) = window(THERE, "/work");
    event(&mut drawn, HERE, "permission.asked", approval(HERE));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    let once = format!("once-per_{HERE}");
    press_with(&mut drawn, Key::Command('k'), Mods { ctrl: true, ..Mods::default() });
    assert!(::projects::is_open(&drawn.state), "the command palette");
    press(&mut drawn, Key::Escape);
    assert!(!::projects::is_open(&drawn.state));
    click(&mut drawn, &once);
    assert!(!drawn.state.store.answering("per_ses_here"), "it has only just come into sight");
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    click(&mut drawn, &once);
    assert!(drawn.state.store.answering("per_ses_here"));
}

/// The same where the list of conversations is folded and lies over the chat.
#[test]
fn a_request_counts_from_when_the_folded_list_is_gone() {
    let (mut drawn, _) = window_of(THERE, "/work", (700.0, 900.0));
    drawn.state.projects.canvas_first = false;
    event(&mut drawn, HERE, "permission.asked", approval(HERE));
    click(&mut drawn, "show-channels");
    assert!(::projects::is_open(&drawn.state), "the list");
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    press(&mut drawn, Key::Escape);
    assert!(!::projects::is_open(&drawn.state));
    let once = format!("once-per_{HERE}");
    click(&mut drawn, &once);
    assert!(!drawn.state.store.answering("per_ses_here"), "it has only just come into sight");
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    click(&mut drawn, &once);
    assert!(drawn.state.store.answering("per_ses_here"));
}

/// The other way round: the thread is the main chat, and its conversation stands on the display.
#[test]
fn a_request_stands_once_also_when_the_thread_is_the_main_chat() {
    let (mut drawn, _) = window(THERE, "/work");
    drawn.update(|s, tx| s.open(THREAD, tx));
    frame(&mut drawn);
    let tab = json!({"id": "1", "item": {"kind": "chat", "session": HERE}, "by": "user", "shown": 1});
    let canvas = json!({"revision": 1, "next": 2, "sides": [{"open": "1", "tabs": [tab]}], "front": 0, "ratio": 0.5});
    let data = json!({"session": THREAD, "canvas": canvas});
    event(&mut drawn, THREAD, "rpc.command-center.canvas.changed", data);
    assert_eq!(drawn.state.chats(), [THREAD, HERE]);
    event(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    frame(&mut drawn);
    assert_eq!(foots(&drawn), [false, true]);
    assert!(host::words(&mut drawn).contains("waits for you, in its own chat"));
}

/// Whether the card of the thread's request stands in the main chat, and in its own.
fn foots(drawn: &Runtime<App>) -> [bool; 2] {
    let card = format!("request-per_{THREAD}");
    let all: Vec<String> = drawn.elements().into_iter().map(|one| one.path).collect();
    let stands = |foot: &str| {
        let foot = crate::view::foot_key(foot);
        all.iter().any(|path| path.contains(&foot) && path.contains(&card))
    };
    [HERE, THREAD].map(stands)
}

/// It is never out of sight: a tab that is in front isn't enough.
#[test]
fn a_threads_request_stands_where_it_can_be_seen() {
    // A window that shows only the chat, one that shows only the display, one that is very low, and a common one.
    for (size, display, expected) in [
        ((700.0, 700.0), false, [true, false]),
        ((700.0, 700.0), true, [false, true]),
        ((1400.0, 280.0), false, [true, true]),
        ((1400.0, 700.0), false, [false, true]),
    ] {
        let (mut drawn, _) = window_of(THREAD, "/work", size);
        event(&mut drawn, THREAD, "permission.asked", approval(THREAD));
        drawn.state.projects.canvas_first = display;
        // It comes to rest, and doesn't go back and forth.
        for _ in 0..5 {
            frame(&mut drawn);
            assert_eq!(foots(&drawn), expected, "{size:?}, the display in front: {display}");
        }
    }
    // On a page that isn't about this conversation there is no chat at all.
    let (mut drawn, _) = window(THREAD, "/work");
    event(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    drawn.state.page = Page::Start;
    frame(&mut drawn);
    assert_eq!(foots(&drawn), [false, false]);
    drawn.state.page = Page::Talk;
    frame(&mut drawn);
    assert_eq!(foots(&drawn), [false, true]);
    click(&mut drawn, &format!("once-per_{THREAD}"));
    assert!(!drawn.state.store.answering("per_ses_thread"), "it has only just come back");
}

#[test]
fn a_threads_request_stands_in_its_own_chat_and_leaves_the_main_one_free() {
    let (mut drawn, _) = window(THREAD, "/work");
    write(&mut drawn, "Go ");
    event(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    assert_eq!(foots(&drawn), [false, true]);
    assert!(host::words(&mut drawn).contains("waits for you, in its own chat"));
    write(&mut drawn, "on");
    assert_eq!(text(&drawn, HERE), "Go on", "the Coordinator can be written to meanwhile");
    let once = format!("once-per_{THREAD}");
    click(&mut drawn, &once);
    assert!(!drawn.state.store.answering("per_ses_thread"), "nobody could read it yet");
    // Its tab makes way for another one, so nothing of it would be on screen.
    show_chat(&mut drawn, THERE);
    assert_eq!(foots(&drawn), [true, false]);
    assert!(drawn.find("waits-beside").is_none(), "the card says it itself");
    click(&mut drawn, &once);
    assert!(!drawn.state.store.answering("per_ses_thread"), "it has only just come here");
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    click(&mut drawn, &once);
    assert!(drawn.state.store.answering("per_ses_thread"));
}

#[test]
fn escape_stops_the_agent_whose_chat_has_the_keyboard() {
    // Also from its messages. A thread has no text box at all.
    let cases = [
        (THERE, HERE, in_text_box(HERE)),
        (THERE, THERE, in_text_box(THERE)),
        (THERE, THERE, format!("conversation-{THERE}")),
        (THREAD, THREAD, format!("conversation-{THREAD}")),
        (THREAD, HERE, format!("conversation-{HERE}")),
    ];
    for (beside, stops, place) in cases {
        let (mut drawn, asked) = window(beside, "/work");
        for id in [HERE, THERE, THREAD] {
            event(&mut drawn, id, "session.execution.started", json!({}));
        }
        asked.take(&drawn.state.agents);
        if place.starts_with("text-box") {
            click(&mut drawn, &place);
        } else {
            let to = place.clone();
            drawn.update(move |_, tx| tx.focus(to.clone(), true));
            frame(&mut drawn);
            let key = drawn.presented_focus_key().expect("it can have the keyboard");
            assert!(key.ends_with(stops), "{key}");
        }
        press(&mut drawn, Key::Escape);
        let stopped: Vec<String> =
            asked.take(&drawn.state.agents).into_iter().filter(|asked| asked.starts_with("stop")).collect();
        let only = |one: &String| one.split(' ').nth(1) == Some(stops);
        assert!(!stopped.is_empty() && stopped.iter().all(only), "{place} beside {beside}: {stopped:?}");
    }
}

#[test]
fn a_file_of_a_thread_with_a_folder_of_its_own_is_never_mistaken_for_the_one_here() {
    let file = || Item::File { path: "lamp.md".into(), lines: None };
    for (folder, in_dialog) in [("/work", false), ("/work/.trees/lamp", true)] {
        let (mut drawn, asked) = window(THREAD, folder);
        drawn.state.display.keyboard = Some(THREAD.into());
        drawn.update(|s, tx| show(s, file(), Beside::Tab, tx));
        assert_eq!(drawn.state.display.state.has_dialog(), in_dialog, "{folder}");
        let tabs: Vec<String> =
            asked.take(&drawn.state.agents).into_iter().filter(|asked| asked.contains("lamp.md")).collect();
        // The plugin puts it on the display that is on screen.
        assert_eq!(tabs.iter().any(|asked| asked.starts_with(&format!("display {HERE}"))), !in_dialog, "{tabs:?}");
        assert!(!tabs.iter().any(|asked| asked.starts_with(&format!("display {THREAD}"))), "{tabs:?}");
        use conversation::ConversationHost as _;
        assert_eq!(drawn.state.has_tab(THREAD, &file()), in_dialog, "its card turns into a tab only when it gets one");
    }
}

#[test]
fn its_messages_are_read_when_it_comes_to_the_front_and_it_says_when_it_is_gone() {
    let (mut drawn, asked) = window(HERE, "/work");
    assert!(host::words(&mut drawn).contains("open beside the display"), "one chat isn't drawn twice");
    show_chat(&mut drawn, THREAD);
    let went = asked.take(&drawn.state.agents);
    assert!(went.iter().any(|asked| asked.contains(THREAD)), "{went:?}");
    assert_eq!(drawn.state.chats(), [HERE, THREAD]);
    assert!(drawn.find(&in_text_box(THREAD)).is_none(), "a thread takes its work from its conversation");
    assert!(drawn.find("thread-bar").is_some() && drawn.find("to-coordinator").is_none(), "that is open already");
    drawn.state.agents.hear_event("session.deleted", &json!({"sessionID": THREAD}));
    frame(&mut drawn);
    assert!(host::words(&mut drawn).contains("was deleted"));
    drawn.state.page = Page::Start;
    frame(&mut drawn);
    assert!(drawn.state.chats().is_empty());
}

/// A thread has a text box while its task waits for the user, also here.
#[test]
fn a_thread_that_asks_is_answered_in_its_chat_on_the_display() {
    use types::tracker::{Author, Content, Project, ProjectState, Task, TaskState, Update, sample};
    let task = |state: TaskState, revision: u64| {
        let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
            "place": {"folder": "/work"}, "check": "", "state": state, "session": THREAD, "position": 1.0}))
        .unwrap();
        let record = sample("task_lamp", Author::User, 1, Content::Task(Box::new(task)));
        types::tracker::Record { revision, ..record }
    };
    let (mut drawn, asked) = window(THREAD, "/work");
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let project = sample("project_work", Author::User, 1, Content::Project(is));
    drawn.state.store.records.apply(Update::All(vec![project, task(TaskState::Working, 1)]));
    write(&mut drawn, "for the");
    assert!(drawn.find(&in_text_box(THREAD)).is_none());

    drawn.state.store.records.apply(Update::Record(Box::new(task(TaskState::NeedsUser, 2))));
    frame(&mut drawn);
    assert!(drawn.find(&in_text_box(THREAD)).is_some() && drawn.find("asked-here").is_some());
    write(&mut drawn, " Coordinator");
    click(&mut drawn, &in_text_box(THREAD));
    write(&mut drawn, "Red.");

    // The Coordinator was faster. What was written stays, and the keyboard isn't in a field that nobody sees.
    let gone = |drawn: &mut Runtime<App>| {
        assert!(drawn.find(&in_text_box(THREAD)).is_none());
        assert!(!drawn.state.text_box.state.draft(THREAD).unwrap().edit.focused);
        write(drawn, "!");
        assert_eq!(text(drawn, HERE), "for the Coordinator");
    };
    drawn.state.store.records.apply(Update::Record(Box::new(task(TaskState::Working, 3))));
    frame(&mut drawn);
    gone(&mut drawn);
    assert_eq!(text(&drawn, THREAD), "Red.");
    assert!(host::words(&mut drawn).contains("It is back in the text box when this thread asks"));

    // It asks again, and gets that. With the answer it works, so the text box goes.
    drawn.state.store.records.apply(Update::Record(Box::new(task(TaskState::NeedsUser, 4))));
    frame(&mut drawn);
    click(&mut drawn, &in_text_box(THREAD));
    press(&mut drawn, Key::Enter);
    let sent: Vec<String> =
        asked.take(&drawn.state.agents).into_iter().filter(|asked| asked.starts_with("send")).collect();
    assert_eq!(sent, [format!("send {THREAD}")]);
    gone(&mut drawn);
}
