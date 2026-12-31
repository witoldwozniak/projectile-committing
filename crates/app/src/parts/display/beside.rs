//! Tests of a chat on the display, beside the main one.

use opencode::testing::{Asked, Incoming, approval, session};
use rune::{AppSpec, Env, Key, KeyEvent, Mods, Runtime};
use serde_json::{Value, json};
use types::tracker::TaskState;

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

/// An empty display is closed, so whoever goes to its field opens it first.
fn opened_for(drawn: &mut Runtime<App>, key: &str) {
    if key == "display-address" && drawn.find(key).is_none() {
        host::click(drawn, "show-display");
        frames(drawn);
    }
}

fn click(drawn: &mut Runtime<App>, key: &str) {
    opened_for(drawn, key);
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

/// The second click of a double click on a card hits what comes in its place.
#[test]
fn what_comes_in_the_place_of_a_card_stands_still_and_takes_no_click_for_half_a_second() {
    for chat in [HERE, THERE] {
        for button in ["permissions", "model", "add"] {
            let (mut drawn, _) = window(THERE, "/work");
            let button = format!("{button}-{chat}");
            let at = drawn.find(&button).unwrap();
            event(&mut drawn, chat, "permission.asked", approval(chat));
            drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
            let replied = json!({"sessionID": chat, "requestID": format!("per_{chat}")});
            drawn.state.agents.hear_event("permission.replied", &replied);
            for step in 0..20 {
                let now = drawn.state.frame.0 + 1.0 / 60.0;
                drawn.update(|s, tx| {
                    s.poll(now, tx);
                });
                drawn.frame(1.0 / 60.0);
                assert_eq!(drawn.find(&button), Some(at), "{button} in frame {step}");
            }
            let open = |drawn: &Runtime<App>| ::text_box::is_open(&drawn.state.text_box.state);
            // Whoever goes on clicking still hasn't seen it.
            for wait in [0, 70, 250, 450, 450] {
                drawn.state.approvals.state.pass(std::time::Duration::from_millis(wait));
                click(&mut drawn, &button);
                assert!(!open(&drawn), "{button}, after another {wait} ms");
            }
            // The keyboard is in the text box all the time.
            if chat == HERE {
                write(&mut drawn, "Hello");
                assert_eq!(text(&drawn, HERE), "Hello");
            }
            drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
            frame(&mut drawn);
            click(&mut drawn, &button);
            assert!(open(&drawn), "{button}");
        }
    }
}

/// A line that comes above the text box, such as that of a thread, moves nothing below it, not even while the rest glides.
#[test]
fn a_line_that_comes_above_the_text_box_moves_none_of_its_buttons() {
    let (mut drawn, _) = window(THERE, "/work");
    let button = format!("permissions-{HERE}");
    let at = drawn.find(&button).unwrap();
    drawn.state.agents.hear_event("permission.asked", &{
        let mut asked = approval(THREAD);
        asked["sessionID"] = THREAD.into();
        asked
    });
    for step in 0..40 {
        let now = drawn.state.frame.0 + 1.0 / 60.0;
        drawn.update(|s, tx| {
            s.poll(now, tx);
            tx.animated();
        });
        drawn.frame(1.0 / 60.0);
        assert_eq!(drawn.find(&button), Some(at), "in frame {step}");
    }
    assert!(drawn.find(&line()).is_some(), "the line of the thread");
}

/// The card of a thread goes from above the text box, and messages move into its place. One can have something to click there.
#[test]
fn what_moves_into_the_place_of_a_threads_card_takes_no_second_click() {
    let (mut drawn, _) = window(THERE, "/work");
    event(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    click(&mut drawn, &line());
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    frame(&mut drawn);
    let buttons = ["reject", "once"].map(|key| drawn.find(&format!("{key}-per_{THREAD}")).unwrap());
    let replied = json!({"sessionID": THREAD, "requestID": format!("per_{THREAD}")});
    drawn.state.agents.hear_event("permission.replied", &replied);
    let now = drawn.state.frame.0 + 0.1;
    drawn.update(|s, tx| {
        s.poll(now, tx);
    });
    drawn.frame(0.1);
    assert!(drawn.find(&line()).is_none());
    let under = |drawn: &mut Runtime<App>, (x, y): (f32, f32)| {
        drawn.pointer_move(x, y);
        let mut key = None;
        drawn.update(|_, tx| key = tx.hovered().map(str::to_owned));
        key.unwrap_or_default()
    };
    for at in buttons {
        assert!(under(&mut drawn, at).starts_with("cover-"), "{}", under(&mut drawn, at));
    }
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    frame(&mut drawn);
    for at in buttons {
        assert!(!under(&mut drawn, at).starts_with("cover-"), "{}", under(&mut drawn, at));
    }
}

/// They write in one chat and answer in the other with a double click. The second click means nothing, also not where to write.
#[test]
fn the_second_click_on_a_card_that_went_leaves_the_keyboard_where_it_was() {
    let (mut drawn, _) = window(THERE, "/work");
    click(&mut drawn, &in_text_box(THERE));
    write(&mut drawn, "wri");
    event(&mut drawn, HERE, "permission.asked", approval(HERE));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    let (x, y) = drawn.find(&format!("once-per_{HERE}")).unwrap();
    for replied in [true, false] {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.state.approvals.state.pass(std::time::Duration::from_millis(150));
        if replied {
            let replied = json!({"sessionID": HERE, "requestID": format!("per_{HERE}")});
            drawn.state.agents.hear_event("permission.replied", &replied);
        }
        let now = drawn.state.frame.0 + 0.1;
        drawn.update(|s, tx| {
            s.poll(now, tx);
        });
        drawn.frame(0.1);
    }
    assert!(drawn.find(&in_text_box(HERE)).is_some() && !::text_box::is_open(&drawn.state.text_box.state));
    write(&mut drawn, "ting");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), (String::new(), "writing".into()));
}

/// An agent that asks is at work, and Escape stops it everywhere else.
#[test]
fn escape_goes_back_from_what_always_covers_and_stops_no_agent() {
    for asks in [HERE, THREAD] {
        let (mut drawn, asked) = window(THERE, "/work");
        for id in [HERE, THREAD] {
            event(&mut drawn, id, "session.execution.started", json!({}));
        }
        event(&mut drawn, asks, "permission.asked", approval(asks));
        let id = format!("per_{asks}");
        let mut request = drawn.state.store.request(&id).unwrap().clone();
        let types::Ask::Approval(approval) = &mut request.ask else { panic!("an approval") };
        let step = json!({"id": "c1", "tool": "shell", "title": "ls", "state": "running", "input": {"command": "ls"}});
        approval.step = Some(Box::new(serde_json::from_value(step).unwrap()));
        (approval.can_always, approval.always) = (true, vec!["ls *".into()]);
        drawn.state.store.apply(types::Update::Asked(request));
        frame(&mut drawn);
        if asks == THREAD {
            click(&mut drawn, &line());
        }
        let stops =
            |drawn: &Runtime<App>| asked.take(&drawn.state.agents).iter().any(|asked| asked.starts_with("stop"));
        for _ in 0..2 {
            drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
            click(&mut drawn, &format!("look-always-{id}"));
            assert!(drawn.find(&format!("always-{id}")).is_some(), "{asks}");
            press(&mut drawn, Key::Escape);
            assert!(drawn.find(&format!("always-{id}")).is_none() && !stops(&drawn), "{asks}");
        }
        press(&mut drawn, Key::Escape);
        assert!(stops(&drawn), "{asks}: as everywhere else");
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

/// They click "Send" just as the request comes, and go on writing.
#[test]
fn a_click_on_a_request_that_has_just_come_costs_no_letter_and_allows_nothing() {
    for count in 1..6 {
        for chat in [HERE, THERE] {
            let mut drawn = as_it_runs(THERE);
            clicks(&mut drawn, &in_text_box(chat));
            types(&mut drawn, "wri");
            hears(&mut drawn, chat, "permission.asked", approval(chat));
            for _ in 0..count {
                clicks(&mut drawn, &format!("once-per_{chat}"));
            }
            drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
            for word in ["ting", " ", "on"] {
                types(&mut drawn, word);
                drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
            }
            assert!(!drawn.state.store.answering(&format!("per_{chat}")), "{count} clicks");
            assert_eq!(text(&drawn, chat), "writing on", "{count} clicks");
        }
    }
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

/// In a folder, so that its name has a slash.
const FILE: &str = "docs/guide.pdf";

/// Puts a PDF of nine pages in front on the display, and returns the key of its pages.
fn show_pdf(drawn: &mut Runtime<App>, revision: u64) -> String {
    let tab = json!({"id": "9", "item": {"kind": "file", "path": FILE}, "by": "user", "shown": revision});
    canvas(drawn, revision, json!([{"open": "9", "tabs": [tab]}]));
    let file = types::Attachment { data: Some("JVBERi0xLjc=".into()), ..Default::default() };
    drawn.update(|s, tx| {
        // Whoever didn't ask leaves it alone.
        for ticket in (1..2000).map(types::Ticket) {
            hear(s, &types::Update::File { ticket, file: file.clone(), version: "1".into() }, tx);
        }
    });
    frame(drawn);
    let key = pdf::key_of(&format!("file-9-{FILE}-view-/work"), HERE, "/work", FILE);
    // A narrow window may not draw it.
    drawn.state.display.pdfs.get_mut(&key).into_iter().for_each(|pdf| pdf.stand_in(9));
    frame(drawn);
    format!("pdf-pages-{key}")
}

/// Ctrl+F means the document as long as somebody reads or searches it, also in the field of its own search.
#[test]
fn whoever_searches_in_a_pdf_stays_in_it() {
    let (mut drawn, _) = window(THERE, "/work");
    let pages = show_pdf(&mut drawn, 2);
    click(&mut drawn, &pages);
    for time in 1..=3 {
        let mods = rune::Mods { cmd: true, ctrl: !cfg!(target_os = "macos"), ..rune::Mods::NONE };
        drawn.key(KeyEvent { key: Key::Command('f'), mods });
        frame(&mut drawn);
        assert!(!::projects::covers(&drawn.state), "time {time}");
        assert!(drawn.find(&pages.replacen("pages", "words", 1)).is_some());
    }
}

/// A space pages on only in what has the keyboard, so it says where that is. A button would be pressed by it.
#[test]
fn whoever_reads_a_pdf_goes_on_there() {
    let (mut drawn, _) = window(THERE, "/work");
    let pages = show_pdf(&mut drawn, 2);
    click(&mut drawn, &pages);
    let goes_on = |drawn: &mut Runtime<App>, when: &str| {
        let page = |drawn: &mut Runtime<App>| {
            let words = host::words(drawn);
            let (page, _) = words.split_once(" of 9").expect("it says which page it is");
            page.rsplit(' ').next().unwrap().parse::<u32>().unwrap()
        };
        let before = page(drawn);
        (0..2).for_each(|_| write(drawn, " "));
        assert!(page(drawn) > before, "{when}, on page {before}");
    };
    goes_on(&mut drawn, "before");
    let asks = json!({"id": "per_one", "action": "shell", "resources": ["ls"]});
    event(&mut drawn, HERE, "permission.asked", asks);
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    goes_on(&mut drawn, "while the request stands");
    press(&mut drawn, Key::PageDown);
    assert!(!drawn.state.store.answering("per_one"), "the keys were for the PDF");
    click(&mut drawn, "once-per_one");
    taken(&mut drawn, "per_one");
    goes_on(&mut drawn, "after the answer");
    assert_eq!(text(&drawn, HERE), "");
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
    drawn.update(|s, _| s.projects.canvas_first = true);
    frame(&mut drawn);
    assert_eq!(drawn.state.chats(), [THERE]);
    drawn.update(|s, _| s.projects.canvas_first = false);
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
    drawn.update(|s, _| s.projects.canvas_first = false);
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
    assert!(host::words(&mut drawn).contains("needs you, in its own chat"));
}

/// The line above the text box of the main chat that says the thread waits. A click opens its request.
fn line() -> String {
    format!("thread-waits-{HERE}-{THREAD}")
}

/// Whether the thread's request has a line in the main chat, and its card in its own.
fn foots(drawn: &Runtime<App>) -> [bool; 2] {
    let all: Vec<String> = drawn.elements().into_iter().map(|one| one.path).collect();
    let stands = |foot: &str, what: String| {
        let foot = crate::view::foot_key(foot);
        all.iter().any(|path| path.contains(&foot) && path.contains(&what))
    };
    [stands(HERE, line()), stands(THREAD, format!("request-per_{THREAD}"))]
}

/// The card of a thread stands above the text box, and what stands below it can get lower at any time: a message that goes, or the
/// conversation's own card that was answered. A click that was meant for what lay there must not allow anything.
#[test]
fn a_card_that_moves_under_the_pointer_takes_no_click_for_half_a_second() {
    let once = format!("once-per_{THREAD}");
    let opened = |own: bool| {
        let (mut drawn, _) = window(THERE, "/work");
        click(&mut drawn, &in_text_box(HERE));
        drawn.paste("one\ntwo\nthree\nfour");
        event(&mut drawn, THREAD, "permission.asked", approval(THREAD));
        if own {
            event(&mut drawn, HERE, "permission.asked", approval(HERE));
        }
        click(&mut drawn, &line());
        drawn
    };
    for own in [false, true] {
        let falls = |drawn: &mut Runtime<App>| {
            drawn.update(|s, _| {
                if own {
                    s.store.apply(types::Update::Answered(format!("per_{HERE}")));
                }
                s.text_box.state.draft_mut(HERE).expect("it is open").edit = rune::TextEdit::new("");
            });
            (0..30).for_each(|_| frame(drawn));
        };
        // Where its button will be.
        let mut before = opened(own);
        let from = before.find(&once).expect("it is open");
        falls(&mut before);
        let to = before.find(&once).expect("it is still open");
        assert!((from.1 - to.1).abs() > 10.0, "it moved from {from:?} to {to:?}");

        let mut drawn = opened(own);
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        falls(&mut drawn);
        for (x, y) in [to, to] {
            drawn.pointer_move(x, y);
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            frame(&mut drawn);
        }
        assert!(!drawn.state.store.answering(&format!("per_{THREAD}")), "own: {own}");
        // It is read there, too.
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        click(&mut drawn, &once);
        assert!(drawn.state.store.answering(&format!("per_{THREAD}")));
    }
}

/// Whoever looks at what a thread wants goes on in their message.
#[test]
fn a_look_at_a_request_leaves_the_keyboard_in_the_text_box() {
    let (mut drawn, _) = window(THERE, "/work");
    click(&mut drawn, &in_text_box(HERE));
    write(&mut drawn, "ab");
    event(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    for more in ["cd", " ", "ef"] {
        click(&mut drawn, &line());
        write(&mut drawn, more);
    }
    assert_eq!(text(&drawn, HERE), "abcd ef");
    assert!(drawn.find(&format!("once-per_{THREAD}")).is_some(), "three clicks, and no space closed it");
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
        drawn.update(move |s, _| s.projects.canvas_first = display);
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
    assert!(host::words(&mut drawn).contains("needs you, in its own chat"));
    write(&mut drawn, "on");
    assert_eq!(text(&drawn, HERE), "Go on", "the Coordinator can be written to meanwhile");
    let once = format!("once-per_{THREAD}");
    click(&mut drawn, &once);
    assert!(!drawn.state.store.answering("per_ses_thread"), "nobody could read it yet");
    // Its tab makes way for another one, so nothing of it would be on screen.
    show_chat(&mut drawn, THERE);
    assert_eq!(foots(&drawn), [true, false]);
    assert!(drawn.find("waits-beside").is_none(), "the line says it itself");
    write(&mut drawn, " now");
    assert_eq!(text(&drawn, HERE), "Go on now", "nor does it take the text box here");
    assert!(drawn.find(&once).is_none());
    click(&mut drawn, &line());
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

/// A tab outlives the chat that its picture came from, also into the next window.
#[test]
fn a_picture_of_a_chat_that_is_not_open_has_its_messages_read() {
    let (mut drawn, asked) = window(HERE, "/work");
    let opens = |drawn: &Runtime<App>| {
        let went = asked.take(&drawn.state.agents);
        went.iter().filter(|asked| asked.contains(THREAD)).count()
    };
    let item = json!({"kind": "attached", "session": THREAD, "message": "msg_plan", "at": 0});
    let sides = json!([{"open": "1", "tabs": [{"id": "1", "item": item, "by": "user", "shown": 2}]}]);
    canvas(&mut drawn, 2, sides.clone());
    assert!(host::words(&mut drawn).contains("still loading"));
    assert!(opens(&drawn) > 0, "nobody else reads that thread");
    frame(&mut drawn);
    assert_eq!(opens(&drawn), 0, "it is asked for once");
    let data = Some("PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI4IiBoZWlnaHQ9IjgiLz4=".into());
    let file = types::Attachment { name: "Plan.svg".into(), mime: "image/svg+xml".into(), data };
    let message = types::UserMessage { id: "msg_plan".into(), files: vec![file], ..Default::default() };
    let messages = vec![types::Message::User(message)];
    let failed = types::Update::MessagesFailed { session: THREAD.into(), why: "The pier is closed.".into() };
    drawn.update(|s, _| s.store.apply(failed));
    frame(&mut drawn);
    assert!(host::words(&mut drawn).contains("The pier is closed."));
    drawn.update(|s, _| s.store.apply(types::Update::Messages { session: THREAD.into(), messages, older: false }));
    frame(&mut drawn);
    let words = host::words(&mut drawn);
    // The folder "/work" can't be found on this computer, and the window says that too.
    let fails = ["can't be shown", "can't be read"].iter().any(|says| words.contains(says));
    assert!(words.contains("Plan.svg") && !fails, "{words}");
    drawn.state.agents.hear_event("session.deleted", &json!({"sessionID": THREAD}));
    canvas(&mut drawn, 3, json!([]));
    canvas(&mut drawn, 4, sides);
    assert!(host::words(&mut drawn).contains("was deleted"));
}

/// The content is in the message, also when no file of that name is in the project.
#[test]
fn a_pdf_of_a_message_opens_in_the_view_for_pdfs() {
    let (mut drawn, _) = window(HERE, "/work");
    let pdf = |id: &str| {
        let data = Some("JVBERi0xLjc=".into());
        let file = types::Attachment { name: "Costs.pdf".into(), mime: "application/pdf".into(), data };
        types::Message::User(types::UserMessage { id: id.into(), files: vec![file], ..Default::default() })
    };
    let messages = vec![pdf("msg_1"), pdf("msg_2")];
    drawn.update(|s, _| s.store.apply(types::Update::Messages { session: HERE.into(), messages, older: false }));
    let mut keys = Vec::new();
    for message in ["msg_1", "msg_2"] {
        let item = types::Item::Attached { session: HERE.into(), message: message.into(), step: None, at: 0 };
        let name = ::display::name_of(&item);
        drawn.update(|s, tx| show(s, item, host::Beside::Over, tx));
        frame(&mut drawn);
        let key = pdf::key_of(&name, HERE, "", "Costs.pdf");
        assert!(drawn.state.display.pdfs.get(&key).is_some(), "{message} is open");
        keys.push(key);
    }
    assert_ne!(keys[0], keys[1], "two files with one name");
}

/// The display shows what the text box keeps. Closing it leaves all of that as it was, and the keyboard in the text box.
#[test]
fn a_picture_in_a_text_box_opens_large_and_the_draft_stays() {
    use base64::Engine as _;
    let icon = include_bytes!("../../../../phone/page/icon-192.png");
    let data = base64::engine::general_purpose::STANDARD.encode(icon);
    let picture =
        |name: &str| types::Attachment { name: name.into(), mime: "image/png".into(), data: Some(data.clone()) };
    for chat in [HERE, THERE] {
        let (mut drawn, asked) = window(THERE, "/work");
        click(&mut drawn, &in_text_box(chat));
        write(&mut drawn, "Is this the lamp?");
        drawn.update(|s, tx| {
            for name in ["lamp.png", "pier.png"] {
                s.insert(chat, host::Insert::Attachment(picture(name)), tx);
            }
        });
        // They are read beside the window.
        let large = format!("large-{chat}-1");
        for _ in 0..2000 {
            frame(&mut drawn);
            if drawn.presented(&large).is_some_and(|([_, _, _, high], _)| high == look::small::SIDE) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let draft = |drawn: &Runtime<App>| drawn.state.text_box.state.draft(chat).unwrap().written();
        let before = draft(&drawn);
        asked.take(&drawn.state.agents);

        click(&mut drawn, &large);
        assert!(drawn.find("over").is_some(), "{chat}");
        let words = host::words(&mut drawn);
        assert!(words.contains("pier.png") && words.contains("2 of 2"), "{words}");
        press(&mut drawn, Key::Left);
        let words = host::words(&mut drawn);
        assert!(words.contains("lamp.png") && words.contains("1 of 2"), "{words}");
        // Nothing gets to the text box behind it.
        write(&mut drawn, "x");
        press(&mut drawn, Key::Escape);
        assert!(drawn.find("over").is_none(), "{chat}");
        assert_eq!(draft(&drawn), before);
        assert_eq!(asked.take(&drawn.state.agents), [""; 0], "nobody is told, and no agent is stopped");
        write(&mut drawn, " Or this?");
        assert_eq!(text(&drawn, chat), "Is this the lamp? Or this?");

        click(&mut drawn, &format!("remove-{chat}-0"));
        assert!(drawn.find("over").is_none());
        let left: Vec<String> = draft(&drawn).files.iter().map(|file| file.name.clone()).collect();
        assert_eq!(left, ["pier.png"]);
    }
}

/// The Worker in the thread `session` has a task, which is in this state now. The first `revision` is 1.
fn has_task(drawn: &mut Runtime<App>, session: &str, state: TaskState, revision: u64) {
    use types::tracker::{Author, Content, Project, ProjectState, Record, Task, Update, sample};
    let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
        "place": {"folder": "/work"}, "check": "", "state": state, "session": session, "position": 1.0}))
    .unwrap();
    let task = Record { revision, ..sample("task_lamp", Author::User, 1, Content::Task(Box::new(task))) };
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let project = sample("project_work", Author::User, 1, Content::Project(is));
    let update = if revision == 1 { Update::All(vec![project, task]) } else { Update::Record(Box::new(task)) };
    drawn.state.store.records.apply(update);
    frame(drawn);
}

/// A thread has a text box while its task waits for the user, also here.
#[test]
fn a_thread_that_asks_is_answered_in_its_chat_on_the_display() {
    let (mut drawn, asked) = window(THREAD, "/work");
    has_task(&mut drawn, THREAD, TaskState::Working, 1);
    write(&mut drawn, "for the");
    assert!(drawn.find(&in_text_box(THREAD)).is_none());

    has_task(&mut drawn, THREAD, TaskState::NeedsUser, 2);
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
    has_task(&mut drawn, THREAD, TaskState::Working, 3);
    gone(&mut drawn);
    assert_eq!(text(&drawn, THREAD), "Red.!");
    assert!(host::words(&mut drawn).contains("It is back in the text box when this agent asks"));

    // It asks again, and gets that. With the answer it works, so the text box goes.
    has_task(&mut drawn, THREAD, TaskState::NeedsUser, 4);
    click(&mut drawn, &in_text_box(THREAD));
    press(&mut drawn, Key::Enter);
    let sent: Vec<String> =
        asked.take(&drawn.state.agents).into_iter().filter(|asked| asked.starts_with("send")).collect();
    assert_eq!(sent, [format!("send {THREAD}")]);
    gone(&mut drawn);
}

/// Such as a comment on a line that a Worker changed. In the thread itself nobody could send it.
#[test]
fn a_comment_in_a_thread_goes_where_it_can_be_sent() {
    const DEEP: &str = "ses_deep";
    let comment = |drawn: &mut Runtime<App>, session: &str, text: &str| {
        let comment = host::Insert::Comment { path: "lamp.txt".into(), lines: (3, 3), text: text.into() };
        drawn.update(|s, tx| host::Host::insert(s, session, comment, tx));
        frame(drawn);
    };
    let (mut drawn, asked) = window(THREAD, "/work");
    drawn.state.agents.hear_info(session(DEEP, Some(THREAD), "/work", 4));
    frame(&mut drawn);
    let name = host::Host::name(&drawn.state, THREAD);
    drawn.update(|s, tx| s.open(THREAD, tx));
    frame(&mut drawn);
    comment(&mut drawn, THREAD, "Brighter.");
    comment(&mut drawn, THREAD, "Much brighter.");
    let both = format!("#{name} lamp.txt:3-3: Brighter.\n#{name} lamp.txt:3-3: Much brighter.");
    assert_eq!((text(&drawn, HERE), text(&drawn, THREAD)), (both.clone(), String::new()));
    // The window stays, and says where they are.
    assert_eq!(drawn.state.here(), THREAD);
    let said = host::words(&mut drawn);
    assert!(said.contains("2 notes about this thread wait in your message to #"), "{said}");

    // A thread of the thread: up to the conversation, past what has no text box.
    drawn.update(|s, tx| s.open(DEEP, tx));
    frame(&mut drawn);
    assert!(drawn.find("notes").is_none());
    comment(&mut drawn, DEEP, "Dim it.");
    assert!(text(&drawn, HERE).starts_with(&both) && text(&drawn, HERE).ends_with("lamp.txt:3-3: Dim it."));
    assert!(host::words(&mut drawn).contains("1 note about this thread waits"));

    // Its Worker asks, and is answered right there. What is above stays where it is.
    has_task(&mut drawn, THREAD, TaskState::Working, 1);
    has_task(&mut drawn, THREAD, TaskState::NeedsUser, 2);
    comment(&mut drawn, DEEP, "Dim that too.");
    assert!(text(&drawn, THREAD).ends_with("lamp.txt:3-3: Dim that too."), "the nearest that can be written in");
    drawn.update(|s, tx| s.open(THREAD, tx));
    frame(&mut drawn);
    comment(&mut drawn, THREAD, "Red.");
    assert!(text(&drawn, THREAD).ends_with("\nlamp.txt:3-3: Red."));
    assert!(drawn.find("notes").is_none(), "here it can be sent");
    has_task(&mut drawn, THREAD, TaskState::Working, 3);

    assert!(drawn.find("to-notes").is_none(), "the bar below leads there");
    event(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    click(&mut drawn, "to-notes");
    assert_eq!(drawn.state.here(), HERE);
    asked.take(&drawn.state.agents);
    press(&mut drawn, Key::Enter);
    let sent = asked.take(&drawn.state.agents);
    assert!(sent.contains(&format!("send {HERE}")), "{sent:?}");
}

/// It leaves its room to the chat until something is on it. Somebody who works there keeps it.
#[test]
fn an_empty_display_is_closed_until_something_opens() {
    let (mut drawn, _) = window_of(THERE, "/work", (1400.0, 900.0));
    let width = |drawn: &Runtime<App>, key: &str| drawn.presented(key).map(|one| one.0[2]);
    let shows = |drawn: &mut Runtime<App>, revision: u64, sides: Value| {
        canvas(drawn, revision, sides);
        frames(drawn);
    };
    let file = json!({"id": "1", "item": {"kind": "file", "path": "notes.md"}, "by": "agent", "shown": 1});
    shows(&mut drawn, 2, json!([]));
    assert_eq!(width(&drawn, "display-column"), None);
    let whole = width(&drawn, "chat-column").unwrap();
    // An agent opens something, and it is closed again.
    shows(&mut drawn, 3, json!([{"open": "1", "tabs": [file.clone()]}]));
    let (chat, display) = (width(&drawn, "chat-column").unwrap(), width(&drawn, "display-column").unwrap());
    assert!(display > 300.0 && (chat + display - whole).abs() < 2.0, "{chat}, {display}, {whole}");
    assert!(drawn.find("show-display").is_none(), "it is there");
    shows(&mut drawn, 4, json!([]));
    assert_eq!((width(&drawn, "display-column"), width(&drawn, "chat-column")), (None, Some(whole)));
    // The user opens it to look what there is, and closes it.
    for (is_open, button) in [(true, "show-display"), (false, "display-hide"), (true, "show-display")] {
        clicks(&mut drawn, button);
        assert_eq!(width(&drawn, "display-column").is_some(), is_open);
    }
    // What they opened it for is on it now. Without that it closes.
    shows(&mut drawn, 5, json!([{"open": "1", "tabs": [file]}]));
    assert!(width(&drawn, "display-column").is_some());
    shows(&mut drawn, 6, json!([]));
    assert_eq!(width(&drawn, "display-column"), None);
}

/// Words that are in no file yet are for the user, also without a tab. Hiding them takes one click, however they came.
#[test]
fn unsaved_words_without_a_tab_open_the_display_and_can_be_hidden() {
    let (mut drawn, _) = window_of(THERE, "/work", (1400.0, 900.0));
    canvas(&mut drawn, 2, json!([]));
    frames(&mut drawn);
    let is_open = |drawn: &Runtime<App>| drawn.presented("display-column").is_some();
    assert!(!is_open(&drawn));
    let left = json!([{"directory": "/work", "path": "gone.csv", "where": "cell B4", "text": "never finished"}]);
    drawn.update(|s, tx| {
        s.keep(::editors::words::OPEN, left);
        ::editors::restore(s, tx);
    });
    frames(&mut drawn);
    assert!(is_open(&drawn));
    for (open, button) in [(false, "display-hide"), (true, "show-display"), (false, "display-hide")] {
        clicks(&mut drawn, button);
        assert_eq!(is_open(&drawn), open, "{button}");
    }
}

/// In a window with room for one, the user goes to the display and types there. More room brings the chat back.
#[test]
fn a_window_that_gets_wider_leaves_the_keyboard_where_the_user_is() {
    let (mut drawn, _) = window_of(THERE, "/work", (700.0, 900.0));
    drawn.update(|s, _| s.projects.canvas_first = false);
    frame(&mut drawn);
    click(&mut drawn, &in_text_box(HERE));
    write(&mut drawn, "for the chat");
    let canvas = json!({"revision": 9, "next": 2, "sides": [], "front": 0, "ratio": 0.5});
    event(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    click(&mut drawn, "show-display");
    frame(&mut drawn);
    click(&mut drawn, "display-address");
    write(&mut drawn, "lamps");
    drawn.set_viewport((1400.0, 900.0), 1.0);
    frame(&mut drawn);
    frame(&mut drawn);
    write(&mut drawn, ".org");
    assert_eq!(text(&drawn, HERE), "for the chat");
    assert!(host::words(&mut drawn).contains("lamps.org"));
}

/// Narrower, wider and narrower again, while the user types on the display and the chat has unsent words.
#[test]
fn a_window_that_changes_its_width_leaves_the_keyboard_on_the_display() {
    let (mut drawn, _) = window(THERE, "/work");
    click(&mut drawn, &in_text_box(HERE));
    write(&mut drawn, "half a word");
    let canvas = json!({"revision": 9, "next": 2, "sides": [], "front": 0, "ratio": 0.5});
    event(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    click(&mut drawn, "display-address");
    write(&mut drawn, "lamps");
    for (width, words) in [(700.0, ".org"), (1400.0, "/red"), (700.0, "/lamp")] {
        drawn.set_viewport((width, 900.0), 1.0);
        frame(&mut drawn);
        frame(&mut drawn);
        write(&mut drawn, words);
    }
    assert!(host::words(&mut drawn).contains("lamps.org/red/lamp"));
    assert_eq!(text(&drawn, HERE), "half a word");
}

/// Whatever comes when: a request stands in one chat, no click counts too soon, and keys go only to the chat that the user
/// is in. `RUNS` says how often, and `FROM` with which seed it begins.
#[test]
fn two_chats_hold_whatever_comes_when() {
    let number = |name: &str, or: u64| std::env::var(name).map_or(or, |it| it.parse().expect("a number"));
    let first = number("FROM", 1);
    // In the tenth, letters for a thread without a text box went into the message of its conversation.
    // In the 90th, whoever clicked on a request goes back to the chat where they wrote.
    for seed in (first..first + number("RUNS", 2)).chain([10, 90]) {
        Trial::new(seed).run();
    }
}

const ALL: [&str; 3] = [HERE, THERE, THREAD];

struct Trial {
    seed: u64,
    dice: u64,
    drawn: Runtime<App>,
    asked: Asked,
    revision: u64,
    /// The sessions with a request that nobody answered.
    waits: Vec<&'static str>,
    /// The chat that the user clicked into last, for as long as it is on screen.
    user: Option<&'static str>,
    /// Each card on screen by its chat and whoever asks, and whether it could be read for long enough.
    cards: HashMap<(&'static str, &'static str), bool>,
    log: Vec<String>,
}

impl Drop for Trial {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("seed {}\n{}", self.seed, self.log[self.log.len().saturating_sub(25)..].join("\n"));
        }
    }
}

impl Trial {
    fn new(seed: u64) -> Trial {
        let (mut drawn, asked) = window(THREAD, "/work");
        for id in ALL {
            event(&mut drawn, id, "session.execution.started", json!({}));
        }
        let dice = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let (waits, cards, log) = (Vec::new(), HashMap::new(), Vec::new());
        Trial { seed, dice, drawn, asked, revision: 10, waits, user: None, cards, log }
    }

    fn below(&mut self, most: usize) -> usize {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 7;
        self.dice ^= self.dice << 17;
        usize::try_from(self.dice % most as u64).unwrap()
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    fn texts(&self) -> [String; 3] {
        ALL.map(|id| self.drawn.state.text_box.state.draft(id).map(|draft| draft.edit.text.clone()).unwrap_or_default())
    }

    /// The path of the button that allows what `who` asks, in `chat`.
    fn button(&self, chat: &str, who: &str) -> Option<String> {
        if !self.drawn.state.chats().iter().any(|one| one == chat) {
            return None;
        }
        let (foot, once) = (format!("{}/", crate::view::foot_key(chat)), format!("once-per_{who}"));
        self.drawn.elements().into_iter().map(|one| one.path).find(|path| path.contains(&foot) && path.ends_with(&once))
    }

    fn frame(&mut self, seconds: f64) {
        let now = self.drawn.state.frame.0 + seconds;
        self.drawn.update(|s, tx| _ = s.poll(now, tx));
        self.drawn.frame(seconds);
        for chat in ALL {
            for who in ALL {
                if self.button(chat, who).is_some() {
                    self.cards.entry((chat, who)).or_insert(false);
                } else {
                    self.cards.remove(&(chat, who));
                }
            }
        }
        let chats = self.drawn.state.chats();
        self.user = self.user.filter(|user| chats.iter().any(|chat| chat == user));
    }

    fn run(&mut self) {
        for step in 0..70 {
            let before = self.texts();
            let typed = self.step(step);
            for _ in 0..=self.below(9) {
                let seconds = self.one(&[0.05, 0.1, 0.3]);
                self.frame(seconds);
            }
            // One that has only just appeared is measured first, and until then, for a moment, a request can stand in both.
            (0..10).for_each(|_| self.frame(0.05));
            if self.below(3) == 0 {
                self.log.push("   half a second passes".into());
                self.drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
                self.cards.values_mut().for_each(|old| *old = true);
            }
            self.check(&before, typed);
        }
    }

    /// Does something. Returns whether that was typing.
    fn step(&mut self, step: usize) -> bool {
        self.asked.take(&self.drawn.state.agents);
        let main = self.drawn.state.here().to_owned();
        match self.below(17) {
            16 => {
                let line = format!("thread-waits-{main}-{THREAD}");
                if self.drawn.find(&line).is_some() {
                    self.log.push(format!("{step}: opens or closes the line of the thread"));
                    host::click(&mut self.drawn, &line);
                    self.user = Some(ALL.into_iter().find(|id| *id == main).unwrap());
                }
            }
            0..=2 => {
                let chat = self.one(&[Some(THERE), Some(THREAD), Some(THREAD), Some(HERE), None]);
                self.log.push(format!("{step}: the display of {main} shows {chat:?}"));
                self.revision += 1;
                let item =
                    |chat| json!({"id": "1", "item": {"kind": "chat", "session": chat}, "by": "user", "shown": 1});
                let side = |chat| json!({"open": "1", "tabs": [item(chat)]});
                let sides: Vec<Value> = chat.into_iter().map(side).collect();
                let canvas = json!({"revision": self.revision, "next": 2, "sides": sides, "front": 0, "ratio": 0.5});
                let data = json!({"session": main, "canvas": canvas, "sessionID": main});
                self.drawn.state.agents.hear_event("rpc.command-center.canvas.changed", &data);
            }
            3 => {
                let sizes = [(1400.0, 900.0), (700.0, 700.0), (1400.0, 280.0), (1400.0, 420.0), (1100.0, 600.0)];
                let size = self.one(&sizes);
                self.log.push(format!("{step}: the window is {size:?}"));
                self.drawn.set_viewport(size, 1.0);
            }
            4 => {
                self.log.push(format!("{step}: chat and display change places"));
                self.drawn.state.projects.canvas_first ^= true;
            }
            5 => {
                let page = if self.drawn.state.page == Page::Talk { Page::Start } else { Page::Talk };
                self.log.push(format!("{step}: {page:?}"));
                self.drawn.state.page = page;
            }
            6 | 7 => {
                let who = self.one(&[HERE, THERE, THREAD, THREAD]);
                if self.waits.contains(&who) {
                    self.answered(step, who);
                } else {
                    self.log.push(format!("{step}: {who} asks"));
                    self.waits.push(who);
                    let mut request = approval(who);
                    request["sessionID"] = who.into();
                    self.drawn.state.agents.hear_event("permission.asked", &request);
                }
            }
            8 => {
                let to = self.one(&ALL);
                self.log.push(format!("{step}: the main chat is {to}"));
                self.drawn.update(|s, tx| {
                    s.page = Page::Talk;
                    s.open(to, tx);
                });
                self.user = Some(to);
            }
            9 | 10 => {
                let to = self.one(&ALL);
                if self.drawn.find(&in_text_box(to)).is_some() {
                    self.log.push(format!("{step}: a click into the text box of {to}"));
                    host::click(&mut self.drawn, &in_text_box(to));
                    self.user = Some(to);
                }
            }
            11 | 12 => {
                self.log.push(format!("{step}: types, in {:?}", self.user));
                let key = KeyEvent { key: Key::Text(format!("w{step} ")), mods: Mods::default() };
                self.drawn.key(key.clone());
                self.drawn.key_up(key);
                return true;
            }
            13 | 14 => self.allow(step),
            _ => self.escape(step),
        }
        false
    }

    fn answered(&mut self, step: usize, who: &'static str) {
        self.log.push(format!("{step}: {who} has its answer"));
        self.waits.retain(|one| *one != who);
        let data = json!({"requestID": format!("per_{who}"), "sessionID": who});
        self.drawn.state.agents.hear_event("permission.replied", &data);
        // Whoever clicked on it goes back to where they wrote before, which can be the other chat.
        if self.user.is_some_and(|user| !self.drawn.state.writes_in(user)) {
            self.user = None;
        }
    }

    fn allow(&mut self, step: usize) {
        let cards: Vec<_> = ALL.into_iter().flat_map(|chat| ALL.map(|who| (chat, who))).collect();
        let cards: Vec<_> = cards.into_iter().filter(|card| self.cards.contains_key(card)).collect();
        if cards.is_empty() {
            return;
        }
        let (chat, who) = self.one(&cards);
        let Some(path) = self.button(chat, who) else { return };
        let old = self.cards[&(chat, who)];
        self.log.push(format!("{step}: allows {who} in {chat}, there for long: {old}"));
        let request = format!("per_{who}");
        let was = self.drawn.state.store.answering(&request);
        let [x, y, width, height] = self.drawn.elements().into_iter().find(|one| one.path == path).unwrap().rect;
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        // In a very low window the text box can stand where a button of the card above it would be, if one scrolled there.
        let text_box = format!("writing-{chat}");
        let covers =
            |[left, top, wide, high]: [f32; 4]| (left..left + wide).contains(&x) && (top..top + high).contains(&y);
        if self.drawn.elements().into_iter().any(|one| one.path.ends_with(&text_box) && covers(one.rect)) {
            return;
        }
        self.drawn.pointer_move(x, y);
        self.drawn.pointer_down(x, y);
        self.drawn.pointer_up(x, y);
        self.user = Some(chat);
        self.frame(0.0);
        let answer = format!("answer {who}");
        let answers = self.asked.take(&self.drawn.state.agents).iter().filter(|asked| **asked == answer).count();
        assert!(answers <= 1, "it is answered twice");
        assert!(answers == 0 || !was, "it was answered before");
        assert!(answers == 0 || old, "nobody could read it yet");
        if answers == 1 && self.below(2) == 0 {
            self.answered(step, who);
        }
    }

    fn escape(&mut self, step: usize) {
        self.log.push(format!("{step}: Escape, in {:?}", self.user));
        let key = KeyEvent { key: Key::Escape, mods: Mods::default() };
        self.drawn.key(key.clone());
        self.drawn.key_up(key);
        self.frame(0.02);
        let stops: Vec<String> = self.asked.take(&self.drawn.state.agents);
        let stops: Vec<&str> =
            stops.iter().filter_map(|asked| asked.strip_prefix("stop ")?.split(' ').next()).collect();
        // A click on a card that was just going leaves the keyboard nowhere. Then it is the main chat's.
        let main = self.drawn.state.here();
        assert!(stops.iter().all(|stops| self.user == Some(*stops) || *stops == main), "{stops:?} stop");
    }

    fn check(&self, before: &[String; 3], typed: bool) {
        let (s, chats) = (&self.drawn.state, self.drawn.state.chats());
        for (id, (before, after)) in ALL.into_iter().zip(before.iter().zip(self.texts())) {
            let focused = s.text_box.state.draft(id).is_some_and(|draft| draft.edit.focused);
            let shown = chats.iter().any(|chat| chat == id);
            // The main chat of a narrow window keeps the keyboard while the display is shown.
            assert!(!focused || shown || id == s.here(), "{id} isn't on screen and has the keyboard");
            assert!(*before == after || typed, "the text of {id} changed by itself");
            assert!(*before == after || self.user.is_none_or(|user| user == id), "typed in {id}");
        }
        for who in &self.waits {
            let stands: Vec<&str> = ALL.into_iter().filter(|chat| self.cards.contains_key(&(*chat, *who))).collect();
            // In a very low window it stands in both on purpose.
            assert!(stands.len() <= 1 || self.drawn.viewport().1 < 600.0, "{who} asks in {stands:?}");
        }
    }
}

/// The window as it really runs: `frame` polls, then takes in the keys, then draws. And with the keys that no field takes.
fn as_it_runs(beside: &str) -> Runtime<App> {
    let mut drawn = window(beside, "/work").0;
    drawn.on_key = Some(crate::on_key);
    drawn.poll = Some(App::poll);
    frames(&mut drawn);
    drawn
}

fn frames(drawn: &mut Runtime<App>) {
    (0..20).for_each(|_| _ = drawn.frame(1.0 / 60.0));
}

/// The server says it, and nothing is drawn yet.
fn says(drawn: &mut Runtime<App>, session: &str, ty: &str, mut data: Value) {
    data["sessionID"] = session.into();
    drawn.state.agents.hear_event(ty, &data);
}

fn hears(drawn: &mut Runtime<App>, session: &str, ty: &str, data: Value) {
    says(drawn, session, ty, data);
    frames(drawn);
}

fn types(drawn: &mut Runtime<App>, words: &str) {
    drawn.key(KeyEvent { key: Key::Text(words.into()), mods: Mods::NONE });
    drawn.key_up(KeyEvent { key: Key::Text(words.into()), mods: Mods::NONE });
    frames(drawn);
}

fn clicks(drawn: &mut Runtime<App>, key: &str) {
    opened_for(drawn, key);
    host::click(drawn, key);
    frames(drawn);
}

fn replied(drawn: &mut Runtime<App>, session: &str) {
    hears(drawn, session, "permission.replied", json!({"requestID": format!("per_{session}")}));
}

/// A question that can be answered in one's own words, in the field `own-frm_1-k`.
fn question() -> Value {
    let field = json!({"key": "k", "type": "string", "title": "Place", "description": "Where?",
        "options": [{"value": "top", "label": "Top", "description": ""}], "custom": true});
    json!({"id": "frm_1", "fields": [field]})
}

/// They wrote in the main chat before, and write on the card in the other one now.
#[test]
fn whoever_writes_on_a_card_goes_on_in_its_chat() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "one");
    hears(&mut drawn, THERE, "permission.asked", approval(THERE));
    clicks(&mut drawn, &format!("request-per_{THERE}"));
    types(&mut drawn, "Hel");
    replied(&mut drawn, THERE);
    types(&mut drawn, "lo");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("one".into(), "Hello".into()));
}

/// The answer field of a question is a place where one types, although it stands on a card.
#[test]
fn whoever_answers_goes_on_in_the_answer_that_they_wrote() {
    let mut drawn = as_it_runs(THERE);
    hears(&mut drawn, THERE, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "on the ");
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    clicks(&mut drawn, &format!("once-per_{HERE}"));
    drawn.update(|s, _| s.store.apply(types::Update::Answered(format!("per_{HERE}"))));
    frames(&mut drawn);
    types(&mut drawn, "roof");
    assert_eq!(text(&drawn, HERE), "");
    let tree = drawn.accessibility_tree();
    assert!(tree.nodes.iter().any(|(_, node)| node.value() == Some("on the roof")));
}

/// The place that they typed in is gone, and a line above the text box has a button.
#[test]
fn the_keyboard_goes_to_the_text_box_and_not_to_the_button_above_it() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(THERE));
    types(&mut drawn, "x");
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    drawn.update(|s, _| s.problem = Some("Something else is wrong.".into()));
    frames(&mut drawn);
    clicks(&mut drawn, &format!("request-per_{HERE}"));
    hears(&mut drawn, THERE, "session.deleted", json!({}));
    types(&mut drawn, "Hel");
    replied(&mut drawn, HERE);
    ["lo", " "].into_iter().for_each(|words| types(&mut drawn, words));
    assert_eq!((text(&drawn, HERE), drawn.state.problem.is_some()), ("Hello ".into(), true));
}

/// An agent shows another tab in front of the chat that somebody types in.
#[test]
fn no_button_gets_the_keyboard_when_an_agent_shows_another_tab() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(THERE));
    types(&mut drawn, "Hel");
    let tab = |id: &str, session: &str| json!({"id": id, "item": {"kind": "chat", "session": session}, "by": "agent", "shown": 2});
    let sides = json!([{"open": "2", "tabs": [tab("1", THERE), tab("2", THREAD)]}]);
    let canvas = json!({"revision": 2, "next": 3, "front": 0, "ratio": 0.5, "sides": sides});
    hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    let on = drawn.elements().into_iter().find(|element| element.focused && !element.exiting);
    assert!(on.as_ref().is_none_or(|on| on.role != "button"), "{:?}", on.map(|on| on.path));
}

/// What has the keyboard: its key and what it is.
fn has_keyboard(drawn: &Runtime<App>) -> Option<(String, String)> {
    let on = drawn.elements().into_iter().find(|element| element.focused && !element.exiting)?;
    Some((on.path.to_string(), on.role.to_string()))
}

fn goes_to(drawn: &mut Runtime<App>, button: &str) {
    let button = button.to_owned();
    drawn.update(move |_, tx| tx.focus(button, true));
    frames(drawn);
}

/// Whoever closes something with a key goes on in the text box with the next letter. Until then nothing has the keyboard.
#[test]
fn whoever_closes_something_with_a_key_goes_on_in_the_text_box() {
    let mut drawn = as_it_runs(THERE);
    drawn.update(|s, _| s.problem = Some("Something is wrong.".into()));
    frames(&mut drawn);
    goes_to(&mut drawn, "close-problem");
    drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
    drawn.key_up(KeyEvent { key: Key::Enter, mods: Mods::NONE });
    frames(&mut drawn);
    assert_eq!((&drawn.state.problem, has_keyboard(&drawn)), (&None, None));
    [" ", "here", " and on"].into_iter().for_each(|words| types(&mut drawn, words));
    assert_eq!(text(&drawn, HERE), "here and on");
}

/// Another line above it, such as that the server is away, doesn't take the keyboard from its button.
#[test]
fn whoever_is_on_the_button_of_a_message_stays_there_when_another_comes_above_it() {
    let mut drawn = as_it_runs(THERE);
    drawn.update(|s, _| s.problem = Some("Something is wrong.".into()));
    frames(&mut drawn);
    drawn.update(|s, _| (s.store.offline, s.store.trouble) = (None, Vec::new()));
    goes_to(&mut drawn, "close-problem");
    drawn.update(|s, _| s.store.trouble = vec!["The server is slow.".into()]);
    frames(&mut drawn);
    assert!(has_keyboard(&drawn).is_some_and(|(path, _)| path.ends_with("close-problem")));
}

/// They let go of the keyboard, and it stays so. No key presses anything then.
#[test]
fn a_click_on_nothing_leaves_the_keyboard_nowhere() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    let (x, y) = drawn.find("search").unwrap();
    drawn.pointer_down(x - 200.0, y);
    drawn.pointer_up(x - 200.0, y);
    frames(&mut drawn);
    assert_eq!(has_keyboard(&drawn), None);
    [" ", "a"].into_iter().for_each(|words| types(&mut drawn, words));
    assert_eq!((has_keyboard(&drawn), text(&drawn, HERE)), (None, String::new()));
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    types(&mut drawn, "b");
    assert_eq!(text(&drawn, HERE), "b");
}

/// No letter is lost between the frame in which the card goes and the next.
#[test]
fn whoever_types_on_without_a_break_loses_nothing() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    says(&mut drawn, HERE, "permission.asked", approval(HERE));
    let letter = |drawn: &mut Runtime<App>, letter: char| {
        drawn.key(KeyEvent { key: Key::Text(letter.into()), mods: Mods::NONE });
        drawn.frame(1.0 / 60.0);
    };
    "abcdef".chars().for_each(|one| letter(&mut drawn, one));
    says(&mut drawn, HERE, "permission.replied", json!({"requestID": format!("per_{HERE}")}));
    "ghijkl".chars().for_each(|one| letter(&mut drawn, one));
    assert_eq!(text(&drawn, HERE), "abcdefghijkl");
}

/// Whatever comes, goes or is answered, the keyboard never comes to something that a key presses, unless the person went
/// there: it stays where they were, or it is where one types or reads, on a card, or nowhere.
#[test]
fn the_keyboard_never_comes_to_a_button_by_itself() {
    for seed in 0..10_u64 {
        let mut drawn = as_it_runs(THERE);
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut dice = |sides: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % sides
        };
        let (mut asked, mut revision, mut did, mut pages) = (0, 2, Vec::new(), String::new());
        for _ in 0..40 {
            let waits: Vec<String> = drawn.state.store.requests().iter().map(|request| request.id.clone()).collect();
            let step = dice(17);
            did.push(step);
            let before = has_keyboard(&drawn);
            // What the person does with a button.
            let mut went = false;
            let mut on = |drawn: &mut Runtime<App>, key: &str| {
                if drawn.find(key).is_some() {
                    went = true;
                    clicks(drawn, key);
                }
            };
            match step {
                0 => on(&mut drawn, &in_text_box(HERE)),
                1 => on(&mut drawn, &in_text_box(THERE)),
                2 => on(&mut drawn, "display-address"),
                3 => on(&mut drawn, &pages),
                4 => on(&mut drawn, "close-problem"),
                5 => {
                    let button = ["swap", "search", "open-changes", "show-display", "show-chat"][dice(5) as usize];
                    went = drawn.find(button).is_some();
                    goes_to(&mut drawn, button);
                }
                6 => {
                    revision += 1;
                    let item = json!({"id": "1", "item": {"kind": "chat", "session": THERE}, "by": "user", "shown": 1});
                    let chat = json!([{"open": "1", "tabs": [item]}]);
                    canvas(&mut drawn, revision, if dice(2) == 0 { chat } else { json!([]) });
                }
                7 => {
                    revision += 1;
                    pages = show_pdf(&mut drawn, revision);
                }
                8 => drawn.set_viewport(([700.0, 1000.0, 1400.0][dice(3) as usize], 900.0), 1.0),
                9 | 10 if !waits.is_empty() => {
                    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
                    if let Some(id) = waits.iter().find(|id| drawn.find(&format!("once-{id}")).is_some()) {
                        clicks(&mut drawn, &format!("once-{id}"));
                        taken(&mut drawn, id);
                    }
                }
                11 if !waits.is_empty() => taken(&mut drawn, &waits[dice(waits.len() as u64) as usize]),
                12 => drawn.state.problem = (dice(3) > 0).then(|| "Something is wrong.".into()),
                13 => {
                    let key = if dice(2) == 0 { Key::Command('k') } else { Key::Escape };
                    let mods = Mods { ctrl: key != Key::Escape, ..Mods::NONE };
                    drawn.key(KeyEvent { key, mods });
                }
                14 if dice(6) == 0 => says(&mut drawn, THERE, "session.deleted", json!({})),
                _ => {
                    asked += 1;
                    let session = if dice(2) == 0 { HERE } else { THERE };
                    let data = json!({"id": format!("per_{asked}"), "action": "shell", "resources": ["ls"]});
                    says(&mut drawn, session, "permission.asked", data);
                }
            }
            frames(&mut drawn);
            let now = has_keyboard(&drawn);
            let pressed =
                now.as_ref().is_some_and(|(_, role)| ["button", "tab", "link", "separator"].contains(&&**role));
            assert!(went || now == before || !pressed, "seed {seed}, {did:?}: {now:?}, after {before:?}");
        }
    }
}

/// Where there is no text box, nothing has the keyboard then. Tab goes on from there, and not from the top.
#[test]
fn on_a_page_without_a_chat_tab_goes_on_where_something_went() {
    let mut drawn = as_it_runs(THERE);
    drawn.update(|s, tx| s.open_start(tx));
    drawn.update(|s, _| s.problem = Some("Something is wrong.".into()));
    frames(&mut drawn);
    let stops = |drawn: &mut Runtime<App>, back: bool| {
        drawn.key(KeyEvent { key: Key::Tab, mods: Mods { shift: back, ..Mods::NONE } });
        frames(drawn);
        has_keyboard(drawn).expect("Tab goes to something").0
    };
    goes_to(&mut drawn, "close-problem");
    let before = stops(&mut drawn, true);
    let on = stops(&mut drawn, false);
    assert!(on.ends_with("close-problem"), "{on}");
    drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
    drawn.key_up(KeyEvent { key: Key::Enter, mods: Mods::NONE });
    frames(&mut drawn);
    assert_eq!((has_keyboard(&drawn), drawn.state.problem.take()), (None, None));
    assert_eq!(stops(&mut drawn, true), before);
}

/// What had the keyboard in a dialog goes. No key reaches what lies under the dialog, and Tab stays in it.
#[test]
fn the_keyboard_never_leaves_a_dialog() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    let item = types::Item::File { path: "docs/gone.rs".into(), lines: None };
    drawn.update(|s, tx| super::show(s, item, host::Beside::Over, tx));
    frames(&mut drawn);
    let within = |drawn: &Runtime<App>| has_keyboard(drawn).is_none_or(|(path, _)| path.contains("over"));
    assert!(drawn.state.display.state.has_dialog() && within(&drawn), "{:?}", has_keyboard(&drawn));
    // Its content comes, and a request behind it.
    let file = types::Attachment { data: Some("b25lCg==".into()), ..Default::default() };
    drawn.update(|s, tx| {
        for ticket in (1..400).map(types::Ticket) {
            hear(s, &types::Update::File { ticket, file: file.clone(), version: "1".into() }, tx);
        }
    });
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    for _ in 0..12 {
        types(&mut drawn, "a");
        assert!(within(&drawn), "{:?}", has_keyboard(&drawn));
        drawn.key(KeyEvent { key: Key::Tab, mods: Mods::NONE });
        frames(&mut drawn);
        assert!(within(&drawn), "{:?}", has_keyboard(&drawn));
    }
    assert_eq!(text(&drawn, HERE), "");
}

/// Agents hear that somebody is in a chat on the display, also on the card in it, and not when it is in the main one.
#[test]
fn agents_hear_in_which_tab_somebody_is() {
    let (mut drawn, asked) = window(THERE, "/work");
    let told = |drawn: &mut Runtime<App>| {
        let asked = asked.take(&drawn.state.agents).into_iter().filter(|asked| asked.contains(" typing "));
        asked.map(|asked| (asked.contains("\"tab\":\"1\""), asked.contains("\"until\":0"))).collect::<Vec<_>>()
    };
    click(&mut drawn, &in_text_box(HERE));
    write(&mut drawn, "one");
    assert_eq!(told(&mut drawn), []);
    click(&mut drawn, &in_text_box(THERE));
    assert_eq!(told(&mut drawn), [(true, false)]);
    write(&mut drawn, "Hello");
    press(&mut drawn, Key::Enter);
    event(&mut drawn, THERE, "permission.asked", approval(THERE));
    write(&mut drawn, "And");
    assert_eq!(told(&mut drawn), [], "they are still there");
    event(&mut drawn, THERE, "permission.replied", json!({"requestID": format!("per_{THERE}")}));
    press(&mut drawn, Key::Enter);
    click(&mut drawn, &in_text_box(HERE));
    assert_eq!(told(&mut drawn), [(true, true)], "all is sent, and they left");
}

/// The conversation was deleted while the window had room for the display only.
#[test]
fn a_wider_window_leaves_the_keyboard_on_the_display() {
    let mut drawn = as_it_runs(THERE);
    drawn.set_viewport((700.0, 800.0), 1.0);
    frames(&mut drawn);
    drawn.update(|s, _| s.projects.canvas_first = true);
    frames(&mut drawn);
    let canvas = json!({"revision": 5, "next": 3, "front": 0, "ratio": 0.5, "sides": []});
    hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    hears(&mut drawn, HERE, "session.deleted", json!({}));
    let new = drawn.state.here().to_owned();
    hears(&mut drawn, &new, "rpc.command-center.canvas.changed", json!({"session": new, "canvas": canvas}));
    drawn.update(|s, _| s.projects.canvas_first = false);
    frames(&mut drawn);
    clicks(&mut drawn, "show-display");
    clicks(&mut drawn, "display-address");
    types(&mut drawn, "har");
    drawn.set_viewport((1400.0, 900.0), 1.0);
    frames(&mut drawn);
    types(&mut drawn, "bor");
    assert_eq!(text(&drawn, &new), "");
    let tree = drawn.accessibility_tree();
    assert!(tree.nodes.iter().any(|(_, node)| node.value() == Some("harbor")));
}

/// The thread goes on, so its text box goes, right after a letter was typed there.
#[test]
fn the_last_letter_is_not_lost_when_the_text_box_of_a_thread_goes() {
    use types::tracker::{Author, Content, Project, ProjectState, Task, Update, sample};
    let mut drawn = as_it_runs(THREAD);
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
        "place": {"folder": "/work"}, "check": "", "state": "needs_user", "session": THREAD, "position": 1.0}))
    .unwrap();
    let project = sample("project_work", Author::User, 1, Content::Project(is));
    let task = sample("task_lamp", Author::User, 1, Content::Task(Box::new(task)));
    drawn.state.store.records.apply(Update::All(vec![project, task]));
    frames(&mut drawn);
    clicks(&mut drawn, &in_text_box(THREAD));
    types(&mut drawn, "Re");
    drawn.key(KeyEvent { key: Key::Text("d".into()), mods: Mods::NONE });
    hears(&mut drawn, THREAD, "session.execution.started", json!({}));
    assert_eq!(text(&drawn, THREAD), "Red");
}

/// An agent shows the thread that asked, so its question goes there while somebody writes the answer.
#[test]
fn an_answer_goes_on_when_its_question_moves_to_the_display() {
    let mut drawn = as_it_runs(THERE);
    hears(&mut drawn, THREAD, "form.created", question());
    clicks(&mut drawn, &line());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "on the ");
    show_chat(&mut drawn, THREAD);
    frames(&mut drawn);
    types(&mut drawn, "roof");
    assert_eq!(text(&drawn, HERE), "");
}

/// The same with a permission, while somebody writes their message over its card.
#[test]
fn no_letter_is_lost_when_a_card_moves_to_the_display() {
    let mut drawn = as_it_runs(THERE);
    hears(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    types(&mut drawn, "a");
    let tab = json!({"id": "1", "item": {"kind": "chat", "session": THREAD}, "by": "agent", "shown": 3});
    let sides = json!([{"open": "1", "tabs": [tab]}]);
    let canvas = json!({"revision": 3, "next": 2, "sides": sides, "front": 0, "ratio": 0.5});
    says(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    for letter in ["b", "c", "d", "e"] {
        drawn.key(KeyEvent { key: Key::Text(letter.into()), mods: Mods::NONE });
        drawn.frame(1.0 / 60.0);
    }
    frames(&mut drawn);
    assert_eq!(text(&drawn, HERE), "abcde");
}

/// The question goes back and forth between the chats while somebody writes the answer, a letter in each frame.
#[test]
fn no_letter_of_an_answer_is_lost_while_its_question_moves() {
    let mut drawn = as_it_runs(THERE);
    hears(&mut drawn, THREAD, "form.created", question());
    clicks(&mut drawn, &line());
    clicks(&mut drawn, "own-frm_1-k");
    let mut written = String::new();
    for (revision, letter) in (0..200).zip(('a'..='z').cycle()) {
        if revision % 7 == 3 {
            let tab = json!({"id": "1", "item": {"kind": "chat", "session": THREAD}, "by": "agent", "shown": 1});
            let sides = if revision % 2 == 0 { json!([{"open": "1", "tabs": [tab]}]) } else { json!([]) };
            let canvas = json!({"revision": 10 + revision, "next": 2, "sides": sides, "front": 0, "ratio": 0.5});
            let data = json!({"session": HERE, "canvas": canvas});
            says(&mut drawn, HERE, "rpc.command-center.canvas.changed", data);
        }
        drawn.key(KeyEvent { key: Key::Text(letter.into()), mods: Mods::NONE });
        drawn.frame(1.0 / 60.0);
        written.push(letter);
    }
    frames(&mut drawn);
    let tree = drawn.accessibility_tree();
    assert!(tree.nodes.iter().any(|(_, node)| node.value() == Some(&*written)));
    assert_eq!(text(&drawn, HERE), "");
}

/// The button that leads to new tabs out of sight takes no keyboard from whoever is writing.
#[test]
fn a_look_at_what_waits_out_of_sight_leaves_the_keyboard_in_the_chat() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(THERE));
    types(&mut drawn, "Hel");
    let chat = json!({"id": "1", "item": {"kind": "chat", "session": THERE}, "by": "user", "shown": 1});
    let file = |at: u32| json!({"kind": "file", "path": format!("src/a-long-name-{at}.rs")});
    let tabs = (2..12).map(|at| json!({"id": at.to_string(), "item": file(at), "by": "agent", "shown": 2}));
    let tabs: Vec<Value> = [chat].into_iter().chain(tabs).collect();
    let sides = json!([{"open": "1", "tabs": tabs}]);
    let canvas = json!({"revision": 2, "next": 20, "front": 0, "ratio": 0.5, "sides": sides});
    hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    clicks(&mut drawn, "beyond-0");
    types(&mut drawn, "lo");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), (String::new(), "Hello".into()));
}

/// They write their message over a card, and answer the request of the other chat in between.
#[test]
fn whoever_wrote_on_a_card_goes_back_to_it() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    types(&mut drawn, "Hel");
    hears(&mut drawn, THERE, "permission.asked", approval(THERE));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    clicks(&mut drawn, &format!("once-per_{THERE}"));
    drawn.update(|s, _| s.store.apply(types::Update::Answered(format!("per_{THERE}"))));
    frames(&mut drawn);
    types(&mut drawn, "lo");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("Hello".into(), String::new()));
}

/// An empty display has no tab, so nothing tells the agents that somebody types there.
#[test]
fn an_address_is_not_covered_while_somebody_types_it() {
    // They clicked into it at least.
    for begins in [None, Some("har")] {
        let mut drawn = as_it_runs(THERE);
        let shows = |drawn: &mut Runtime<App>, revision: u64, sides: Value| {
            let canvas = json!({"revision": revision, "next": 9, "front": 0, "ratio": 0.5, "sides": sides});
            hears(drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
        };
        shows(&mut drawn, 9, json!([]));
        clicks(&mut drawn, "display-address");
        begins.into_iter().for_each(|words| types(&mut drawn, words));
        let tab = json!({"id": "2", "item": {"kind": "file", "path": "notes.md"}, "by": "agent", "shown": 2});
        shows(&mut drawn, 10, json!([{"open": "2", "tabs": [tab]}]));
        types(&mut drawn, "bor");
        assert_eq!(text(&drawn, HERE), "");
    }
}

/// A thread that is open and has a text box: what was written for its question stays with it, and so do the next words.
#[test]
fn an_answer_that_nobody_needs_stays_in_the_thread_where_it_was_written() {
    use types::tracker::{Author, Content, Project, ProjectState, Task, Update, sample};
    let mut drawn = as_it_runs(THERE);
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
        "place": {"folder": "/work"}, "check": "", "state": "needs_user", "session": THREAD, "position": 1.0}))
    .unwrap();
    let project = sample("project_work", Author::User, 1, Content::Project(is));
    let task = sample("task_lamp", Author::User, 1, Content::Task(Box::new(task)));
    drawn.state.store.records.apply(Update::All(vec![project, task]));
    drawn.update(|s, tx| s.open(THREAD, tx));
    frames(&mut drawn);
    assert!(drawn.state.writes_in(THREAD));
    hears(&mut drawn, THREAD, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "on the ");
    hears(&mut drawn, THREAD, "form.replied", json!({"id": "frm_1", "answer": {}}));
    types(&mut drawn, "roof");
    let drafts = drawn.state.text_box.state.drafts();
    let written: Vec<_> =
        drafts.map(|draft| (&*draft.session, &*draft.edit.text)).filter(|(_, it)| !it.is_empty()).collect();
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(written[0].0, THREAD);
}

/// An agent covers the chat that somebody types in, before it can know that. The next letters go into the main message, and an
/// Enter right after them sends that nowhere.
#[test]
fn enter_sends_nothing_right_after_the_keyboard_moved_by_itself() {
    let covered = || {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(THERE));
        types(&mut drawn, "Hel");
        let tab = |id: &str, session: &str| json!({"id": id, "item": {"kind": "chat", "session": session}, "by": "agent", "shown": 2});
        let sides = json!([{"open": "2", "tabs": [tab("1", THERE), tab("2", THREAD)]}]);
        let canvas = json!({"revision": 2, "next": 3, "front": 0, "ratio": 0.5, "sides": sides});
        let data = json!({"session": HERE, "canvas": canvas});
        says(&mut drawn, HERE, "rpc.command-center.canvas.changed", data);
        (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        drawn
    };
    let press = |drawn: &mut Runtime<App>, key: Key| {
        drawn.key(KeyEvent { key: key.clone(), mods: Mods::NONE });
        drawn.key_up(KeyEvent { key, mods: Mods::NONE });
        (0..6).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    let letters = |drawn: &mut Runtime<App>| ["l", "o"].into_iter().for_each(|one| press(drawn, Key::Text(one.into())));
    let mut drawn = covered();
    letters(&mut drawn);
    press(&mut drawn, Key::Enter);
    press(&mut drawn, Key::Enter);
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("lo\n\n".into(), "Hel".into()));
    let mut drawn = covered();
    letters(&mut drawn);
    press(&mut drawn, Key::Enter);
    // They stop for a moment, click, or go back a letter: now they know where they are.
    (0..40).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    press(&mut drawn, Key::Enter);
    assert_eq!(text(&drawn, HERE), "", "it is sent");
    for knows in [Key::Left, Key::Home] {
        let mut drawn = covered();
        letters(&mut drawn);
        press(&mut drawn, knows);
        press(&mut drawn, Key::Enter);
        assert_eq!(text(&drawn, HERE), "");
    }
    let mut drawn = covered();
    letters(&mut drawn);
    host::click(&mut drawn, &in_text_box(HERE));
    press(&mut drawn, Key::Enter);
    assert_eq!(text(&drawn, HERE), "");
}

/// What they type after they closed a tab goes nowhere until they click, and then the first Enter sends.
#[test]
fn whoever_closes_what_they_typed_in_sends_with_the_first_enter() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(THERE));
    types(&mut drawn, "Hel");
    host::click(&mut drawn, "close-1");
    let canvas = json!({"revision": 2, "next": 3, "front": 0, "ratio": 0.5, "sides": []});
    hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    types(&mut drawn, "lo");
    assert_eq!(text(&drawn, HERE), "");
    assert!(host::words(&mut drawn).contains(crate::keyboard::NOWHERE));
    clicks(&mut drawn, &in_text_box(HERE));
    drawn.key(KeyEvent { key: Key::Text("Go".into()), mods: Mods::NONE });
    drawn.frame(1.0 / 60.0);
    assert_eq!(text(&drawn, HERE), "Go");
    drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
    drawn.frame(1.0 / 60.0);
    assert_eq!(text(&drawn, HERE), "", "it is sent");
}

/// The chat on the display, in which they type, is deleted in another window.
#[test]
fn whoever_types_on_when_their_chat_is_deleted_loses_nothing() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(THERE));
    types(&mut drawn, "one");
    hears(&mut drawn, THERE, "session.deleted", json!({}));
    types(&mut drawn, "two");
    assert_eq!(text(&drawn, HERE), "two");
}

/// The open conversation and the one that the app would show instead are deleted at the same time, while somebody types on the
/// display. The next letters go into the message of the new one, and an Enter sends it nowhere yet. After an address they go nowhere.
#[test]
fn whoever_types_on_when_all_is_deleted_loses_nothing_and_sends_nothing() {
    for field in ["address", "own", "chat"] {
        let mut drawn = as_it_runs(if field == "chat" { THERE } else { THREAD });
        if field == "chat" {
            clicks(&mut drawn, &in_text_box(THERE));
        } else if field == "own" {
            hears(&mut drawn, THREAD, "form.created", question());
            clicks(&mut drawn, "own-frm_1-k");
        } else {
            clicks(&mut drawn, "display-plus");
            clicks(&mut drawn, "display-address");
        }
        types(&mut drawn, "one");
        says(&mut drawn, if field == "chat" { THREAD } else { THERE }, "session.deleted", json!({}));
        hears(&mut drawn, HERE, "session.deleted", json!({}));
        let new = drawn.state.here().to_owned();
        types(&mut drawn, "two");
        drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
        frames(&mut drawn);
        let written = text(&drawn, &new);
        if field == "address" {
            // It was meant for the display, so no message gets it.
            assert_eq!((&*written, has_keyboard(&drawn)), ("", None));
            clicks(&mut drawn, &in_text_box(&new));
            types(&mut drawn, "three");
            assert_eq!(text(&drawn, &new), "three");
            continue;
        }
        assert!(written.ends_with("two\n"), "{field}: {written:?} in {new}, {:?}", has_keyboard(&drawn));
    }
}

/// The field for an answer goes when somebody else answers. What was written is in the message then, which nobody meant to
/// send.
#[test]
fn enter_sends_nothing_right_after_a_question_was_answered_elsewhere() {
    let mut drawn = as_it_runs(THERE);
    types(&mut drawn, "Half a message");
    hears(&mut drawn, HERE, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "on the ");
    hears(&mut drawn, HERE, "form.replied", json!({"id": "frm_1", "answer": {}}));
    types(&mut drawn, "roof");
    drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
    frames(&mut drawn);
    let written = text(&drawn, HERE);
    assert!(
        written.contains("Half a message") && written.contains("on the") && written.contains("roof"),
        "{written:?}"
    );
}

/// The letter comes in the same frame as the news that the question is over.
#[test]
fn the_last_letter_of_an_answer_is_not_lost_when_its_question_goes() {
    let mut drawn = as_it_runs(THERE);
    hears(&mut drawn, HERE, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "on the roo");
    drawn.key(KeyEvent { key: Key::Text("f".into()), mods: Mods::NONE });
    hears(&mut drawn, HERE, "form.replied", json!({"id": "frm_1", "answer": {}}));
    assert_eq!(text(&drawn, HERE), "on the roof");
}

/// A narrow window shows only the display. What they type in there goes, and there is no other chat in it.
#[test]
fn a_narrow_window_shows_the_chat_when_what_somebody_types_in_goes() {
    for (all, card) in [(false, false), (true, false), (true, true)] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(THERE));
        if card {
            hears(&mut drawn, THERE, "permission.asked", approval(THERE));
        }
        types(&mut drawn, "one");
        drawn.set_viewport((700.0, 800.0), 1.0);
        frames(&mut drawn);
        assert!(drawn.find(&in_text_box(HERE)).is_none());
        if all {
            says(&mut drawn, THREAD, "session.deleted", json!({}));
            hears(&mut drawn, HERE, "session.deleted", json!({}));
        } else {
            let canvas = json!({"revision": 2, "next": 3, "front": 0, "ratio": 0.5, "sides": []});
            let data = json!({"session": HERE, "canvas": canvas});
            hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", data);
        }
        types(&mut drawn, "two");
        let here = drawn.state.here().to_owned();
        assert_eq!(text(&drawn, &here), "two", "all: {all}, card: {card}, {:?}", has_keyboard(&drawn));
    }
}

/// The same when the question is a thread's that has no text box: its words go into the message of the conversation.
#[test]
fn the_last_letter_of_an_answer_goes_with_the_others() {
    for before in [false, true] {
        let mut drawn = as_it_runs(THREAD);
        hears(&mut drawn, THREAD, "form.created", question());
        clicks(&mut drawn, "own-frm_1-k");
        types(&mut drawn, "on the r");
        // Several can come in one frame.
        let letter = |drawn: &mut Runtime<App>| {
            for letter in ["o", "o", "f"] {
                drawn.key(KeyEvent { key: Key::Text(letter.into()), mods: Mods::NONE });
                drawn.key_up(KeyEvent { key: Key::Text(letter.into()), mods: Mods::NONE });
            }
        };
        if before {
            letter(&mut drawn);
        }
        says(&mut drawn, THREAD, "form.replied", json!({"id": "frm_1", "answer": {}}));
        if !before {
            letter(&mut drawn);
        }
        frames(&mut drawn);
        assert_eq!(text(&drawn, HERE), "on the roof", "before: {before}");
        // They don't stop, and nothing has the keyboard there.
        types(&mut drawn, "!");
        assert_eq!(text(&drawn, HERE), "on the roof!");
    }
}

/// Whoever pressed a button that goes, such as one that a question takes the place of, may press Enter once more, or a second
/// time by mistake. That sends no message that they were writing.
#[test]
fn an_enter_after_a_button_that_goes_sends_no_message() {
    let press = |drawn: &mut Runtime<App>, key: Key| {
        drawn.key(KeyEvent { key: key.clone(), mods: Mods::NONE });
        drawn.key_up(KeyEvent { key, mods: Mods::NONE });
        frames(drawn);
    };
    let half = || {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        drawn.update(|s, _| s.problem = Some("Something is wrong.".into()));
        frames(&mut drawn);
        drawn
    };
    let gone = |drawn: &mut Runtime<App>| {
        let canvas = json!({"revision": 2, "next": 3, "front": 0, "ratio": 0.5, "sides": []});
        hears(drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    };
    for step in 0..5 {
        let mut drawn = half();
        match step {
            // With a key, with a click, and with one that takes longer than a frame.
            0 => {
                goes_to(&mut drawn, "close-problem");
                press(&mut drawn, Key::Enter);
            }
            1 => clicks(&mut drawn, "close-problem"),
            2 => {
                let (x, y) = drawn.find("close-problem").unwrap();
                drawn.pointer_down(x, y);
                frames(&mut drawn);
                drawn.pointer_up(x, y);
                frames(&mut drawn);
            }
            // The server answers later that a tab is gone.
            3 => {
                goes_to(&mut drawn, "close-1");
                press(&mut drawn, Key::Enter);
                gone(&mut drawn);
            }
            _ => {
                clicks(&mut drawn, "close-1");
                gone(&mut drawn);
            }
        }
        for key in [Key::Enter, Key::Text(" ".into()), Key::Enter] {
            press(&mut drawn, key);
            frames(&mut drawn);
        }
        assert_eq!(text(&drawn, HERE), "Half a", "step {step}");
        if step == 3 {
            // Whoever went to the button with a key had left the message.
            types(&mut drawn, "x");
            clicks(&mut drawn, &in_text_box(HERE));
        }
        types(&mut drawn, "nd more");
        assert_eq!(text(&drawn, HERE), "Half and more", "step {step}");
        press(&mut drawn, Key::Enter);
        assert_eq!(text(&drawn, HERE), "", "step {step}: they write there again, so it is sent");
    }
}

/// A duel asks once more where the button of the choice was, while a message stands half written in the text box.
#[test]
fn a_choice_in_a_duel_sends_no_message() {
    use types::tracker::{Author, Content, Duel, Project, ProjectState, Task, Update, sample};
    let mut drawn = as_it_runs(THERE);
    let task = |id: &str| {
        let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
            "place": {"folder": "/work"}, "check": "", "state": "done", "position": 1.0}))
        .unwrap();
        sample(id, Author::User, 1, Content::Task(Box::new(task)))
    };
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let duel = Duel {
        project: "project_work".into(),
        task: "task_lamp".into(),
        attempts: vec!["task_a".into(), "task_b".into()],
        kind_of_work: "tests".into(),
        choice: None,
    };
    let project = sample("project_work", Author::User, 1, Content::Project(is));
    let duel = sample("duel_lamp", Author::User, 1, Content::Duel(duel));
    let records = vec![project, task("task_lamp"), task("task_a"), task("task_b"), duel];
    drawn.update(|s, _| s.store.records.apply(Update::All(records)));
    let tab = json!({"id": "1", "item": {"kind": "duel", "duel": "duel_lamp"}, "by": "user", "shown": 2});
    let canvas = json!({"revision": 2, "next": 2, "sides": [{"open": "1", "tabs": [tab]}], "front": 0, "ratio": 0.5});
    hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "Half a");
    // A choice counts only when it could be read.
    (0..3).for_each(|_| frames(&mut drawn));
    goes_to(&mut drawn, "duel-tie");
    // The question has the keyboard on "Back".
    for asks in [true, false] {
        drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
        drawn.key_up(KeyEvent { key: Key::Enter, mods: Mods::NONE });
        frames(&mut drawn);
        assert_eq!(drawn.find("duel-sure").is_some(), asks);
        assert!(drawn.find("duel-tie").is_some() != asks, "nothing was chosen");
    }
    assert_eq!(text(&drawn, HERE), "Half a");
}

/// They answer with a key and press it once more, when the text box has the keyboard again.
#[test]
fn an_enter_again_after_an_answer_sends_no_message() {
    let press = |drawn: &mut Runtime<App>, key: Key| {
        drawn.key(KeyEvent { key: key.clone(), mods: Mods::NONE });
        drawn.key_up(KeyEvent { key, mods: Mods::NONE });
        (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "Half a");
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    goes_to(&mut drawn, &format!("once-per_{HERE}"));
    press(&mut drawn, Key::Enter);
    drawn.update(|s, _| s.store.apply(types::Update::Answered(format!("per_{HERE}"))));
    (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert!(drawn.find(&in_text_box(HERE)).is_some());
    press(&mut drawn, Key::Enter);
    press(&mut drawn, Key::Enter);
    assert_eq!(text(&drawn, HERE), "Half a");
    // Whoever writes on, or waits a moment, sends it.
    press(&mut drawn, Key::Text("!".into()));
    press(&mut drawn, Key::Enter);
    assert_eq!(text(&drawn, HERE), "");
}

/// The thread is the main chat, and its question is answered elsewhere right after a letter was typed.
#[test]
fn the_last_letter_of_an_answer_goes_where_its_words_go() {
    let mut drawn = as_it_runs(THERE);
    drawn.update(|s, tx| s.open(THREAD, tx));
    frames(&mut drawn);
    hears(&mut drawn, THREAD, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "one");
    drawn.key(KeyEvent { key: Key::Text("x".into()), mods: Mods::NONE });
    hears(&mut drawn, THREAD, "form.replied", json!({"id": "frm_1"}));
    let written: String = drawn.state.text_box.state.drafts().map(|draft| draft.unarrived_text()).collect();
    assert_eq!(written, "onex");
}

/// The window has room for the display only, so the new conversation's text box isn't drawn.
#[test]
fn whoever_types_on_the_display_of_a_narrow_window_loses_nothing_when_its_conversation_is_deleted() {
    let mut drawn = as_it_runs(THERE);
    drawn.set_viewport((700.0, 800.0), 1.0);
    frames(&mut drawn);
    clicks(&mut drawn, "show-display");
    clicks(&mut drawn, &in_text_box(THERE));
    types(&mut drawn, "one");
    hears(&mut drawn, HERE, "session.deleted", json!({}));
    types(&mut drawn, "two");
    let written: String = drawn.state.text_box.state.drafts().map(|draft| draft.unarrived_text()).collect();
    assert!(written.contains("two"), "{written:?}");
}

/// A request comes behind the dialog in which they describe a duel. It leaves them the keyboard, and after Escape a key presses
/// nothing: the keyboard is on the card, and never on a button.
#[test]
fn a_request_behind_the_dialog_of_a_duel_leaves_the_keyboard_there() {
    for asks in [HERE, THERE] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        drawn.update(::duel::open_start);
        frames(&mut drawn);
        clicks(&mut drawn, "duel-goal");
        types(&mut drawn, "Paint ");
        hears(&mut drawn, asks, "permission.asked", approval(asks));
        types(&mut drawn, "it");
        let tree = drawn.accessibility_tree();
        assert!(tree.nodes.iter().any(|(_, node)| node.value() == Some("Paint it")), "{asks}");
        drawn.key(KeyEvent { key: Key::Escape, mods: Mods::NONE });
        frames(&mut drawn);
        assert!(::duel::layer(&drawn.state).is_none());
        let keyboard = has_keyboard(&drawn).expect("the card or the text box has it").0;
        let place = if asks == HERE { "/request-per_ses_here" } else { "/prompt/" };
        assert!(keyboard.contains(place) && !keyboard.contains("/once-"), "{asks}: {keyboard}");
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        types(&mut drawn, " ");
        types(&mut drawn, "b");
        assert_eq!(
            (text(&drawn, HERE), text(&drawn, THERE)),
            ("Half a b".into(), String::new()),
            "{asks}: {keyboard:?}"
        );
    }
}

/// Their question goes first, and the keyboard is on the next request. A moment later their conversation goes too, before they
/// notice.
#[test]
fn enter_sends_nothing_when_what_somebody_types_in_goes_twice() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "Half a");
    hears(&mut drawn, HERE, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "one");
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    // 0.35 seconds each.
    let wait = |drawn: &mut Runtime<App>| (0..7).for_each(|_| _ = drawn.frame(0.05));
    says(&mut drawn, HERE, "form.replied", json!({"id": "frm_1"}));
    wait(&mut drawn);
    says(&mut drawn, HERE, "session.deleted", json!({}));
    wait(&mut drawn);
    types(&mut drawn, "x");
    drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
    frames(&mut drawn);
    let here = drawn.state.here().to_owned();
    assert_ne!(here, HERE);
    let written = text(&drawn, &here);
    assert!(written.starts_with("Half a") && written.ends_with("x\n"), "{written:?}");
}

/// The chat on the display was deleted, they click into the main one and go on there, and a request comes.
#[test]
fn whoever_goes_to_the_main_chat_after_theirs_was_deleted_is_there() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(THERE));
    types(&mut drawn, "q");
    hears(&mut drawn, THERE, "session.deleted", json!({}));
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "one");
    assert_eq!(drawn.state.talks_in(), HERE);
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    types(&mut drawn, "two");
    assert!(text(&drawn, HERE).ends_with("onetwo"), "{:?}", text(&drawn, HERE));
}

/// They clicked into an answer on the display once. It went out of sight, and comes back while they write over a card.
#[test]
fn an_answer_that_comes_back_takes_the_keyboard_from_nobody() {
    let shows = |drawn: &mut Runtime<App>, revision: u64, chat: &str| {
        let item = json!({"kind": "chat", "session": chat});
        let tab = json!({"id": "7", "item": item, "by": "agent", "shown": revision});
        let sides = json!([{"open": "7", "tabs": [tab]}]);
        let canvas = json!({"revision": revision, "next": 9, "front": 0, "ratio": 0.5, "sides": sides});
        hears(drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    };
    let mut drawn = as_it_runs(THERE);
    hears(&mut drawn, THERE, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    shows(&mut drawn, 20, THREAD);
    clicks(&mut drawn, &in_text_box(HERE));
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    types(&mut drawn, "one");
    shows(&mut drawn, 21, THERE);
    types(&mut drawn, "two");
    assert_eq!(text(&drawn, HERE), "onetwo");
}

/// The keyboard goes on near a button that is gone, and not at the top of the window.
#[test]
fn tab_after_a_button_that_goes_stays_near_it() {
    for (click, back) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        let tabs = |drawn: &mut Runtime<App>, revision: u64, ids: &[&str]| {
            let tab = |id: &&str| json!({"id": id, "item": {"kind": "file", "path": format!("{id}.md")}, "by": "user", "shown": 1});
            let sides = json!([{"open": ids[0], "tabs": ids.iter().map(tab).collect::<Vec<_>>()}]);
            let canvas = json!({"revision": revision, "next": 9, "front": 0, "ratio": 0.5, "sides": sides});
            hears(drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
        };
        tabs(&mut drawn, 20, &["2", "3"]);
        let button = "close-3";
        if click {
            clicks(&mut drawn, button);
        } else {
            goes_to(&mut drawn, button);
            drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
        }
        tabs(&mut drawn, 21, &["2"]);
        let mods = Mods { shift: back, ..Mods::NONE };
        drawn.key(KeyEvent { key: Key::Tab, mods });
        frames(&mut drawn);
        let keyboard = has_keyboard(&drawn).map(|(path, _)| path).unwrap_or_default();
        assert!(keyboard.contains("/display-column/"), "click: {click}, back: {back}: {keyboard}");
    }
}

/// They were writing an answer on the display, and then a message over the card of the main chat. That is answered elsewhere right
/// after a letter was typed.
#[test]
fn the_last_letter_on_a_card_that_goes_is_in_the_message() {
    let mut drawn = as_it_runs(THERE);
    hears(&mut drawn, THERE, "form.created", question());
    let mut other = question();
    other["id"] = "frm_2".into();
    hears(&mut drawn, HERE, "form.created", other);
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "one");
    clicks(&mut drawn, "send-frm_2");
    assert!(has_keyboard(&drawn).is_some_and(|(path, _)| path.ends_with("request-frm_2")));
    types(&mut drawn, "a");
    drawn.key(KeyEvent { key: Key::Text("b".into()), mods: Mods::NONE });
    hears(&mut drawn, HERE, "form.replied", json!({"id": "frm_2", "answer": {}}));
    assert_eq!(text(&drawn, HERE), "ab");
}

/// They answer an attempt of a duel, or go to an address, with Enter in the field itself. The field goes, and the next Enter
/// doesn't send what stands half written in the text box.
#[test]
fn an_enter_after_a_field_that_goes_sends_no_message() {
    use types::tracker::{Author, Content, Duel, Project, ProjectState, Task, Update, sample};
    let shows = |drawn: &mut Runtime<App>, sides: Value| {
        let canvas = json!({"revision": 9, "next": 9, "sides": sides, "front": 0, "ratio": 0.5});
        hears(drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    };
    for (field, goes) in [("duel-answer-task_a", "task"), ("display-address", "address"), ("own-frm_1-k", "question")] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        let task = |id: &str, state: &str| {
            let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
                "place": {"folder": "/work"}, "check": "", "state": state, "session": THREAD, "position": 1.0}))
            .unwrap();
            sample(id, Author::User, 1, Content::Task(Box::new(task)))
        };
        let records = |state: &str| {
            let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
            let duel = Duel {
                project: "project_work".into(),
                task: "task_lamp".into(),
                attempts: vec!["task_a".into()],
                kind_of_work: "tests".into(),
                choice: None,
            };
            let project = sample("project_work", Author::User, 1, Content::Project(is));
            let duel = sample("duel_lamp", Author::User, 1, Content::Duel(duel));
            Update::All(vec![project, task("task_lamp", "next"), task("task_a", state), duel])
        };
        match goes {
            "task" => {
                drawn.update(|s, _| s.store.records.apply(records("needs_user")));
                let tab = json!({"id": "1", "item": {"kind": "duel", "duel": "duel_lamp"}, "by": "user", "shown": 2});
                shows(&mut drawn, json!([{"open": "1", "tabs": [tab]}]));
            }
            "address" => shows(&mut drawn, json!([])),
            _ => hears(&mut drawn, THERE, "form.created", question()),
        }
        clicks(&mut drawn, field);
        types(&mut drawn, "red");
        let enter = |drawn: &mut Runtime<App>| {
            drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
            drawn.key_up(KeyEvent { key: Key::Enter, mods: Mods::NONE });
            (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        };
        enter(&mut drawn);
        match goes {
            "task" => drawn.update(|s, _| s.store.records.apply(records("working"))),
            "address" => {
                let tab = json!({"id": "2", "item": {"kind": "file", "path": "notes.md"}, "by": "user", "shown": 2});
                shows(&mut drawn, json!([{"open": "2", "tabs": [tab]}]));
            }
            _ => says(&mut drawn, THERE, "form.replied", json!({"id": "frm_1", "answer": {}})),
        }
        (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        assert!(drawn.find(field).is_none(), "{field} is gone");
        (0..3).for_each(|_| enter(&mut drawn));
        assert!(text(&drawn, HERE).starts_with("Half a"), "{field}: {:?}", text(&drawn, HERE));
        if goes == "question" {
            assert!(
                text(&drawn, THERE).starts_with("red"),
                "the answer is in the message of its chat, and wasn't sent"
            );
        }
    }
}

/// A click can begin and end between two looks at what has the keyboard, so nobody saw the button with it. Tab stays in the part of
/// the window in which they clicked, and doesn't lead to the text box, where the next Enter would send what they were writing.
#[test]
fn tab_after_a_quick_click_never_leads_to_the_text_box() {
    let ways = [("close-problem", false), ("missing-fold", false), ("duel-cancel", false), ("close-problem", true)];
    for (button, back) in ways.into_iter().chain([("missing-fold", true), ("once-per_ses_here", false)]) {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        drawn.update(|s, tx| match button {
            "close-problem" => s.problem = Some("Something is wrong.".into()),
            "missing-fold" => s.projects.delivery.is_away("isn't running"),
            "duel-cancel" => ::duel::open_start(s, tx),
            _ => {}
        });
        if button.starts_with("once") {
            hears(&mut drawn, HERE, "permission.asked", approval(HERE));
            drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        }
        frames(&mut drawn);
        let poll = drawn.poll.take();
        host::click(&mut drawn, button);
        drawn.frame(1.0 / 60.0);
        drawn.poll = poll;
        frames(&mut drawn);
        if button.starts_with("once") {
            drawn.update(|s, _| s.store.apply(types::Update::Answered(format!("per_{HERE}"))));
            frames(&mut drawn);
        }
        assert!(drawn.find(button).is_none(), "{button} is gone");
        drawn.key(KeyEvent { key: Key::Tab, mods: Mods { shift: back, ..Mods::NONE } });
        // Longer than an Enter waits.
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        let keyboard = has_keyboard(&drawn).map(|(path, _)| path).unwrap_or_default();
        // This chat has no message to go back to, so nothing has it then.
        let nowhere = back && keyboard.is_empty();
        let near = keyboard.contains("/chat-column/") && !keyboard.contains("/prompt/");
        assert!(nowhere || near, "{button}, {back}: {keyboard}");
        drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
        frames(&mut drawn);
        assert_eq!(text(&drawn, HERE), "Half a", "{button}, {back}");
    }
}

/// An older request stands in the chat of its thread on the display. An agent covers that chat, so the request comes to the main
/// one, where somebody writes an answer. It waits behind that.
#[test]
fn a_request_that_comes_back_takes_no_place_from_an_answer() {
    let mut drawn = as_it_runs(THREAD);
    hears(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    hears(&mut drawn, HERE, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "one");
    let tab = |id: &str, item: Value| json!({"id": id, "item": item, "by": "agent", "shown": 2});
    let tabs =
        [tab("1", json!({"kind": "chat", "session": THREAD})), tab("2", json!({"kind": "file", "path": "notes.md"}))];
    let canvas = json!({"revision": 9, "next": 9, "sides": [{"open": "2", "tabs": tabs}], "front": 0, "ratio": 0.5});
    hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    assert!(drawn.find(&line()).is_some(), "the request waits in the main chat now");
    types(&mut drawn, "two");
    let tree = drawn.accessibility_tree();
    assert!(tree.nodes.iter().any(|(_, node)| node.value() == Some("onetwo")), "{:?}", has_keyboard(&drawn));
    hears(&mut drawn, HERE, "form.replied", json!({"id": "frm_1", "answer": {}}));
    assert!(drawn.find(&in_text_box(HERE)).is_some() && drawn.find(&format!("once-per_{THREAD}")).is_none());
    clicks(&mut drawn, &line());
    assert!(drawn.find(&format!("once-per_{THREAD}")).is_some());
}

/// They answer in the main chat and go on writing there, while a card stands where they typed before. That card goes later.
#[test]
fn a_text_box_that_got_no_keyboard_takes_none_when_its_card_goes() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(THERE));
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    // Too soon, so it stands there still.
    clicks(&mut drawn, &format!("once-per_{HERE}"));
    hears(&mut drawn, THERE, "form.created", question());
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    clicks(&mut drawn, &format!("once-per_{HERE}"));
    let over = types::Update::Answered(format!("per_{HERE}"));
    drawn.update(|s, tx| {
        s.store.apply(over.clone());
        crate::parts::approvals::hear(s, &over, tx);
    });
    frames(&mut drawn);
    // The clicks on the card left the keyboard where it was.
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "one");
    let there = text(&drawn, THERE);
    hears(&mut drawn, THERE, "form.replied", json!({"id": "frm_1"}));
    types(&mut drawn, "two");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("onetwo".into(), there));
}

/// The conversation behind the search is deleted in another window.
#[test]
fn a_search_goes_on_when_the_open_conversation_is_deleted() {
    let mut drawn = as_it_runs(THERE);
    drawn.key(KeyEvent { key: Key::Command('k'), mods: Mods { ctrl: true, ..Mods::NONE } });
    frames(&mut drawn);
    types(&mut drawn, "har");
    hears(&mut drawn, HERE, "session.deleted", json!({}));
    types(&mut drawn, "bor");
    let written: String = drawn.state.text_box.state.drafts().map(|draft| draft.unarrived_text()).collect();
    assert_eq!(written, "");
    let tree = drawn.accessibility_tree();
    assert!(tree.nodes.iter().any(|(_, node)| node.value() == Some("harbor")));
    // They close it, and write in the conversation behind it.
    drawn.key(KeyEvent { key: Key::Escape, mods: Mods::NONE });
    frames(&mut drawn);
    types(&mut drawn, "one");
    let here = drawn.state.here().to_owned();
    assert_eq!(text(&drawn, &here), "one");
}

/// The question is taken back and its conversation deleted before the next frame.
#[test]
fn an_answer_is_not_lost_with_the_conversation() {
    let mut drawn = as_it_runs(THERE);
    hears(&mut drawn, HERE, "form.created", question());
    clicks(&mut drawn, "own-frm_1-k");
    types(&mut drawn, "on the roof");
    says(&mut drawn, HERE, "form.cancelled", json!({"id": "frm_1"}));
    hears(&mut drawn, HERE, "session.deleted", json!({}));
    let written: String = drawn.state.text_box.state.drafts().map(|draft| draft.unarrived_text()).collect();
    let said = drawn.state.problem.clone().unwrap_or_default();
    assert!(written.contains("on the roof") || said.contains("on the roof"), "{said}");
}

/// They hear where their words are when the chat on the display is deleted, and what they type next isn't glued to a word of the
/// message that gets it.
#[test]
fn whoever_loses_their_chat_on_the_display_hears_where_their_words_are() {
    for card in [false, true] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        clicks(&mut drawn, &in_text_box(THERE));
        types(&mut drawn, "blu, and as wide as it was before");
        if card {
            hears(&mut drawn, HERE, "permission.asked", approval(HERE));
        }
        hears(&mut drawn, THERE, "session.deleted", json!({}));
        let said = drawn.state.problem.clone().unwrap_or_default();
        let line = "The chat on the display was deleted. Your words there are in “blu, and as wide as it w…”. What you type now \
                    goes in here.";
        assert_eq!(said, line);
        // They were about to take back a letter there.
        for key in [Key::Backspace, Key::Delete] {
            drawn.key(KeyEvent { key: key.clone(), mods: Mods::NONE });
            drawn.key_up(KeyEvent { key, mods: Mods::NONE });
            frames(&mut drawn);
        }
        assert_eq!(text(&drawn, HERE), "Half a", "card: {card}");
        ["e", " sky"].into_iter().for_each(|words| types(&mut drawn, words));
        assert_eq!(text(&drawn, HERE), "Half a\ne sky", "card: {card}");
        // From now on it is their message.
        drawn.key(KeyEvent { key: Key::Backspace, mods: Mods::NONE });
        frames(&mut drawn);
        assert_eq!(text(&drawn, HERE), "Half a\ne sk", "card: {card}");
        // Elsewhere that would be wrong, and where their words are still helps.
        drawn.update(|s, tx| s.open_start(tx));
        frames(&mut drawn);
        let line = "The chat on the display was deleted. Your words there are in “blu, and as wide as it w…”.";
        assert_eq!(drawn.state.problem.as_deref(), Some(line));
    }
}

/// They close the line above the text box with a click, and go on with Tab, or back with Shift+Tab. "Send" is no place to go to by
/// that, either: the next Enter would send what they were writing.
#[test]
fn tab_after_a_click_never_leads_to_send() {
    for shift in [false, true] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        drawn.update(|s, _| s.problem = Some("Something is wrong.".into()));
        frames(&mut drawn);
        clicks(&mut drawn, "close-problem");
        for key in [
            KeyEvent { key: Key::Tab, mods: Mods { shift, ..Mods::NONE } },
            KeyEvent { key: Key::Enter, mods: Mods::NONE },
        ] {
            drawn.key(key);
            frames(&mut drawn);
        }
        assert_eq!(text(&drawn, HERE), "Half a", "it isn't sent, with shift: {shift}");
        let keyboard = has_keyboard(&drawn).map(|(path, _)| path).unwrap_or_default();
        assert!(!keyboard.contains("/foot-of-"), "with shift: {shift}: {keyboard}");
    }
}

/// They typed an address on an empty display when its conversation was deleted. Later they write over a card in another one, whose
/// display is empty too.
#[test]
fn an_address_that_comes_back_takes_the_keyboard_from_nobody() {
    let mut drawn = as_it_runs(THERE);
    let empty = |drawn: &mut Runtime<App>, session: &str| {
        let canvas = json!({"revision": 20, "next": 9, "front": 0, "ratio": 0.5, "sides": []});
        hears(drawn, session, "rpc.command-center.canvas.changed", json!({"session": session, "canvas": canvas}));
    };
    empty(&mut drawn, HERE);
    empty(&mut drawn, THERE);
    hears(&mut drawn, THERE, "permission.asked", approval(THERE));
    clicks(&mut drawn, "display-address");
    types(&mut drawn, "har");
    hears(&mut drawn, HERE, "session.deleted", json!({}));
    drawn.update(|s, tx| s.open(THERE, tx));
    frames(&mut drawn);
    ["one", "two"].into_iter().for_each(|words| types(&mut drawn, words));
    assert_eq!(text(&drawn, THERE), "onetwo");
}

/// They write over a card in a thread that has a text box. The thread goes on, so that goes, and the card stays.
#[test]
fn words_over_a_card_of_a_thread_are_not_lost_when_it_goes_on() {
    use types::tracker::{Author, Content, Project, ProjectState, Task, Update, sample};
    let mut drawn = as_it_runs(THREAD);
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
        "place": {"folder": "/work"}, "check": "", "state": "needs_user", "session": THREAD, "position": 1.0}))
    .unwrap();
    let project = sample("project_work", Author::User, 1, Content::Project(is));
    let task = sample("task_lamp", Author::User, 1, Content::Task(Box::new(task)));
    drawn.state.store.records.apply(Update::All(vec![project, task]));
    frames(&mut drawn);
    clicks(&mut drawn, &in_text_box(THREAD));
    hears(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    types(&mut drawn, "Re");
    hears(&mut drawn, THREAD, "session.execution.started", json!({}));
    ["d", " roof"].into_iter().for_each(|words| types(&mut drawn, words));
    let written: String = drawn.state.text_box.state.drafts().map(|draft| draft.unarrived_text()).collect();
    assert_eq!(written, "Red roof");
}

/// Whoever has read that their chat is gone corrects the message that they see.
#[test]
fn backspace_works_again_when_they_noticed_that_their_chat_is_gone() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "Half a");
    clicks(&mut drawn, &in_text_box(THERE));
    types(&mut drawn, "blu");
    hears(&mut drawn, THERE, "session.deleted", json!({}));
    for (waits, left) in [(5, "Half a"), (40, "Half ")] {
        (0..waits).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        drawn.key(KeyEvent { key: Key::Backspace, mods: Mods::NONE });
        drawn.frame(1.0 / 60.0);
        assert_eq!(text(&drawn, HERE), left);
    }
}

/// A request waits in the chat while they close something with a click. It has nothing to do with that: Tab goes on where they
/// clicked, and not to its first answer. A letter goes nowhere until they click.
#[test]
fn tab_after_a_click_never_leads_to_an_answer_first() {
    for key in [Key::Tab, Key::Text("b".into())] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "a");
        hears(&mut drawn, HERE, "permission.asked", approval(HERE));
        clicks(&mut drawn, "close-1");
        let canvas = json!({"revision": 2, "next": 3, "front": 0, "ratio": 0.5, "sides": []});
        hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
        assert_eq!(has_keyboard(&drawn), None);
        let types = key != Key::Tab;
        drawn.key(KeyEvent { key, mods: Mods::NONE });
        frames(&mut drawn);
        let keyboard = has_keyboard(&drawn).map(|(path, _)| path).unwrap_or_default();
        if types {
            assert_eq!((&*keyboard, &*text(&drawn, HERE)), ("", "a"));
        } else {
            // The display is empty and closed now, so it is the first button of the chat.
            assert!(keyboard.ends_with("/show-display"), "{keyboard}");
        }
    }
}

/// They typed in the main chat, and a request came over its text box. They answer the one of the other chat first.
#[test]
fn whoever_typed_under_a_card_that_came_goes_back_there() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "one");
    hears(&mut drawn, THERE, "permission.asked", approval(THERE));
    hears(&mut drawn, HERE, "permission.asked", approval(HERE));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    clicks(&mut drawn, &format!("once-per_{THERE}"));
    taken(&mut drawn, &format!("per_{THERE}"));
    types(&mut drawn, "two");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("onetwo".into(), String::new()));
}

/// They write under the request of a thread. The thread opens beside the chat and takes the request along, and one of the chat
/// itself comes in its place. Once they answered the first, their words go on in the message under the second.
#[test]
fn letters_go_on_under_the_second_request_after_the_first_moved_away() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "one");
    hears(&mut drawn, THREAD, "permission.asked", approval(THREAD));
    types(&mut drawn, "two");
    says(&mut drawn, HERE, "permission.asked", approval(HERE));
    let tab = json!({"id": "2", "item": {"kind": "chat", "session": THREAD}, "by": "agent", "shown": 2});
    let canvas = json!({"revision": 2, "next": 3, "front": 0, "ratio": 0.5, "sides": [{"open": "2", "tabs": [tab]}]});
    hears(&mut drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
    drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
    clicks(&mut drawn, &format!("once-per_{THREAD}"));
    taken(&mut drawn, &format!("per_{THREAD}"));
    frames(&mut drawn);
    let on = has_keyboard(&drawn).map(|(path, _)| path).unwrap_or_default();
    assert!(on.ends_with(&format!("waits-in-{HERE}/request-per_{HERE}")), "{on}");
    types(&mut drawn, "three");
    assert_eq!(text(&drawn, HERE), "onetwothree");
}

/// They write in a thread on the display that has a text box, and the thread goes on, so that goes. What they type next is kept.
#[test]
fn letters_are_not_lost_when_a_thread_on_the_display_goes_on() {
    use types::tracker::{Author, Content, Project, ProjectState, Task, Update, sample};
    let mut drawn = as_it_runs(THREAD);
    let is = Project { name: "work".into(), directory: "/work".into(), state: ProjectState::Active };
    let task: Task = serde_json::from_value(json!({"project": "project_work", "goal": "Paint the lamp",
        "place": {"folder": "/work"}, "check": "", "state": "needs_user", "session": THREAD, "position": 1.0}))
    .unwrap();
    let project = sample("project_work", Author::User, 1, Content::Project(is));
    let task = sample("task_lamp", Author::User, 1, Content::Task(Box::new(task)));
    drawn.state.store.records.apply(Update::All(vec![project, task]));
    frames(&mut drawn);
    clicks(&mut drawn, &in_text_box(THREAD));
    types(&mut drawn, "Re");
    hears(&mut drawn, THREAD, "session.execution.started", json!({}));
    ["d", " roof"].into_iter().for_each(|words| types(&mut drawn, words));
    press(&mut drawn, Key::Enter);
    // It was meant for the thread, and stands there where they see it.
    assert_eq!((text(&drawn, THREAD), text(&drawn, HERE)), ("Red roof".into(), String::new()));
    assert!(host::words(&mut drawn).contains("Red roof"));
    // Whoever clicks elsewhere writes there.
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "Hello");
    assert_eq!((text(&drawn, THREAD), text(&drawn, HERE)), ("Red roof".into(), "Hello".into()));
}

/// An agent closes what somebody types in on the display, or it ends by itself. What they type on was meant for that, so it goes
/// into no message, and Enter sends nothing. After a click it goes where they clicked.
#[test]
fn what_was_meant_for_something_on_the_display_goes_into_no_message() {
    for narrow in [false, true] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        let shows = |drawn: &mut Runtime<App>, revision: u64, sides: Value| {
            let canvas = json!({"revision": revision, "next": 9, "sides": sides, "front": 0, "ratio": 0.5});
            hears(drawn, HERE, "rpc.command-center.canvas.changed", json!({"session": HERE, "canvas": canvas}));
        };
        let tab = |id: &str, item: Value| json!({"id": id, "item": item, "by": "user", "shown": 2});
        let file = tab("2", json!({"kind": "file", "path": "notes.md"}));
        shows(&mut drawn, 9, json!([]));
        if narrow {
            drawn.set_viewport((700.0, 900.0), 1.0);
            frames(&mut drawn);
            drawn.update(|s, _| s.projects.canvas_first = true);
            frames(&mut drawn);
        }
        clicks(&mut drawn, "display-address");
        types(&mut drawn, "lamp");
        press(&mut drawn, Key::Enter);
        shows(&mut drawn, 10, json!([{"open": "2", "tabs": [file]}]));
        types(&mut drawn, "-oil");
        press(&mut drawn, Key::Enter);
        drawn.paste_content(rune::ClipboardContent::new("-4711"));
        frames(&mut drawn);
        assert_eq!(text(&drawn, HERE), "Half a", "narrow: {narrow}");
        if !narrow {
            clicks(&mut drawn, &in_text_box(HERE));
            types(&mut drawn, " message");
            assert_eq!(text(&drawn, HERE), "Half a message");
        }
    }
}

/// They press "New terminal" and type a command. The server takes a while, and the command isn't for the agent.
#[test]
fn a_command_for_a_new_terminal_is_no_message_to_the_agent() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "draft");
    clicks(&mut drawn, "display-plus");
    clicks(&mut drawn, "open-terminal");
    ["l", "s"].into_iter().for_each(|letter| types(&mut drawn, letter));
    drawn.key(KeyEvent { key: Key::Enter, mods: Mods::NONE });
    frames(&mut drawn);
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("draft".into(), String::new()));
    let tab = json!({"id": "7", "item": {"kind": "terminal", "name": "Terminal 1"}, "by": "user", "shown": 8});
    canvas(&mut drawn, 8, json!([{"open": "7", "tabs": [tab]}]));
    let one = types::agents::Terminal {
        id: "pty_1".into(),
        name: "Terminal 1".into(),
        named: true,
        runs: true,
        ..Default::default()
    };
    let update = types::Update::Terminals { session: HERE.into(), terminals: vec![one] };
    drawn.update(|s, tx| {
        s.store.apply(update.clone());
        super::hear(s, &update, tx);
    });
    frames(&mut drawn);
    let there = |drawn: &Runtime<App>| has_keyboard(drawn).is_some_and(|(path, _)| path.ends_with("terminal-pty_1"));
    assert!(there(&drawn), "{:?}", has_keyboard(&drawn));
    // An agent shows something, and the keyboard stays.
    types(&mut drawn, "x");
    assert!(there(&drawn));
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("draft".into(), String::new()));
    // Whoever clicks into the message meanwhile writes there.
    clicks(&mut drawn, "display-plus");
    clicks(&mut drawn, "open-terminal");
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "!");
    assert_eq!(text(&drawn, HERE), "draft!");
}

/// They make a document and type its title at once, while the file is still made and read.
#[test]
fn a_new_document_has_the_keyboard_and_its_title_is_typed_over() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "draft");
    clicks(&mut drawn, "display-plus");
    clicks(&mut drawn, "new-document");
    types(&mut drawn, "H");
    let answered = |drawn: &mut Runtime<App>, answer: fn(types::Ticket) -> types::Update| {
        drawn.update(|s, tx| (1..2000).for_each(|ticket| super::hear(s, &answer(types::Ticket(ticket)), tx)));
        frames(drawn);
    };
    // The folder is hidden from Git, and then the file is made.
    for _ in 0..2 {
        answered(&mut drawn, |ticket| types::Update::Written { ticket, version: "1".into() });
        types(&mut drawn, "a");
    }
    let path = ".projectile/new/Document.md";
    let tab = json!({"id": "7", "item": {"kind": "file", "path": path}, "by": "user", "shown": 8});
    canvas(&mut drawn, 8, json!([{"open": "7", "tabs": [tab]}]));
    types(&mut drawn, "r");
    answered(&mut drawn, |ticket| {
        // "# Untitled" with two breaks.
        let file = types::Attachment { data: Some("IyBVbnRpdGxlZAoK".into()), ..Default::default() };
        types::Update::File { ticket, file, version: "1".into() }
    });
    types(&mut drawn, "b");
    types(&mut drawn, "or");
    let file = drawn.state.display.editors.state.file("/work", path).expect("it is open");
    assert_eq!(file.text(), "# Haarbor\n\n");
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("draft".into(), String::new()));
    // Back in their message, an agent's change takes nothing away from them.
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "!");
    assert_eq!(text(&drawn, HERE), "draft!");
}

/// The server takes its time, and they go on with something else.
#[test]
fn what_was_typed_for_a_file_that_is_not_there_yet_is_never_lost_without_a_word() {
    let lost = |words: &str| format!("What you typed is lost, because its file wasn't there yet: {words}");
    let begins = || {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        clicks(&mut drawn, "display-plus");
        clicks(&mut drawn, "new-document");
        for letter in ["F", "a", "s", "t"] {
            types(&mut drawn, letter);
        }
        press(&mut drawn, Key::Enter);
        types(&mut drawn, "one");
        drawn
    };
    let says = |drawn: &mut Runtime<App>, words: &str| {
        let all = host::words(drawn);
        assert!(all.contains(&lost(words)), "{words}: {all}");
    };
    // Into their message, which gets only what comes after that.
    let mut drawn = begins();
    clicks(&mut drawn, &in_text_box(HERE));
    says(&mut drawn, "Fast one");
    types(&mut drawn, "MSG");
    assert_eq!(text(&drawn, HERE), "MSG");
    // Away with Escape.
    let mut drawn = begins();
    press(&mut drawn, Key::Escape);
    says(&mut drawn, "Fast one");
    // Nothing was typed, so there is nothing to say.
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, "display-plus");
    clicks(&mut drawn, "new-document");
    clicks(&mut drawn, &in_text_box(HERE));
    assert!(!host::words(&mut drawn).contains("is lost"));
}

/// Two new files at once, of which the first is there first.
#[test]
fn what_is_typed_for_a_second_new_file_never_goes_into_the_first() {
    let mut drawn = as_it_runs(THERE);
    drawn.update(|s, _| {
        let first = display::makes(s, HERE);
        let second = display::makes(s, HERE);
        assert_ne!(first, second);
    });
    types(&mut drawn, "two");
    drawn.update(|s, tx| {
        display::made(s, 1, ".projectile/new/Document.md");
        display::by_user(s, HERE, &Item::File { path: ".projectile/new/Document.md".into(), lines: None });
        // The first can't be made, long after they went on with the second.
        display::not_made(s, 1);
        _ = tx;
    });
    assert!(!host::words(&mut drawn).contains("is lost"));
    drawn.update(|s, _| {
        assert!(display::is_opening(s), "the second one still waits");
        display::not_made(s, 2);
        assert!(!display::is_opening(s));
    });
    frames(&mut drawn);
    assert!(host::words(&mut drawn).contains("wasn't there yet: two"));
}

/// An agent opens a terminal while they write to it.
#[test]
fn what_an_agent_opens_never_takes_the_keyboard() {
    let mut drawn = as_it_runs(THERE);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "one");
    let one = types::agents::Terminal {
        id: "pty_1".into(),
        name: "Terminal 1".into(),
        named: true,
        runs: true,
        ..Default::default()
    };
    let update = types::Update::Terminals { session: HERE.into(), terminals: vec![one] };
    drawn.update(|s, tx| {
        s.store.apply(update.clone());
        super::hear(s, &update, tx);
    });
    let tab = json!({"id": "7", "item": {"kind": "terminal", "name": "Terminal 1"}, "by": "agent", "shown": 8});
    canvas(&mut drawn, 8, json!([{"open": "7", "tabs": [tab]}]));
    frames(&mut drawn);
    types(&mut drawn, "two");
    assert_eq!(text(&drawn, HERE), "onetwo");
}

/// They are in a terminal or in a file and pause for long. An agent shows something else there, or closes it.
#[test]
fn however_long_they_paused_no_letter_for_the_display_is_in_a_message() {
    for (item, covered) in [("terminal", true), ("terminal", false), ("file", true), ("file", false)] {
        let mut drawn = as_it_runs(THERE);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        let one =
            types::agents::Terminal { id: "pty_1".into(), name: "Terminal 1".into(), runs: true, ..Default::default() };
        let update = types::Update::Terminals { session: HERE.into(), terminals: vec![one] };
        drawn.update(|s, tx| {
            s.store.apply(update.clone());
            super::hear(s, &update, tx);
        });
        let shown = match item {
            "terminal" => json!({"kind": "terminal", "name": "Terminal 1"}),
            _ => json!({"kind": "file", "path": "notes.txt"}),
        };
        let first = json!({"id": "7", "item": shown, "by": "user", "shown": 7});
        let second = json!({"id": "8", "item": {"kind": "file", "path": "lamp.rs"}, "by": "agent", "shown": 8});
        canvas(&mut drawn, 7, json!([{"open": "7", "tabs": [first]}]));
        let file = types::Attachment { data: Some("b25l".into()), ..Default::default() };
        drawn.update(|s, tx| {
            for ticket in (1..2000).map(types::Ticket) {
                super::hear(s, &types::Update::File { ticket, file: file.clone(), version: "1".into() }, tx);
            }
        });
        frames(&mut drawn);
        if item == "terminal" {
            clicks(&mut drawn, "terminal-pty_1");
        } else {
            let all = drawn.elements();
            let field = all.iter().rfind(|one| one.role == "textbox" && ::projects::is_in_display(&one.path));
            let [x, y, wide, _] = field.expect("the file can be written in").rect;
            drawn.pointer_down(x + wide / 2.0, y + 8.0);
            drawn.pointer_up(x + wide / 2.0, y + 8.0);
            frames(&mut drawn);
        }
        let on = has_keyboard(&drawn).map(|(path, _)| path).unwrap_or_default();
        assert!(::projects::is_in_display(&on), "{item}: {on}");
        types(&mut drawn, "x");
        (0..2400).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        let tabs = if covered { json!([{"open": "8", "tabs": [first, second]}]) } else { json!([]) };
        canvas(&mut drawn, 9, tabs);
        frames(&mut drawn);
        for _ in 0..2 {
            ["la", "mp", " "].into_iter().for_each(|words| types(&mut drawn, words));
            press(&mut drawn, Key::Enter);
            (0..120).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        }
        assert_eq!((text(&drawn, HERE), has_keyboard(&drawn)), ("Half a".into(), None), "{item}, covered: {covered}");
        assert!(host::words(&mut drawn).contains(crate::keyboard::NOWHERE), "{item}, covered: {covered}");
    }
}

/// The tab with the terminal, and one with a file that an agent showed, on one side.
fn terminal_tab(open: &str, revision: u64) -> Value {
    let terminal = json!({"id": "7", "item": {"kind": "terminal", "name": "Terminal 1"}, "by": "user", "shown": 8});
    let file = json!({"id": "9", "item": {"kind": "file", "path": "notes.md"}, "by": "agent", "shown": revision});
    json!([{"open": open, "tabs": [terminal, file]}])
}

fn terminals(drawn: &mut Runtime<App>, runs: Option<bool>) {
    let one = |runs| types::agents::Terminal {
        id: "pty_1".into(),
        name: "Terminal 1".into(),
        runs,
        ..types::agents::Terminal::default()
    };
    let update = types::Update::Terminals { session: HERE.into(), terminals: runs.map(one).into_iter().collect() };
    drawn.update(|s, tx| {
        s.store.apply(update.clone());
        super::hear(s, &update, tx);
    });
    frames(drawn);
}

/// They clicked into a terminal, whose program shows nothing of what one types.
fn in_terminal() -> (Runtime<App>, Asked) {
    let (mut drawn, asked) = window(THERE, "/work");
    drawn.on_key = Some(crate::on_key);
    drawn.poll = Some(App::poll);
    frames(&mut drawn);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "draft");
    canvas(&mut drawn, 8, terminal_tab("7", 1));
    terminals(&mut drawn, Some(true));
    clicks(&mut drawn, "terminal-pty_1");
    assert!(has_keyboard(&drawn).is_some_and(|(path, _)| path.ends_with("terminal-pty_1")));
    // Escape would stop it.
    hears(&mut drawn, HERE, "session.execution.started", json!({}));
    asked.take(&drawn.state.agents);
    (drawn, asked)
}

/// What they type goes nowhere, the window says so, and a click ends that.
fn goes_nowhere(drawn: &mut Runtime<App>, asked: &Asked, how: &str) {
    let has_words = |drawn: &Runtime<App>, words: &str| {
        drawn.state.text_box.state.drafts().any(|draft| draft.edit.text.contains(words))
    };
    // What it said there may have been in a text box that is gone by now.
    for letter in "hunter1".chars() {
        types(drawn, &letter.to_string());
        assert!(!has_words(drawn, &letter.to_string()) || "draft".contains(letter), "{how}: {letter} is in a message");
    }
    press(drawn, Key::Enter);
    press(drawn, Key::Escape);
    types(drawn, " ");
    assert!(has_keyboard(drawn).is_none(), "{how}: {:?} has the keyboard", has_keyboard(drawn));
    let went = asked.take(&drawn.state.agents);
    assert!(!went.iter().any(|one| one.starts_with("send") || one.starts_with("stop")), "{how}: {went:?}");
    assert!(host::words(drawn).contains(crate::keyboard::NOWHERE), "{how}: nobody says it");
    let here = drawn.state.here().to_owned();
    if drawn.find(&in_text_box(&here)).is_some() {
        clicks(drawn, &in_text_box(&here));
        types(drawn, "zz");
        assert!(text(drawn, &here).ends_with("zz"), "{how}: {}", text(drawn, &here));
        assert!(!host::words(drawn).contains(crate::keyboard::NOWHERE), "{how}: it still says it");
    }
}

/// A message is half written, and they look at another tab or close one.
#[test]
fn whoever_was_in_a_message_goes_on_in_it_after_a_click_on_a_tab() {
    let tab =
        |id: &str, path: &str| json!({"id": id, "item": {"kind": "file", "path": path}, "by": "user", "shown": 8});
    let (first, second) = (tab("7", "notes.rs"), tab("9", "lamp.rs"));
    for (clicks_on, left) in
        [("tab-9", json!([first, second])), ("close-7", json!([second])), ("close-9", json!([first]))]
    {
        let (mut drawn, _asked) = window(THERE, "/work");
        drawn.on_key = Some(crate::on_key);
        drawn.poll = Some(App::poll);
        canvas(&mut drawn, 8, json!([{"open": "7", "tabs": [first, second]}]));
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "Half a");
        clicks(&mut drawn, clicks_on);
        // This one is for the button once more.
        press(&mut drawn, Key::Enter);
        assert_eq!(text(&drawn, HERE), "Half a", "{clicks_on}");
        types(&mut drawn, "nd");
        let open = left[0]["id"].as_str().unwrap();
        canvas(&mut drawn, 9, json!([{"open": open, "tabs": left}]));
        types(&mut drawn, " more");
        assert_eq!(text(&drawn, HERE), "Half and more", "{clicks_on}");
        clicks(&mut drawn, &format!("tab-{open}"));
        clicks(&mut drawn, &format!("tab-{open}"));
        types(&mut drawn, "!");
        assert_eq!(text(&drawn, HERE), "Half and more!", "{clicks_on}, through several tabs");
    }
}

/// What comes to the front can show a cursor, such as a page that asks for a password. They may mean that, and Enter would send
/// it to the agent.
#[test]
fn whoever_was_in_a_message_is_nowhere_when_something_to_write_in_comes_to_the_front() {
    let tab = |id: &str, item: Value| json!({"id": id, "item": item, "by": "user", "shown": 8});
    let file = tab("7", json!({"kind": "file", "path": "notes.rs"}));
    let other = tab("8", json!({"kind": "file", "path": "lamp.rs"}));
    for item in [
        json!({"kind": "web", "address": "https://example.org/login", "profile": "agents"}),
        json!({"kind": "terminal", "name": "Terminal 1"}),
        json!({"kind": "file", "path": "guide.md"}),
    ] {
        // Behind what they close with a click or a key, and shown by an agent a moment later.
        for (is_later, with_key) in [(false, false), (false, true), (true, false)] {
            let behind = tab("9", item.clone());
            let (mut drawn, asked) = window(THERE, "/work");
            drawn.on_key = Some(crate::on_key);
            drawn.poll = Some(App::poll);
            let next = if is_later { &other } else { &behind };
            canvas(&mut drawn, 8, json!([{"open": "7", "tabs": [next, file]}]));
            clicks(&mut drawn, &in_text_box(HERE));
            types(&mut drawn, "Half a");
            if with_key {
                drawn.key(KeyEvent { key: Key::Command('w'), mods: Mods::CTRL });
                frames(&mut drawn);
            } else {
                clicks(&mut drawn, "close-7");
            }
            canvas(&mut drawn, 9, json!([{"open": next["id"], "tabs": [next]}]));
            if is_later {
                canvas(&mut drawn, 10, json!([{"open": "9", "tabs": [other, behind]}]));
            }
            asked.take(&drawn.state.agents);
            "hunter1".chars().for_each(|letter| types(&mut drawn, &letter.to_string()));
            press(&mut drawn, Key::Enter);
            assert_eq!(text(&drawn, HERE), "Half a", "{item}, later: {is_later}");
            let went = asked.take(&drawn.state.agents);
            assert!(!went.iter().any(|one| one.starts_with("send")), "{item}, later: {is_later}: {went:?}");
            assert!(host::words(&mut drawn).contains(crate::keyboard::NOWHERE), "{item}, later: {is_later}");
        }
    }
}

/// They left the text box with the keys.
#[test]
fn whoever_types_on_a_tab_is_told_that_it_goes_nowhere() {
    let says = "What you type goes nowhere. Click where you want to type.";
    let (mut drawn, _asked) = window(THERE, "/work");
    drawn.on_key = Some(crate::on_key);
    drawn.poll = Some(App::poll);
    let tab =
        |id: &str, path: &str| json!({"id": id, "item": {"kind": "file", "path": path}, "by": "user", "shown": 8});
    canvas(&mut drawn, 8, json!([{"open": "7", "tabs": [tab("7", "notes.rs"), tab("9", "lamp.rs")]}]));
    goes_to(&mut drawn, "tab-9");
    assert!(!host::words(&mut drawn).contains(says), "nothing is lost yet");
    types(&mut drawn, "x");
    assert_eq!(text(&drawn, HERE), "");
    assert!(host::words(&mut drawn).contains(says), "{:?}", has_keyboard(&drawn));
    clicks(&mut drawn, &in_text_box(HERE));
    assert!(!host::words(&mut drawn).contains(says));
}

#[test]
fn what_is_typed_for_a_terminal_never_goes_to_the_agent() {
    type Goes = fn(&mut Runtime<App>);
    let ways: [(&str, Goes); 8] = [
        ("a file covers it", |drawn| canvas(drawn, 9, terminal_tab("9", 9))),
        ("its tab was closed", |drawn| canvas(drawn, 9, json!([]))),
        ("it is forgotten", |drawn| terminals(drawn, None)),
        ("an agent asks for something then", |drawn| {
            canvas(drawn, 9, terminal_tab("9", 9));
            frames(drawn);
            event(drawn, HERE, "permission.asked", approval(HERE));
            drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        }),
        ("the window gets narrow and the chat comes to the front", |drawn| {
            drawn.set_viewport((700.0, 900.0), 1.0);
            frames(drawn);
            drawn.update(|s, _| s.projects.canvas_first = false);
        }),
        ("its conversation is deleted", |drawn| event(drawn, HERE, "session.deleted", json!({}))),
        ("the server is gone", |drawn| {
            let update = types::Update::Offline("The server doesn't answer".into());
            drawn.update(|s, tx| {
                s.store.apply(update.clone());
                super::hear(s, &update, tx);
            });
            frames(drawn);
            canvas(drawn, 9, json!([]));
        }),
        ("another chat comes", |drawn| {
            let chat = json!({"id": "11", "item": {"kind": "chat", "session": THERE}, "by": "agent", "shown": 9});
            canvas(drawn, 9, json!([{"open": "11", "tabs": [chat]}]));
        }),
    ];
    for (how, goes) in ways {
        for typed in ["", "ls"] {
            let (mut drawn, asked) = in_terminal();
            if !typed.is_empty() {
                types(&mut drawn, typed);
            }
            goes(&mut drawn);
            goes_nowhere(&mut drawn, &asked, how);
        }
    }
}

/// The server never starts it. Whoever types on types for the terminal.
#[test]
fn what_is_typed_for_a_terminal_that_never_opens_goes_to_nobody() {
    for escapes in [false, true] {
        let (mut drawn, asked) = window(THERE, "/work");
        drawn.on_key = Some(crate::on_key);
        drawn.poll = Some(App::poll);
        clicks(&mut drawn, &in_text_box(HERE));
        types(&mut drawn, "draft");
        hears(&mut drawn, HERE, "session.execution.started", json!({}));
        clicks(&mut drawn, "display-plus");
        clicks(&mut drawn, "open-terminal");
        types(&mut drawn, "ssh");
        if escapes {
            press(&mut drawn, Key::Escape);
        }
        (0..12).for_each(|_| _ = drawn.frame(1.0));
        frames(&mut drawn);
        goes_nowhere(&mut drawn, &asked, if escapes { "Escape" } else { "it takes too long" });
    }
}

/// The letter that is pressed in just the moment in which it goes.
#[test]
fn no_letter_slips_through_when_a_terminal_goes() {
    let keys = [Key::Text("h".into()), Key::Escape, Key::Enter];
    for (wait, first) in (0..5).flat_map(|wait| keys.iter().map(move |first| (wait, first.clone()))) {
        let (mut drawn, asked) = in_terminal();
        let shown = json!({"revision": 9, "next": 10, "sides": terminal_tab("9", 9), "front": 0, "ratio": 0.5});
        let data = json!({"session": HERE, "canvas": shown});
        says(&mut drawn, HERE, "rpc.command-center.canvas.changed", data);
        (0..wait).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        drawn.key(KeyEvent { key: first.clone(), mods: Mods::NONE });
        _ = drawn.frame(1.0 / 60.0);
        goes_nowhere(&mut drawn, &asked, &format!("{first:?}, {wait} frames later"));
    }
}

/// The agent closes the tab while they are at a prompt. It stays, and so does the keyboard.
#[test]
fn a_tab_that_its_agent_closed_keeps_the_keyboard() {
    let (mut drawn, _) = in_terminal();
    let mut sides = terminal_tab("7", 1);
    sides[0]["tabs"][0]["closed"] = true.into();
    canvas(&mut drawn, 9, sides);
    frames(&mut drawn);
    assert!(host::words(&mut drawn).contains("The agent closed this."));
    let keyboard = has_keyboard(&drawn);
    assert!(keyboard.as_ref().is_some_and(|(path, _)| path.ends_with("terminal-pty_1")), "{keyboard:?}");
}

fn shortcut(drawn: &mut Runtime<App>, key: host::keys::Shortcut) {
    use host::keys;
    let (letter, shift) = match key {
        keys::TERMINAL => ('`', false),
        keys::NEW_TERMINAL => ('~', true),
        keys::CHANGES => ('g', true),
        keys::FILES => ('e', true),
        keys::ADDRESS => ('b', true),
        keys::COMMANDS => ('p', true),
        keys::GO_TO => ('p', false),
        keys::CLOSE => ('w', false),
        keys::CHANNELS => ('b', false),
        keys::PALETTE => ('k', false),
        other => unreachable!("{other:?}"),
    };
    let key = KeyEvent { key: Key::Command(letter), mods: Mods { ctrl: true, cmd: true, shift, ..Mods::NONE } };
    drawn.key(key.clone());
    drawn.key_up(key);
    frames(drawn);
}

/// They write a message, go to the terminal with its key, and back with the same. Each letter is where they were.
#[test]
fn the_key_for_the_terminal_leads_there_and_back() {
    use host::keys;
    let (mut drawn, asked) = window(THERE, "/work");
    drawn.on_key = Some(crate::on_key);
    drawn.poll = Some(App::poll);
    let one = types::agents::Terminal {
        id: "pty_1".into(),
        name: "Terminal 1".into(),
        named: true,
        runs: true,
        ..Default::default()
    };
    let update = types::Update::Terminals { session: HERE.into(), terminals: vec![one] };
    drawn.update(|s, tx| {
        s.store.apply(update.clone());
        super::hear(s, &update, tx);
    });
    let item = json!({"kind": "terminal", "name": "Terminal 1", "id": "pty_1"});
    let tab = json!({"id": "7", "item": item, "by": "user", "shown": 8});
    let chat = json!({"id": "1", "item": {"kind": "chat", "session": THERE}, "by": "user", "shown": 1});
    canvas(&mut drawn, 8, json!([{"open": "1", "tabs": [chat, tab]}]));
    let in_terminal =
        |drawn: &Runtime<App>| has_keyboard(drawn).is_some_and(|(path, _)| path.contains("terminal-pty_1"));
    for from in [HERE, THERE] {
        clicks(&mut drawn, &in_text_box(from));
        types(&mut drawn, "one");
        shortcut(&mut drawn, keys::TERMINAL);
        assert!(in_terminal(&drawn), "{from}: {:?}", has_keyboard(&drawn));
        types(&mut drawn, "ls");
        // What a program can use goes to it.
        asked.take(&drawn.state.agents);
        for key in [keys::PALETTE, keys::GO_TO, keys::CHANNELS, keys::CLOSE] {
            shortcut(&mut drawn, key);
        }
        assert!(in_terminal(&drawn) && !::projects::is_open(&drawn.state));
        let asks = asked.take(&drawn.state.agents);
        assert!(!asks.iter().any(|one| one.contains(" close ")), "{asks:?}");
        shortcut(&mut drawn, keys::TERMINAL);
        types(&mut drawn, "two");
        assert_eq!(text(&drawn, from), "onetwo", "{from}: {:?}", has_keyboard(&drawn));
        canvas(&mut drawn, 9, json!([{"open": "1", "tabs": [chat, tab]}]));
    }
    // The palette opens from there with its other key.
    shortcut(&mut drawn, keys::TERMINAL);
    shortcut(&mut drawn, keys::COMMANDS);
    assert!(::projects::is_open(&drawn.state));
}

/// None of the keys closes the window, writes a letter or sends a message.
#[test]
fn the_keys_of_the_window_write_nothing() {
    use host::keys;
    let (mut drawn, asked) = window(THERE, "/work");
    drawn.on_key = Some(crate::on_key);
    drawn.poll = Some(App::poll);
    frames(&mut drawn);
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "one");
    let says = |asked: &Asked, drawn: &mut Runtime<App>, key| {
        asked.take(&drawn.state.agents);
        shortcut(drawn, key);
        asked.take(&drawn.state.agents).into_iter().filter(|one| one.starts_with("display ")).collect::<Vec<_>>()
    };
    assert!(says(&asked, &mut drawn, keys::CHANGES).iter().any(|one| one.contains("last_commit")));
    assert!(says(&asked, &mut drawn, keys::FILES).iter().any(|one| one.contains("folder")));
    assert!(says(&asked, &mut drawn, keys::CLOSE).iter().any(|one| one.contains(" close ")));
    types(&mut drawn, "two");
    assert_eq!(text(&drawn, HERE), "onetwo", "the keyboard stays");
    // The list of channels goes and comes back.
    assert!(drawn.find("channel-list").is_some());
    shortcut(&mut drawn, keys::CHANNELS);
    assert!(drawn.find("channel-list").is_none() && drawn.find("show-channels").is_some());
    shortcut(&mut drawn, keys::CHANNELS);
    assert!(drawn.find("channel-list").is_some());
    shortcut(&mut drawn, keys::ADDRESS);
    assert!(
        has_keyboard(&drawn).is_some_and(|(path, _)| path.contains("display-address")),
        "{:?}",
        has_keyboard(&drawn)
    );
    // Nobody closes a tab that they don't see.
    clicks(&mut drawn, "display-hide");
    assert_eq!(says(&asked, &mut drawn, keys::CLOSE), Vec::<String>::new());
    clicks(&mut drawn, "show-display");
    assert!(says(&asked, &mut drawn, keys::CLOSE).iter().any(|one| one.contains(" close ")));
    // On Home there is no display, and nothing is taken from anybody.
    drawn.update(|s, tx| s.open_start(tx));
    frames(&mut drawn);
    for key in [keys::CHANGES, keys::TERMINAL, keys::NEW_TERMINAL, keys::CLOSE, keys::ADDRESS] {
        assert_eq!(says(&asked, &mut drawn, key), Vec::<String>::new());
    }
    assert_eq!((text(&drawn, HERE), text(&drawn, THERE)), ("onetwo".into(), String::new()));
}

/// `docs/window.md` names each key as it is.
#[test]
fn the_keys_are_written_down() {
    let docs = include_str!("../../../../../docs/window.md");
    for (key, says, _) in host::keys::ALL {
        let shown = key.shown();
        assert!(docs.contains(&format!("`{shown}`")) || docs.contains(&format!("``{shown} ``")), "{shown} ({says})");
    }
}

/// The display gets the whole window or goes, and comes back beside the chat. Nothing on it is lost, and no letter.
#[test]
fn the_display_takes_all_the_room_and_goes() {
    let mut drawn = as_it_runs(THERE);
    let shows = |drawn: &Runtime<App>| (drawn.find("chat").is_some(), drawn.find("tab-1").is_some());
    clicks(&mut drawn, &in_text_box(HERE));
    types(&mut drawn, "one");
    assert_eq!(shows(&drawn), (true, true));
    clicks(&mut drawn, "display-whole");
    assert_eq!(shows(&drawn), (false, true));
    clicks(&mut drawn, "show-chat");
    assert_eq!(shows(&drawn), (true, true));
    clicks(&mut drawn, "display-hide");
    assert_eq!(shows(&drawn), (true, false));
    types(&mut drawn, "two");
    assert_eq!(text(&drawn, HERE), "onetwo", "{:?}", has_keyboard(&drawn));
    clicks(&mut drawn, "show-display");
    assert_eq!(shows(&drawn), (true, true));
    // What the user opens brings it back.
    clicks(&mut drawn, "display-hide");
    shortcut(&mut drawn, host::keys::FILES);
    assert_eq!(shows(&drawn), (true, true));
    // A narrow window has its own button.
    drawn.set_viewport((700.0, 900.0), 1.0);
    frames(&mut drawn);
    assert!(drawn.find("display-whole").is_none());
}
