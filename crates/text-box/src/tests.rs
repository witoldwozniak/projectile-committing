//! Uses the text box like a person: with keys and clicks.

use std::collections::BTreeMap;

use host::{Beside, Done, Insert, Place, click, draw, words};
use look::Look;
use rune::{ClipboardContent, Ime, Key, KeyEvent, Mods, Runtime, TextEdit, Tx};
use types::agents::{PermissionMode, Place as Folder, Waiting, When};
use types::recordings::LIGHTHOUSE_COORDINATOR as SESSION;
use types::tracker::{self, Author, Change, Content, Project, ProjectState};
use types::{
    Command as Ask, Context, Item, Message, ModelChoice, Outcome, Profile, Prompt, Refusal, Session, Settings, Ticket,
    Update, UserMessage,
};

use crate::dictation::{self, Heard};
use crate::draft::Comes;
use crate::scenes::{HARBOR, Script, THREAD, Window, model, picture, queue_stopped, window, with};
use crate::{Attached, Chip, Draft, Kind, Picked, State, Written, commands};

const SIZE: (f32, f32) = (760.0, 700.0);
const CTRL: Mods = Mods { cmd: true, ctrl: true, ..Mods::NONE };
const CTRL_SHIFT: Mods = Mods { shift: true, ..CTRL };

type Drawn = Runtime<Window>;

fn on(window: Window) -> Drawn {
    let mut drawn = draw(window, SIZE, crate::scenes::draw);
    let session = here(&drawn);
    // The caret goes where a click puts it, and that is behind the text.
    let caret = drawn.state.part.draft(&session).unwrap().edit.range();
    click(&mut drawn, &format!("text-box-{session}/prompt"));
    change(&mut drawn, |draft| draft.edit.set_selection(caret.0, caret.1));
    drawn
}

const FRAME: f64 = 1.0 / 60.0;

fn here(drawn: &Drawn) -> String {
    let Place::Session(session) = &drawn.state.place else { unreachable!() };
    session.clone()
}

fn press_with(drawn: &mut Drawn, key: Key, mods: Mods) {
    drawn.key(KeyEvent { key, mods });
    drawn.frame(FRAME);
}

fn press(drawn: &mut Drawn, key: Key) {
    press_with(drawn, key, Mods::NONE);
}

fn type_in(drawn: &mut Drawn, text: &str) {
    for letter in text.chars() {
        press(drawn, Key::Text(letter.into()));
    }
}

fn text(drawn: &Drawn) -> String {
    draft(drawn).edit.text.clone()
}

fn draft(drawn: &Drawn) -> &Draft {
    drawn.state.part.draft(&here(drawn)).unwrap()
}

fn hear(drawn: &mut Drawn, update: Update) {
    drawn.update(|s, tx| {
        s.hear(update.clone());
        crate::hear(s, &update, tx);
    });
    drawn.frame(FRAME);
}

/// The window runs this before each frame.
fn poll(drawn: &mut Drawn) {
    drawn.update(|s, tx| _ = crate::poll(s, tx));
    drawn.frame(FRAME);
}

fn change(drawn: &mut Drawn, change: impl FnOnce(&mut Draft)) {
    let session = here(drawn);
    drawn.update(|s, _| change(s.part.draft_mut(&session).unwrap()));
    drawn.frame(FRAME);
}

/// The messages that wait beside the text box.
fn beside(drawn: &Drawn) -> Vec<String> {
    draft(drawn).waiting().map(|unsent| unsent.written.text.clone()).collect()
}

/// The rows above the text box moved, and stand still again.
fn settle(drawn: &mut Drawn) {
    poll(drawn);
    wait(drawn, 0.6);
}

/// What the harness was asked for, without the reading of lists.
fn asked(drawn: &Drawn) -> Vec<Ask> {
    let sent = drawn.state.done.iter().filter_map(|done| match done {
        Done::Sent(Ask::Catalog { .. } | Ask::Find { .. }) => None,
        Done::Sent(command) => Some(command.clone()),
        _ => None,
    });
    sent.collect()
}

/// The last message that was sent, and when the agent gets it.
fn sent(drawn: &Drawn) -> (Prompt, When) {
    match asked(drawn).last() {
        Some(Ask::Send { prompt, when, .. }) => (prompt.clone(), *when),
        other => panic!("no message was sent: {other:?}"),
    }
}

fn last(drawn: &Drawn) -> &Done {
    drawn.state.done.last().expect("something was done")
}

// Writing and sending

#[test]
fn enter_sends_and_shift_and_enter_starts_a_line() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "Zażółć gęślą jaźń");
    press_with(&mut drawn, Key::Enter, Mods::SHIFT);
    type_in(&mut drawn, "now");
    press(&mut drawn, Key::Enter);
    let (prompt, when) = sent(&drawn);
    assert_eq!((&*prompt.text, when), ("Zażółć gęślą jaźń\nnow", When::Now));
    assert_eq!((prompt.agent, prompt.model, prompt.permissions), (None, None, None), "nothing else was picked");
    assert_eq!(text(&drawn), "");
    press(&mut drawn, Key::Enter);
    assert_eq!(asked(&drawn).len(), 1, "nothing is no message");
}

#[test]
fn the_button_sends_too() {
    let mut drawn = on(with(Look::dark(), SESSION, "Hello"));
    click(&mut drawn, "send-ses_lighthouse");
    assert_eq!(sent(&drawn).0.text, "Hello");
}

/// Whatever is held for a letter made with AltGr or a compose key, it is written and does nothing else.
#[test]
fn letters_made_with_alt_gr_are_written() {
    let mut drawn = on(window(Look::dark(), SESSION));
    let alt_gr = Mods { alt: true, ..CTRL };
    for letter in ["ś", "ę", "ą", "đ", "€", "Ś"] {
        press_with(&mut drawn, Key::Text(letter.into()), Mods::NONE);
        press_with(&mut drawn, Key::Text(letter.into()), alt_gr);
    }
    assert_eq!(text(&drawn), "śśęęąąđđ€€ŚŚ");
    assert!(drawn.state.part.menu.is_none() && drawn.state.part.listening.is_none());
    assert_eq!(drawn.state.kept.len(), 0, "nothing was put aside");
}

#[test]
fn enter_belongs_to_the_input_method_while_it_makes_a_letter() {
    let mut drawn = on(with(Look::dark(), SESSION, "Said "));
    drawn.ime(Ime::Preedit("´".into(), None, Vec::new()));
    drawn.frame(FRAME);
    press_with(&mut drawn, Key::Enter, CTRL);
    assert_eq!(asked(&drawn), []);
    drawn.ime(Ime::Commit("é".into()));
    drawn.frame(FRAME);
    assert_eq!(text(&drawn), "Said é");
}

/// Some systems pass the keys on while the letter is made.
#[test]
fn no_key_does_anything_while_a_letter_is_made() {
    let mut stage = with(Look::dark(), HARBOR, "Said ");
    stage.part.draft_mut(HARBOR).unwrap().edit.ime(&Ime::Preedit("´".into(), None, Vec::new()));
    for (key, mods) in [(Key::Enter, CTRL), (Key::Escape, Mods::NONE), (Key::Command('s'), CTRL)] {
        let ev = KeyEvent { key, mods };
        assert!(!crate::submit::preview(&mut stage, HARBOR, &ev, &mut Tx::default()), "{ev:?}");
    }
    assert_eq!((stage.done.len(), stage.kept.len()), (0, 0));
}

#[test]
fn markdown_is_sent_as_it_was_typed() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "**bright** and `lamp.rs`");
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).0.text, "**bright** and `lamp.rs`");
}

#[test]
fn a_new_conversation_starts_with_the_default_of_its_project_or_of_the_app() {
    let new = "ses_new";
    let projects = BTreeMap::from([("/work/lighthouse".to_owned(), model("garden", "wide"))]);
    for (project_models, wanted) in [(projects, model("garden", "wide")), (BTreeMap::new(), model("harbor", "small"))] {
        let mut stage = window(Look::dark(), SESSION);
        stage.settings = Settings { project_models, model: Some(model("harbor", "small")), ..Settings::default() };
        let mut draft = Draft::new(new.into(), "/work/lighthouse".into());
        draft.edit = TextEdit::new("Hello");
        draft.pick.permissions = Some(PermissionMode::AcceptEdits);
        stage.part.insert(draft);
        stage.place = Place::Session(new.into());
        let mut drawn = on(stage);
        press(&mut drawn, Key::Enter);
        let asked = asked(&drawn);
        let [Ask::Start(start)] = &asked[..] else { panic!("{asked:?}") };
        assert_eq!((&*start.session, &start.place), (new, &Folder::Folder("/work/lighthouse".into())));
        assert_eq!((start.permissions, start.prompt.model.clone()), (Some(PermissionMode::AcceptEdits), Some(wanted)));
    }
}

#[test]
fn what_another_part_inserts_goes_behind_what_was_written() {
    let mut stage = with(Look::dark(), SESSION, "Is the lamp lit at dusk?");
    let tx = &mut Tx::default();
    let comment = Insert::Comment { path: "guide.md".into(), lines: (3, 4), text: "Which one?".into() };
    crate::insert(&mut stage, SESSION, comment, tx);
    crate::insert(&mut stage, SESSION, Insert::File("docs/guide.md".into()), tx);
    crate::insert(&mut stage, SESSION, Insert::Attachment(picture()), tx);
    let draft = stage.part.draft_mut(SESSION).unwrap();
    assert_eq!(draft.edit.text, "Is the lamp lit at dusk?\nguide.md:3-4: Which one?\n@guide.md ");
    let prompt = draft.post("msg_1".into(), Picked::default(), None).unwrap();
    assert!(prompt.text.ends_with("@docs/guide.md"), "{}", prompt.text);
    assert_eq!(prompt.files, [picture()]);
}

/// A thread that has no text box: the agent that reads it has to know which thread is meant, and in which folder.
#[test]
fn what_is_about_a_thread_begins_with_its_name() {
    let comment = || Insert::Comment { path: "guide.md".into(), lines: (3, 4), text: "Which one?".into() };
    let file = || Insert::File("docs/guide.md".into());
    let picture = || Insert::Attachment(picture());
    for (inserts, expected, notes) in [
        (vec![comment(), comment()], "Yes.\n@ guide.md:3-4: Which one?\n@ guide.md:3-4: Which one?", 2),
        (vec![Insert::Text("Look here.".into()), picture(), picture()], "Yes.\n@ Look here.", 1),
        (vec![picture()], "Yes.\n@ harbor.png", 1),
        (vec![file()], "Yes.\n@ docs/guide.md", 1),
    ] {
        let mut stage = with(Look::dark(), SESSION, "Yes.");
        for insert in inserts {
            crate::insert_about(&mut stage, SESSION, THREAD, insert, &mut Tx::default());
        }
        let name = format!("#{}", host::Host::name(&stage, THREAD));
        let written = stage.part.draft_mut(SESSION).unwrap().written();
        assert_eq!(written.text, expected.replace("@ ", &format!("{name} ")));
        assert!(written.chips.iter().all(|(.., chip)| *chip == Chip::Thread(THREAD.into())));
        assert_eq!(crate::notes_about(&stage, SESSION, THREAD), notes);
        assert_eq!(crate::notes_about(&stage, SESSION, "ses_other"), 0);
    }
}

/// Another window sent it, or this one before it was closed.
#[test]
fn a_message_that_was_sent_elsewhere_comes_back_with_its_files() {
    let mut drawn = on(window(Look::dark(), SESSION));
    let (session, message, text, files) = (SESSION.into(), "msg_other".into(), "Look".into(), vec![picture()]);
    let why = Refusal::Failed("no connection".into());
    hear(&mut drawn, Update::NotSent { session, message, text, files, why });
    assert_eq!(draft(&drawn).written(), Written { files: vec![picture().into()], ..Written::plain("Look") });
}

#[test]
fn a_message_that_was_not_sent_is_drawn_again() {
    let mut drawn = on(with(Look::dark(), SESSION, "Is the lamp lit at dusk?"));
    press(&mut drawn, Key::Enter);
    let prompt = sent(&drawn).0;
    let why = Refusal::Failed("no connection".into());
    let back =
        Update::NotSent { session: SESSION.into(), message: prompt.id, text: prompt.text, files: Vec::new(), why };
    hear(&mut drawn, back);
    assert!(words(&mut drawn).contains("Is the lamp lit at dusk?"));
}

/// The harness can refuse the command itself, such as one with files that it can't take. Then it names no message.
#[test]
fn a_message_that_is_refused_comes_back_with_everything() {
    let new = "ses_new";
    for session in [HARBOR, new] {
        let mut stage = window(Look::dark(), HARBOR);
        stage.part.insert(Draft::new(new.into(), "/work/lighthouse".into()));
        stage.place = Place::Session(session.into());
        let writes = stage.part.draft_mut(session).unwrap();
        writes.edit.insert_pill("file:docs/guide.md", "@guide.md");
        writes.attach(picture().into());
        let written = writes.written();
        let mut drawn = on(stage);
        press_with(&mut drawn, Key::Enter, CTRL);
        let ticket = Ticket(drawn.state.done.len() as u64);
        assert!(draft(&drawn).box_is_empty() && draft(&drawn).sending());
        hear(&mut drawn, Update::Refused { ticket, why: Refusal::NotSupported("not yet".into()) });
        let back = draft(&drawn);
        assert_eq!(back.written(), written);
        assert!(back.unsent() && !back.sending());
    }
}

/// The person can stop the agent before it reads a message that the harness has already.
#[test]
fn a_message_that_was_sent_can_still_come_back_with_everything() {
    let mut stage = window(Look::dark(), HARBOR);
    let writes = stage.part.draft_mut(HARBOR).unwrap();
    writes.edit.insert_pill("file:docs/guide.md", "@guide.md");
    writes.attach(picture().into());
    let written = writes.written();
    let mut drawn = on(stage);
    press_with(&mut drawn, Key::Enter, CTRL);
    let prompt = sent(&drawn).0;
    hear(&mut drawn, Update::Sent { session: HARBOR.into(), message: prompt.id.clone() });
    assert!(!draft(&drawn).sending() && draft(&drawn).unarrived().is_empty());
    // Other messages of the queue don't change that.
    let waiting = drawn.state.store.talk(HARBOR).unwrap().waiting.clone();
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting });
    let why = Refusal::Failed("You stopped it before the agent read it.".into());
    hear(
        &mut drawn,
        Update::NotSent { session: HARBOR.into(), message: prompt.id, text: prompt.text, files: Vec::new(), why },
    );
    assert_eq!(draft(&drawn).written(), written);
    assert!(draft(&drawn).problem.as_ref().is_some_and(|why| why.contains("You stopped it")));
}

/// What the person wrote or changed since then stays.
#[test]
fn what_was_put_in_can_be_taken_out_again() {
    let put = "Is the lamp\nlit at dusk?";
    for (before, change, wanted) in [
        ("", "", ""),
        ("", "\nMine", "Mine"),
        ("Mine", "", "Mine"),
        ("Mine", "\nMore", "Mine\nMore"),
        ("", " Yes.", "Is the lamp\nlit at dusk? Yes."),
        // The same words, as a part of other ones.
        ("Is the lamp\nlit at dusk?!", "", "Is the lamp\nlit at dusk?!"),
    ] {
        let mut drawn = on(window(Look::dark(), HARBOR));
        drawn.update(|s, tx| {
            let writes = s.part.draft_mut(HARBOR).unwrap();
            writes.edit.insert(before);
            writes.attach(picture().into());
            let inserts = [host::Insert::Text(put.into()), host::Insert::Attachment(picture())];
            inserts.iter().cloned().for_each(|insert| crate::insert(s, HARBOR, insert, tx));
            let edit = &mut s.part.draft_mut(HARBOR).unwrap().edit;
            edit.set_caret(edit.text.len());
            edit.insert(change);
            inserts.iter().for_each(|insert| crate::take_out(s, HARBOR, insert));
        });
        assert_eq!(text(&drawn), wanted, "{before:?} {change:?}");
        assert_eq!(draft(&drawn).files.len(), 1, "their own picture stays");
        type_in(&mut drawn, "x");
        assert_eq!(text(&drawn), format!("{wanted}x"), "they write on where they were");
    }
}

/// Its files can be large, so they aren't kept any longer than that.
#[test]
fn a_message_that_the_agent_has_read_is_let_go_of() {
    let mut drawn = on(window(Look::dark(), SESSION));
    let messages = drawn.state.store.talk(SESSION).unwrap().messages.clone();
    let reply = |message: &types::Message| matches!(message, types::Message::Reply(_));
    let last = messages.iter().rposition(reply).unwrap();
    let said = |message: &types::Message| match message {
        types::Message::User(said) => Some(said.id.clone()),
        _ => None,
    };
    let read = messages[..last].iter().rev().find_map(said).unwrap();
    change(&mut drawn, |draft| {
        for id in [&read, "msg_unread"] {
            draft.edit.insert_pill("file:docs/guide.md", "@guide.md");
            draft.post(id.to_string(), Default::default(), None);
        }
    });
    for id in [&read, "msg_unread"] {
        hear(&mut drawn, Update::Sent { session: SESSION.into(), message: id.into() });
    }
    assert_eq!(draft(&drawn).taken(), ["msg_unread"]);
}

/// However a command goes out, it never goes to the agent.
#[test]
fn an_own_command_is_never_a_message() {
    let ways: [fn(&mut Drawn); 3] = [
        |drawn| press(drawn, Key::Enter),
        |drawn| press_with(drawn, Key::Enter, CTRL),
        |drawn| click(drawn, &format!("send-{}", here(drawn))),
    ];
    for way in ways {
        for written in ["/stop", "/stop ", "  /stop"] {
            let mut drawn = on(window(Look::dark(), HARBOR));
            type_in(&mut drawn, written);
            way(&mut drawn);
            assert_eq!(asked(&drawn), [Ask::Stop { session: HARBOR.into() }], "{written:?}");
            assert_eq!(text(&drawn), "");
        }
        let mut stage = window(Look::dark(), SESSION);
        knows_project(&mut stage);
        let mut drawn = on(stage);
        type_in(&mut drawn, "/task Draw the map");
        way(&mut drawn);
        assert!(matches!(last(&drawn), Done::Saved(_)), "{:?}", last(&drawn));
        // What can't be done now is said, and stays to be changed.
        for written in ["/stop", "/remind tomorrow", "/clear the table"] {
            let mut drawn = on(window(Look::dark(), SESSION));
            type_in(&mut drawn, written);
            way(&mut drawn);
            // The list says it already when it shows.
            let said = matches!(drawn.state.done.last(), Some(Done::Said(_))) || words(&mut drawn).contains("Say when");
            assert!(said, "{written}: {:?}", drawn.state.done);
            assert_eq!((asked(&drawn).len(), text(&drawn).as_str()), (0, written));
        }
    }
}

#[test]
fn messages_that_came_back_can_be_sent_changed_and_thrown_away() {
    let mut drawn = on(with(Look::dark(), SESSION, "mine"));
    change(&mut drawn, |draft| {
        for text in ["one", "two", "three"] {
            draft.keep(Written::plain(text), "Your message wasn't sent: no connection".into());
        }
    });
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("Not sent") && said.contains("no connection") && !said.contains("Maybe"), "{said}");
    click(&mut drawn, "discard-ses_lighthouse-1");
    settle(&mut drawn);
    click(&mut drawn, "again-ses_lighthouse-0");
    assert_eq!(sent(&drawn).0.text, "one");
    assert_eq!((text(&drawn).as_str(), beside(&drawn)), ("mine", vec!["three".to_owned()]));
    settle(&mut drawn);
    click(&mut drawn, "edit-ses_lighthouse-2");
    assert_eq!((text(&drawn).as_str(), beside(&drawn)), ("three", vec!["mine".to_owned()]));
}

/// The row under the pointer is another one, or has other buttons, once the first click is done.
#[test]
fn a_double_click_does_only_one_thing() {
    let several = || {
        let mut drawn = on(with(Look::dark(), SESSION, "mine"));
        change(&mut drawn, |draft| {
            for text in ["one", "two", "three"] {
                draft.keep(Written::plain(text), "no connection".into());
            }
            draft.send("msg_maybe".into(), Written::plain("maybe"), Picked::default(), None);
            draft.give_back("msg_maybe", "maybe", &[], &Refusal::Unsure("no answer".into()));
        });
        settle(&mut drawn);
        drawn.frame(1.0);
        drawn
    };
    for button in ["discard", "again", "edit"] {
        for row in 0..4 {
            let mut drawn = several();
            let (x, y) = drawn.find(&format!("{button}-ses_lighthouse-{row}")).unwrap();
            for _ in 0..3 {
                drawn.pointer_down(x, y);
                drawn.pointer_up(x, y);
                drawn.frame(FRAME);
                wait(&mut drawn, 0.1);
            }
            let left = beside(&drawn).len();
            let sent = asked(&drawn).iter().filter(|ask| matches!(ask, Ask::Send { .. })).count();
            let wanted = match (button, row) {
                ("discard", _) => (3, 0),
                // It asks first.
                ("again", 3) => (4, 0),
                ("again", _) => (3, 1),
                // What was in the text box waits now.
                _ => (4, 0),
            };
            assert_eq!((left, sent), wanted, "{button} in row {row}");
        }
    }
}

/// The agent read the message above it at this moment, so another one stands under the pointer.
#[test]
fn a_click_right_after_the_queue_moved_does_nothing() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let mut waiting = drawn.state.store.talk(HARBOR).unwrap().waiting.clone();
    waiting.remove(0);
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting });
    poll(&mut drawn);
    for button in ["back", "move", "change"] {
        click(&mut drawn, &format!("{button}-ses_harbor-msg_3"));
    }
    assert_eq!((asked(&drawn), draft(&drawn).changing()), (vec![], None));
    settle(&mut drawn);
    click(&mut drawn, "back-ses_harbor-msg_3");
    assert_eq!(asked(&drawn), [Ask::Withdraw { session: HARBOR.into(), message: "msg_3".into() }]);
}

/// Nobody else has its words and its files. A message that this window holds back comes into the text box in the same way.
#[test]
fn what_is_removed_from_the_queue_comes_into_the_text_box() {
    let removed = |typed: &str| {
        let mut drawn = on(window(Look::dark(), HARBOR));
        let mut waiting = drawn.state.store.talk(HARBOR).unwrap().waiting.clone();
        let message = &mut waiting.iter_mut().find(|waiting| waiting.message.id == "msg_3").unwrap().message;
        (message.text, message.files) = ("Paint it red.".into(), vec![picture()]);
        hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting });
        settle(&mut drawn);
        if !typed.is_empty() {
            drawn.update(|s, _| s.part.draft_mut(HARBOR).unwrap().edit = TextEdit::new(typed));
        }
        click(&mut drawn, "back-ses_harbor-msg_3");
        assert_eq!(asked(&drawn).len(), 1);
        assert_eq!(draft(&drawn).edit.text, typed, "not before it is out of the queue");
        drawn
    };
    let mut drawn = removed("");
    hear(&mut drawn, Update::Done(Ticket(1)));
    let written = draft(&drawn).written();
    assert_eq!((&*written.text, written.files.len()), ("Paint it red.", 1));
    // What stands there stays, and it waits beside that.
    let mut drawn = removed("half a thought");
    hear(&mut drawn, Update::Done(Ticket(1)));
    assert_eq!(draft(&drawn).edit.text, "half a thought");
    let beside: Vec<_> = draft(&drawn).listed().iter().map(|unsent| unsent.written.clone()).collect();
    assert!(beside.iter().any(|written| written.text == "Paint it red." && written.files.len() == 1), "{beside:?}");
    // The agent has read it in this moment.
    let mut drawn = removed("");
    let why = Refusal::Failed("It isn't there.".into());
    hear(&mut drawn, Update::Refused { ticket: Ticket(1), why });
    assert_eq!(draft(&drawn).edit.text, "");
}

/// The keyboard stays on the arrow while the message moves.
#[test]
fn a_message_moves_as_often_as_its_arrow_is_pressed() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let mut waiting = drawn.state.store.talk(HARBOR).unwrap().waiting.clone();
    let mut third = waiting[1].clone();
    third.message.id = "msg_4".into();
    waiting.push(third);
    let queue = |waiting: &Vec<Waiting>| Update::Queue { session: HARBOR.into(), waiting: waiting.clone() };
    hear(&mut drawn, queue(&waiting));
    for wanted in [["msg_2", "msg_4", "msg_3"], ["msg_4", "msg_2", "msg_3"]] {
        poll(&mut drawn);
        click(&mut drawn, "up-ses_harbor-msg_4");
        let messages: Vec<String> = wanted.map(str::to_owned).into();
        assert_eq!(asked(&drawn).last(), Some(&Ask::Order { session: HARBOR.into(), messages }));
        waiting.sort_by_key(|waits| wanted.iter().position(|id| *id == waits.message.id));
        hear(&mut drawn, queue(&waiting));
    }
}

#[test]
fn what_was_thrown_away_can_be_taken_back_for_a_while() {
    let mut drawn = on(window(Look::dark(), SESSION));
    change(&mut drawn, |draft| {
        draft.edit.insert("mine");
        draft.keep(Written::plain("one"), "no connection".into());
        draft.keep(Written::plain("two"), "no connection".into());
    });
    settle(&mut drawn);
    click(&mut drawn, "discard-ses_lighthouse-0");
    settle(&mut drawn);
    assert_eq!((beside(&drawn), beside(&next_window(&drawn))), (vec!["two".to_owned()], vec![]));
    assert!(words(&mut drawn).contains("Discarded"));
    wait(&mut drawn, 5.0);
    click(&mut drawn, "undo-ses_lighthouse-0");
    assert_eq!(beside(&drawn), ["one", "two"], "in its old place");
    settle(&mut drawn);
    click(&mut drawn, "discard-ses_lighthouse-0");
    settle(&mut drawn);
    wait(&mut drawn, 10.0);
    assert!(drawn.find("undo-ses_lighthouse-0").is_none() && !words(&mut drawn).contains("Discarded"));
}

/// Nobody confirmed it, so it goes out again only when the person says so knowing that.
#[test]
fn a_message_that_may_have_arrived_is_not_sent_twice_by_accident() {
    for (look, width) in [(Look::dark(), 340.0), (Look::dark().for_touch(), 390.0)] {
        let long = "Then look at the harbor wall, the crane and the two boats that came in with the last tide";
        let mut drawn = draw(with(look, SESSION, long), (width, 700.0), crate::scenes::draw);
        poll(&mut drawn);
        click(&mut drawn, "send-ses_lighthouse");
        let id = sent(&drawn).0.id;
        let back = |id: &str| Update::NotSent {
            session: SESSION.into(),
            message: id.into(),
            text: long.into(),
            files: Vec::new(),
            why: Refusal::Unsure("no answer".into()),
        };
        hear(&mut drawn, back(&id));
        settle(&mut drawn);
        drawn.frame(1.0);
        let said = words(&mut drawn);
        assert!(said.contains("Maybe sent") && !said.contains("Not sent") && text(&drawn).is_empty(), "{said}");
        // The whole reason is there to be read, whatever the width.
        let tree = drawn.accessibility_tree();
        let mut nodes = tree.nodes.iter().map(|(_, node)| node);
        let why = nodes.find(|node| {
            node.value().or(node.label()).is_some_and(|words| words.starts_with("It isn't known whether this was sent"))
        });
        let bounds = why.expect("the reason is drawn").bounds().unwrap();
        assert!(bounds.x1 - bounds.x0 > width as f64 * 0.7 && bounds.x1 <= width as f64, "{bounds:?}");
        assert!(bounds.y1 - bounds.y0 > 25.0, "it has several lines: {bounds:?}");

        let count = |drawn: &Drawn| asked(drawn).iter().filter(|ask| matches!(ask, Ask::Send { .. })).count();
        click(&mut drawn, "again-ses_lighthouse-0");
        settle(&mut drawn);
        assert!(words(&mut drawn).contains("would get it twice") && count(&drawn) == 1);
        click(&mut drawn, "not-ses_lighthouse-0");
        settle(&mut drawn);
        click(&mut drawn, "again-ses_lighthouse-0");
        settle(&mut drawn);
        click(&mut drawn, "again-ses_lighthouse-0");
        assert_eq!((count(&drawn), beside(&drawn).len()), (2, 0));

        // The harness has the second one after all.
        let id = sent(&drawn).0.id;
        hear(&mut drawn, back(&id));
        assert_eq!(beside(&drawn).len(), 1);
        hear(&mut drawn, Update::Message { session: SESSION.into(), message: Box::new(says(&id, long)) });
        assert!(beside(&drawn).is_empty());
    }
}

/// Each keeps the command that it begins with.
#[test]
fn a_second_message_that_comes_back_still_runs_its_command() {
    let mut drawn = on(window(Look::dark(), SESSION));
    for written in ["one", "/init now"] {
        type_in(&mut drawn, written);
        press(&mut drawn, Key::Enter);
    }
    let ids = asked(&drawn).into_iter().map(|ask| match ask {
        Ask::Send { prompt, .. } => prompt.id,
        other => panic!("{other:?}"),
    });
    for message in ids.collect::<Vec<_>>() {
        let why = Refusal::Failed("no connection".into());
        hear(
            &mut drawn,
            Update::NotSent { session: SESSION.into(), message, text: "?".into(), files: Vec::new(), why },
        );
    }
    settle(&mut drawn);
    click(&mut drawn, "again-ses_lighthouse-0");
    let prompt = sent(&drawn).0;
    assert_eq!((prompt.shortcut.as_deref(), &*prompt.text), (Some("command:init"), "now"));
}

#[test]
fn a_message_waits_for_the_files_that_are_read() {
    let mut drawn = on(with(Look::dark(), SESSION, "See"));
    drawn.update(|s, _| {
        // One that never ends.
        s.part.reading = crate::files::Reading::stuck(SESSION);
    });
    press(&mut drawn, Key::Enter);
    assert_eq!((asked(&drawn).len(), text(&drawn).as_str()), (0, "See"));
    assert!(matches!(last(&drawn), Done::Said(why) if why.contains("still being read")));
}

/// Rune leaves the picture out, and only says that there was one.
#[test]
fn a_picture_that_is_too_large_to_paste_is_said_to_be() {
    for (text, offered, says) in [
        ("", "image/png", Some("This picture is too large to paste. Save it as a file and add that.")),
        ("", "image/avif", Some("This kind of picture can't be pasted. Save it as a file and add that.")),
        ("A table", "image/png", None),
        ("", "application/x-lamp", None),
    ] {
        let mut drawn = on(window(Look::dark(), HARBOR));
        drawn.paste_content(ClipboardContent::new(text).with_offered_types(vec![offered.into()]));
        drawn.frame(FRAME);
        let said = drawn.state.done.iter().find_map(|done| match done {
            Done::Said(why) => Some(why.as_str()),
            _ => None,
        });
        assert_eq!(said, says, "{offered}");
        assert_eq!(self::text(&drawn), text, "{offered}");
    }
}

#[test]
fn a_change_takes_no_files_and_says_so() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    click(&mut drawn, "change-ses_harbor-msg_3");
    let picture = rune::ClipboardImage::from_rgba(1, 1, &[1, 2, 3, 255]).unwrap();
    drawn.paste_content(ClipboardContent::new("").with_image(picture));
    drawn.frame(FRAME);
    assert!(matches!(last(&drawn), Done::Said(why) if why.contains("can't be added")));
    press(&mut drawn, Key::Escape);
    assert!(draft(&drawn).is_empty());
}

// Steering and the queue

#[test]
fn enter_does_what_the_setting_says_and_ctrl_and_enter_the_other() {
    use When::{Now, Queued};
    for (enter, mods, wanted) in
        [(Now, Mods::NONE, Now), (Now, CTRL, Queued), (Queued, Mods::NONE, Queued), (Queued, CTRL, Now)]
    {
        let mut stage = with(Look::dark(), HARBOR, "And paint it red.");
        stage.settings.enter = enter;
        let mut empty = with(Look::dark(), HARBOR, "");
        empty.settings.enter = enter;
        let shown = |drawn: &Drawn, words: &str| {
            drawn.elements().iter().any(|element| element.text.as_deref().is_some_and(|text| text.contains(words)))
        };
        let mut empty = on(empty);
        let (steers, queues) = ("send now", "send when it's done");
        let (first, second) = if enter == Now { (steers, queues) } else { (queues, steers) };
        assert!(shown(&empty, &format!("Message #The harbor (Enter: {first}, Ctrl+Enter: {second})")));
        assert!(!words(&mut empty).contains("Enter: "), "the name of the box stays short");
        click(&mut empty, "text-box-ses_harbor/prompt");
        type_in(&mut empty, "H");
        assert_eq!(text(&empty), "H", "the words in the empty box take no click");
        let mut drawn = on(stage);
        assert!(!shown(&drawn, "Enter: "), "the buttons say it now");
        press_with(&mut drawn, Key::Enter, mods);
        assert_eq!(sent(&drawn).1, wanted, "Enter is set to {enter:?}, held: {mods:?}");
    }
}

#[test]
fn a_finger_can_do_what_the_keys_do() {
    let mut drawn = on(with(Look::dark(), HARBOR, "And paint it red."));
    click(&mut drawn, "other-ses_harbor");
    assert_eq!(sent(&drawn).1, When::Queued);
    // Leaving a change.
    click(&mut drawn, "change-ses_harbor-msg_3");
    click(&mut drawn, "other-ses_harbor");
    assert!(draft(&drawn).box_is_empty() && draft(&drawn).changing().is_none());
    // Throwing a dictation away.
    click(&mut drawn, "dictate-ses_harbor");
    hears(&mut drawn, Heard::SoFar("light it".into()));
    click(&mut drawn, "other-ses_harbor");
    assert!(draft(&drawn).box_is_empty() && drawn.state.part.listening.is_none());
    // Making room.
    click(&mut drawn, "full-ses_harbor");
    pick(&mut drawn, "compact");
    assert_eq!(asked(&drawn).last(), Some(&Ask::Compact { session: HARBOR.into() }));

    let mut drawn = on(window(Look::dark(), SESSION));
    let (id, said) = commands::messages(&drawn.state, SESSION)[0];
    let (id, said) = (id.to_owned(), said.to_owned());
    click(&mut drawn, "add-ses_lighthouse");
    pick(&mut drawn, "earlier");
    pick(&mut drawn, &id);
    assert_eq!(text(&drawn), said);
}

#[test]
fn nothing_is_queued_behind_an_agent_that_does_not_work() {
    let mut stage = with(Look::dark(), SESSION, "Hello");
    stage.settings.enter = When::Queued;
    let mut drawn = on(stage);
    assert!(!words(&mut drawn).contains("Ctrl+Enter"));
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).1, When::Now);
}

#[test]
fn a_message_that_waits_can_be_sent_now_moved_and_taken_back() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let session = HARBOR.to_owned();
    click(&mut drawn, "move-ses_harbor-msg_3");
    click(&mut drawn, "move-ses_harbor-msg_2");
    click(&mut drawn, "up-ses_harbor-msg_3");
    click(&mut drawn, "down-ses_harbor-msg_2");
    click(&mut drawn, "back-ses_harbor-msg_2");
    let messages = vec!["msg_3".to_owned(), "msg_2".to_owned()];
    let wanted = [
        Ask::Move { session: session.clone(), message: "msg_3".into(), when: When::Now },
        Ask::Move { session: session.clone(), message: "msg_2".into(), when: When::Queued },
        Ask::Order { session: session.clone(), messages: messages.clone() },
        Ask::Order { session: session.clone(), messages },
        Ask::Withdraw { session, message: "msg_2".into() },
    ];
    assert_eq!(asked(&drawn), wanted);
}

#[test]
fn a_message_that_waits_can_be_changed() {
    let mut drawn = on(with(Look::dark(), HARBOR, "half a thought"));
    click(&mut drawn, "change-ses_harbor-msg_3");
    assert_eq!(text(&drawn), "Then the crane.");
    type_in(&mut drawn, " Soon.");
    press(&mut drawn, Key::Enter);
    let rewrite =
        Ask::Rewrite { session: HARBOR.into(), message: "msg_3".into(), text: "Then the crane. Soon.".into() };
    assert_eq!(asked(&drawn), [rewrite]);
    assert_eq!(text(&drawn), "half a thought", "what was there comes back");

    let ticket = Ticket(drawn.state.done.len() as u64);
    hear(&mut drawn, Update::Refused { ticket, why: Refusal::Failed("no".into()) });
    assert_eq!(text(&drawn), "half a thought");
    assert_eq!(beside(&drawn), ["Then the crane. Soon."], "a change that failed isn't lost");
}

/// The turn of the harbor ends like this. `empty`: the agent has read all that waited.
fn turn_ends(drawn: &mut Drawn, outcome: Outcome, empty: bool) {
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    if empty {
        hear(drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
    }
    drawn.state.now += 60_000;
    let idle = Some(drawn.state.now);
    hear(drawn, Update::Session(Box::new(Session { outcome: Some(outcome), idle, ..known })));
    hear(drawn, Update::Works { session: HARBOR.into(), works: false });
    poll(drawn);
}

fn works(drawn: &mut Drawn) {
    hear(drawn, Update::Works { session: HARBOR.into(), works: true });
    poll(drawn);
}

/// Writes `text` for the agent of the harbor, which works, and queues it with what is picked.
fn queues(drawn: &mut Drawn, written: &str) {
    type_in(drawn, written);
    press_with(drawn, Key::Enter, CTRL);
}

/// The ids and the texts of those that are kept here.
fn kept_here(drawn: &Drawn) -> Vec<(String, String)> {
    draft(drawn).later().iter().map(|later| (later.id.clone(), later.written.text.clone())).collect()
}

fn texts(drawn: &Drawn) -> Vec<String> {
    kept_here(drawn).into_iter().map(|(_, text)| text).collect()
}

fn on_harbor_with(model: ModelChoice) -> Drawn {
    let mut drawn = on(window(Look::dark(), HARBOR));
    works(&mut drawn);
    change(&mut drawn, |draft| draft.pick.model = Some(model));
    drawn
}

/// Somebody stopped the agent before its turn began. Then the session still tells of the turn before, which ended well.
#[test]
fn a_kept_message_waits_until_it_is_certain_how_the_turn_ended() {
    const DAY: types::Time = 24 * 60 * 60 * 1000;
    let ends = [Outcome::Stopped, Outcome::Succeeded].map(|outcome| [-DAY, 0, DAY].map(|clock| (outcome, clock)));
    // The clock of the server is that much ahead of the one here.
    for (outcome, clock) in ends.into_iter().flatten() {
        let mut drawn = on(window(Look::dark(), HARBOR));
        let known = drawn.state.store.session(HARBOR).unwrap().clone();
        let runs = |outcome, idle| {
            Update::Session(Box::new(Session { outcome: Some(outcome), idle, halted: None, ..known.clone() }))
        };
        let before = drawn.state.now + clock;
        hear(&mut drawn, runs(Outcome::Succeeded, Some(before)));
        hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
        works(&mut drawn);
        change(&mut drawn, |draft| draft.pick.model = Some(model("garden", "wide")));
        queues(&mut drawn, "one");
        hear(&mut drawn, Update::Works { session: HARBOR.into(), works: false });
        wait(&mut drawn, 5.0);
        assert_eq!(asked(&drawn).len(), 0, "no turn ended since");
        let goes = outcome == Outcome::Succeeded;
        hear(&mut drawn, runs(outcome, Some(before + 1)));
        poll(&mut drawn);
        assert_eq!(asked(&drawn).len(), usize::from(goes), "{outcome:?}");
    }
}

/// The harness would change the model in the middle of the work that goes on.
#[test]
fn a_message_with_another_model_waits_here_until_the_turn_is_over() {
    let wide = model("garden", "wide");
    let mut drawn = on_harbor_with(wide.clone());
    queues(&mut drawn, "one");
    change(&mut drawn, |draft| draft.pick = Picked::default());
    // One without another choice waits behind it.
    queues(&mut drawn, "two");
    assert_eq!((asked(&drawn).len(), texts(&drawn)), (0, vec!["one".to_owned(), "two".to_owned()]));
    let shown = words(&mut drawn);
    assert!(shown.contains("4 queued messages"), "{shown}");
    assert!(shown.contains("Sent when the agent is done, with Wide"), "{shown}");
    assert!(!draft(&drawn).unsent(), "nothing is wrong with it");
    // The agent still has to read others.
    turn_ends(&mut drawn, Outcome::Succeeded, false);
    assert_eq!(asked(&drawn).len(), 0);
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    let (prompt, when) = sent(&drawn);
    assert_eq!((&*prompt.text, prompt.model, when), ("one", Some(wide), When::Now));
    // The next one waits for the turn of this one, also until the harness says that it begins.
    poll(&mut drawn);
    assert_eq!(asked(&drawn).len(), 1);
    works(&mut drawn);
    let id = sent(&drawn).0.id;
    hear(&mut drawn, Update::Sent { session: HARBOR.into(), message: id });
    poll(&mut drawn);
    assert_eq!((asked(&drawn).len(), texts(&drawn)), (1, vec!["two".to_owned()]));
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    let prompt = sent(&drawn).0;
    let large = ModelChoice { effort: Some("high".into()), ..model("harbor", "large") };
    assert_eq!((&*prompt.text, prompt.model, texts(&drawn).len()), ("two", Some(large), 0));
}

/// What was picked for it is from before the conversation was the main channel, where only the Coordinator answers.
#[test]
fn a_message_that_waited_does_not_take_the_main_channel_from_the_coordinator() {
    for leads in [false, true] {
        let mut drawn = on(window(Look::dark(), HARBOR));
        works(&mut drawn);
        change(&mut drawn, |draft| draft.pick.agent = Some("plan".into()));
        queues(&mut drawn, "one");
        change(&mut drawn, |draft| draft.pick = Picked::default());
        if leads {
            let store = &drawn.state.store;
            let known = store.session(HARBOR).unwrap().clone();
            let (agent, directory) = (Some(types::COORDINATOR.to_owned()), store.home(HARBOR).unwrap().to_owned());
            hear(&mut drawn, Update::Session(Box::new(Session { agent, directory, ..known })));
        }
        turn_ends(&mut drawn, Outcome::Succeeded, true);
        assert_eq!(sent(&drawn).0.agent.as_deref(), (!leads).then_some("plan"));
    }
}

/// The harness has message `prompt`, and the session runs with what it brought.
fn takes_on(drawn: &mut Drawn, prompt: &Prompt) {
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    let runs = Session {
        model: prompt.model.clone().or(known.model.clone()),
        permissions: prompt.permissions.or(known.permissions),
        ..known
    };
    hear(drawn, Update::Session(Box::new(runs)));
    works(drawn);
    hear(drawn, Update::Sent { session: HARBOR.into(), message: prompt.id.clone() });
}

/// Each goes out as the buttons showed it, whatever those before it changed.
#[test]
fn a_kept_message_never_takes_over_the_rights_of_the_one_before_it() {
    use PermissionMode::{AskFirst, FullAccess};
    let mut drawn = on(window(Look::dark(), HARBOR));
    works(&mut drawn);
    let picks = |drawn: &mut Drawn, mode| {
        drawn.update(|s, _| crate::choice::pick(s, HARBOR, |pick| pick.permissions = Some(mode)));
        drawn.frame(FRAME);
    };
    let shows = |drawn: &Drawn| crate::choice(&drawn.state, HARBOR).permissions;
    picks(&mut drawn, FullAccess);
    queues(&mut drawn, "one");
    picks(&mut drawn, AskFirst);
    queues(&mut drawn, "two");
    type_in(&mut drawn, "three");
    assert_eq!(
        draft(&drawn).later().iter().map(|later| later.pick.permissions).collect::<Vec<_>>(),
        [Some(FullAccess), Some(AskFirst)]
    );
    for (text, mode) in [("one", FullAccess), ("two", AskFirst)] {
        turn_ends(&mut drawn, Outcome::Succeeded, true);
        let prompt = sent(&drawn).0;
        assert_eq!((&*prompt.text, prompt.permissions), (text, Some(mode)));
        takes_on(&mut drawn, &prompt);
        assert_eq!(shows(&drawn), Some(AskFirst), "what was picked last holds in the text box");
    }
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    click(&mut drawn, "send-ses_harbor");
    let known = drawn.state.store.session(HARBOR).unwrap().permissions;
    let prompt = sent(&drawn).0;
    assert_eq!((&*prompt.text, prompt.permissions.or(known)), ("three", Some(AskFirst)));
}

/// A session that follows the settings of the harness can't be told to do so again.
#[test]
fn a_message_as_set_up_asks_first_behind_one_with_more_rights() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    hear(&mut drawn, Update::Session(Box::new(Session { permissions: None, ..known })));
    works(&mut drawn);
    change(&mut drawn, |draft| {
        let full = Picked { permissions: Some(PermissionMode::FullAccess), ..Picked::default() };
        draft.send_later(Written::plain("one"), full, Picked::default());
    });
    queues(&mut drawn, "two");
    let later = draft(&drawn).later();
    assert_eq!(later[1].pick.permissions, Some(PermissionMode::AskFirst));
    assert_eq!(draft(&drawn).pick.permissions, Some(PermissionMode::AskFirst));
}

/// The harbor follows the settings of the harness, and its agent works.
fn on_harbor_as_set_up() -> Drawn {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    hear(&mut drawn, Update::Session(Box::new(Session { permissions: None, ..known })));
    // The rows of these messages would be out of sight below others.
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
    works(&mut drawn);
    change(&mut drawn, |draft| draft.pick.model = Some(model("garden", "wide")));
    drawn
}

/// Otherwise the conversation would get the model as its own, and not follow its agent or the default any more.
#[test]
fn a_kept_message_takes_no_model_along_that_nobody_chose() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    hear(&mut drawn, Update::Session(Box::new(Session { model: None, ..known })));
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
    works(&mut drawn);
    assert!(words(&mut drawn).contains("Large, Harbor Max (default)"));
    // Other rights wait for the end of the turn.
    change(&mut drawn, |draft| draft.pick.permissions = Some(PermissionMode::FullAccess));
    queues(&mut drawn, "kept");
    let kept = draft(&drawn).later()[0].pick.clone();
    assert_eq!((kept.model, kept.permissions), (None, Some(PermissionMode::FullAccess)));
    assert_eq!(draft(&drawn).pick.model, None);
    assert!(words(&mut drawn).contains("Large, Harbor Max (default)"), "the button goes on saying whose it is");
    // One that was chosen goes along as before.
    change(&mut drawn, |draft| draft.pick.model = Some(model("garden", "wide")));
    queues(&mut drawn, "chosen");
    assert_eq!(draft(&drawn).later()[1].pick.model, Some(model("garden", "wide")));
}

/// It would run with the rights of the one that goes out before it now.
#[test]
fn a_message_as_set_up_asks_first_when_another_is_moved_before_it() {
    // Moving either of the two does it.
    for up in [true, false] {
        let mut drawn = on_harbor_as_set_up();
        queues(&mut drawn, "as set up");
        change(&mut drawn, |draft| draft.pick.permissions = Some(PermissionMode::FullAccess));
        queues(&mut drawn, "full");
        assert_eq!(draft(&drawn).later()[0].pick.permissions, None, "nothing before it names a mode");
        assert!(!words(&mut drawn).contains("Ask first"));
        let id = kept_here(&drawn)[usize::from(up)].0.clone();
        let button = if up { "up" } else { "down" };
        settle(&mut drawn);
        drawn.frame(1.0);
        click(&mut drawn, &format!("{button}-ses_harbor-{id}"));
        assert_eq!(texts(&drawn), ["full", "as set up"]);
        assert!(words(&mut drawn).contains("Ask first"), "its row says so before it goes out");
        for (text, mode) in [("full", PermissionMode::FullAccess), ("as set up", PermissionMode::AskFirst)] {
            turn_ends(&mut drawn, Outcome::Succeeded, true);
            let prompt = sent(&drawn).0;
            assert_eq!((&*prompt.text, prompt.permissions), (text, Some(mode)));
            takes_on(&mut drawn, &prompt);
        }
    }
}

/// The conversation gets more rights from a message that was sent meanwhile, here or in another window.
#[test]
fn a_message_as_set_up_asks_first_when_the_conversation_gets_more_rights() {
    for here in [true, false] {
        let mut drawn = on_harbor_as_set_up();
        queues(&mut drawn, "as set up");
        turn_ends(&mut drawn, Outcome::Stopped, true);
        if here {
            change(&mut drawn, |draft| draft.pick.permissions = Some(PermissionMode::FullAccess));
            type_in(&mut drawn, "full");
            press(&mut drawn, Key::Enter);
            let prompt = sent(&drawn).0;
            assert_eq!((&*prompt.text, prompt.permissions), ("full", Some(PermissionMode::FullAccess)));
            assert!(words(&mut drawn).contains("Ask first"), "its row says so at once");
            takes_on(&mut drawn, &prompt);
        } else {
            let known = drawn.state.store.session(HARBOR).unwrap().clone();
            let permissions = Some(PermissionMode::FullAccess);
            hear(&mut drawn, Update::Session(Box::new(Session { permissions, ..known })));
            works(&mut drawn);
            assert!(words(&mut drawn).contains("Ask first"), "its row says so");
        }
        turn_ends(&mut drawn, Outcome::Succeeded, true);
        let prompt = sent(&drawn).0;
        assert_eq!((&*prompt.text, prompt.permissions), ("as set up", Some(PermissionMode::AskFirst)));
    }
}

#[test]
fn a_message_as_set_up_stays_so_while_nothing_names_a_mode() {
    let mut drawn = on_harbor_as_set_up();
    queues(&mut drawn, "one");
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    let prompt = sent(&drawn).0;
    assert_eq!((&*prompt.text, prompt.permissions), ("one", None));
}

/// The words that still come would go into the text box, with all that were said before.
#[test]
fn a_kept_message_stays_while_somebody_speaks_into_it() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
    queues(&mut drawn, "one");
    let id = kept_here(&drawn)[0].0.clone();
    settle(&mut drawn);
    drawn.frame(1.0);
    click(&mut drawn, &format!("change-ses_harbor-{id}"));
    click(&mut drawn, "dictate-ses_harbor");
    settle(&mut drawn);
    click(&mut drawn, &format!("back-ses_harbor-{id}"));
    assert_eq!((texts(&drawn), text(&drawn).as_str()), (vec!["one".to_owned()], "one"));
    assert!(matches!(last(&drawn), Done::Said(why) if why.contains("dictation")), "{:?}", last(&drawn));
}

#[test]
fn go_on_leaves_a_message_alone_that_is_being_changed() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    turn_ends(&mut drawn, Outcome::Stopped, true);
    let id = kept_here(&drawn)[0].0.clone();
    settle(&mut drawn);
    drawn.frame(1.0);
    click(&mut drawn, &format!("change-ses_harbor-{id}"));
    type_in(&mut drawn, " more");
    click(&mut drawn, "go-on-ses_harbor");
    assert_eq!((asked(&drawn).len(), text(&drawn).as_str()), (0, "one more"));
    assert!(matches!(last(&drawn), Done::Said(why) if why.contains("Finish editing")));
    // Even when something else takes it out, the change goes with it.
    let id = kept_here(&drawn)[0].0.clone();
    change(&mut drawn, |draft| assert_eq!(draft.take_later(&id).unwrap().written.text, "one more"));
}

#[test]
fn go_on_does_nothing_when_the_agent_works_again() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    turn_ends(&mut drawn, Outcome::Stopped, true);
    works(&mut drawn);
    drawn.update(|s, tx| crate::submit::go_on(s, HARBOR, tx));
    assert_eq!((asked(&drawn).len(), texts(&drawn).len()), (0, 1));
}

/// The harness didn't get it, and the conversation runs with more rights than were picked for it.
#[test]
fn a_kept_message_that_comes_back_still_has_its_choice() {
    for (why, before) in [("Failed", false), ("Unsure", false), ("Failed", true)] {
        let mut drawn = on(window(Look::dark(), HARBOR));
        let known = drawn.state.store.session(HARBOR).unwrap().clone();
        let full = Some(PermissionMode::FullAccess);
        hear(&mut drawn, Update::Session(Box::new(Session { permissions: full, ..known })));
        works(&mut drawn);
        change(&mut drawn, |draft| draft.pick.permissions = Some(PermissionMode::AskFirst));
        queues(&mut drawn, "one");
        turn_ends(&mut drawn, Outcome::Succeeded, true);
        let prompt = sent(&drawn).0;
        // Somebody picks what the session runs with.
        change(&mut drawn, |draft| draft.pick = Picked::default());
        if before {
            hear(&mut drawn, Update::Sent { session: HARBOR.into(), message: prompt.id.clone() });
        }
        let refusal = if why == "Failed" { Refusal::Failed("no".into()) } else { Refusal::Unsure("no".into()) };
        let (message, files) = (prompt.id.clone(), Vec::new());
        hear(&mut drawn, Update::NotSent { session: HARBOR.into(), message, text: "one".into(), files, why: refusal });
        assert_eq!((text(&drawn).as_str(), beside(&drawn)), ("", vec!["one".to_owned()]));
        assert_eq!(draft(&drawn).listed()[0].pick.permissions, Some(PermissionMode::AskFirst));
        assert!(words(&mut drawn).contains("Ask first"));
    }
}

/// The next window lists it, and sending it again from there mustn't give it other rights.
#[test]
fn a_kept_message_on_its_way_keeps_its_choice_when_the_window_closes() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    change(&mut drawn, |draft| draft.pick.permissions = Some(PermissionMode::AskFirst));
    queues(&mut drawn, "one");
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    assert_eq!(sent(&drawn).0.text, "one");
    let mut next = Draft::new(HARBOR.into(), String::new());
    next.load(draft(&drawn).to_save().unwrap(), Comes::First);
    let pick = &next.listed()[0].pick;
    assert_eq!(pick.model, Some(model("garden", "wide")));
    assert_eq!(pick.permissions, Some(PermissionMode::AskFirst));
}

/// The question stood there until the turn was over.
#[test]
fn send_it_now_after_the_turn_goes_out_with_the_choice() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    type_in(&mut drawn, "one");
    press(&mut drawn, Key::Enter);
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    settle(&mut drawn);
    click(&mut drawn, "pick-ses_harbor-now");
    let prompt = sent(&drawn).0;
    assert_eq!((&*prompt.text, prompt.model), ("one", Some(model("garden", "wide"))));
}

/// The turn can end well just as somebody stops it. Whoever pressed Stop doesn't want the agent to start again.
#[test]
fn nothing_goes_out_by_itself_after_the_person_stopped_the_agent() {
    for how in ["Escape", "button", "/stop"] {
        for goes_on in [true, false] {
            let mut drawn = on_harbor_with(model("garden", "wide"));
            hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
            queues(&mut drawn, "one");
            match how {
                "Escape" => press(&mut drawn, Key::Escape),
                "button" => click(&mut drawn, "stop-ses_harbor"),
                _ => {
                    type_in(&mut drawn, "/stop ");
                    press(&mut drawn, Key::Enter);
                }
            }
            assert_eq!(asked(&drawn), [Ask::Stop { session: HARBOR.into() }], "{how}");
            turn_ends(&mut drawn, Outcome::Succeeded, true);
            wait(&mut drawn, 5.0);
            assert_eq!((asked(&drawn).len(), texts(&drawn).len()), (1, 1), "{how}");
            if goes_on {
                drawn.frame(1.0);
                click(&mut drawn, "go-on-ses_harbor");
            } else {
                // Or something else is sent, and the kept one follows it.
                change(&mut drawn, |draft| draft.pick = Picked::default());
                click(&mut drawn, "text-box-ses_harbor/prompt");
                type_in(&mut drawn, "two");
                press(&mut drawn, Key::Enter);
                let prompt = sent(&drawn).0;
                assert_eq!((&*prompt.text, texts(&drawn).len()), ("two", 1));
                takes_on(&mut drawn, &prompt);
                turn_ends(&mut drawn, Outcome::Succeeded, true);
            }
            assert_eq!((&*sent(&drawn).0.text, texts(&drawn).len()), ("one", 0), "{how}");
        }
    }
}

/// The harness has a message too, so it is the harness that goes on.
#[test]
fn a_kept_message_follows_what_the_harness_goes_on_with_after_a_stop() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    press(&mut drawn, Key::Escape);
    turn_ends(&mut drawn, Outcome::Stopped, false);
    drawn.update(|s, tx| crate::submit::go_on(s, HARBOR, tx));
    assert!(matches!(asked(&drawn).last(), Some(Ask::GoOn { .. })), "{:?}", asked(&drawn));
    works(&mut drawn);
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    assert_eq!((&*sent(&drawn).0.text, texts(&drawn).len()), ("one", 0));
}

/// The store knows the session already when this part hears that the agent works.
#[test]
fn an_end_that_was_known_before_is_not_the_end_of_this_turn() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    let ended = Session { outcome: Some(Outcome::Succeeded), idle: Some(7), halted: None, ..known };
    let session = || HARBOR.to_owned();
    drawn.update(|s, _| {
        s.hear(Update::Session(Box::new(ended)));
        s.hear(Update::Queue { session: session(), waiting: Vec::new() });
    });
    works(&mut drawn);
    change(&mut drawn, |draft| draft.pick.model = Some(model("garden", "wide")));
    queues(&mut drawn, "one");
    hear(&mut drawn, Update::Works { session: session(), works: false });
    wait(&mut drawn, 5.0);
    assert_eq!((asked(&drawn).len(), texts(&drawn).len()), (0, 1));
}

/// Only that one flies from there to its place in the conversation.
#[test]
fn the_window_hears_whether_a_message_came_out_of_the_field() {
    let from_field = |drawn: &Drawn| {
        let (id, from_field) = drawn.state.part.went.last().unwrap();
        assert_eq!(*id, sent(drawn).0.id);
        *from_field
    };
    let mut drawn = on(window(Look::dark(), HARBOR));
    type_in(&mut drawn, "Enter");
    press(&mut drawn, Key::Enter);
    assert!(from_field(&drawn));
    // The answers to the question whether it waits: now, and when the turn is over by then.
    for ends in [false, true] {
        let mut drawn = on_harbor_with(model("garden", "wide"));
        type_in(&mut drawn, "now");
        if ends {
            turn_ends(&mut drawn, Outcome::Succeeded, true);
        }
        drawn.update(|s, tx| crate::submit::steer(s, HARBOR, true, tx));
        assert!(from_field(&drawn));
    }
    for goes_on in [false, true] {
        let mut drawn = on_harbor_with(model("garden", "wide"));
        queues(&mut drawn, "waited");
        assert!(drawn.state.part.went.is_empty(), "it didn't go out yet");
        turn_ends(&mut drawn, if goes_on { Outcome::Stopped } else { Outcome::Succeeded }, true);
        if goes_on {
            drawn.update(|s, tx| crate::submit::go_on(s, HARBOR, tx));
        }
        assert!(!from_field(&drawn));
    }
    let mut drawn = on(window(Look::dark(), HARBOR));
    change(&mut drawn, |draft| {
        draft.edit.insert("mine");
        draft.keep(Written::plain("again"), "no".into());
    });
    let id = draft(&drawn).listed()[0].id;
    drawn.update(|s, tx| crate::submit::send_again(s, HARBOR, id, tx));
    assert!(!from_field(&drawn));
}

/// The window takes in all news before the parts hear of it, one after the other.
#[test]
fn a_whole_turn_that_is_heard_at_once_ends_too() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    queues(&mut drawn, "two");
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    let message = sent(&drawn).0.id;
    let session = || HARBOR.to_owned();
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    let idle = known.idle.map(|before| before + 1);
    let all = [
        Update::Works { session: session(), works: true },
        Update::Sent { session: session(), message },
        Update::Session(Box::new(Session { idle, ..known })),
        Update::Works { session: session(), works: false },
    ];
    drawn.update(|s, tx| {
        all.iter().for_each(|news| s.hear(news.clone()));
        all.iter().for_each(|news| crate::hear(s, news, tx));
    });
    poll(&mut drawn);
    assert_eq!((&*sent(&drawn).0.text, texts(&drawn).len()), ("two", 0));
}

/// Then nothing works yet, and the last turn that ended is the one before it.
#[test]
fn the_next_one_waits_when_the_news_that_the_agent_works_comes_late() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    queues(&mut drawn, "two");
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    let id = sent(&drawn).0.id;
    hear(&mut drawn, Update::Sent { session: HARBOR.into(), message: id });
    wait(&mut drawn, 5.0);
    assert_eq!((asked(&drawn).len(), texts(&drawn)), (1, vec!["two".to_owned()]));
    works(&mut drawn);
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    assert_eq!(sent(&drawn).0.text, "two");
}

#[test]
fn a_kept_message_of_a_deleted_conversation_says_what_happened() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    let moved = draft(&drawn).moved_to("ses_new".into(), "/work".into(), Some(types::Deleted::default()));
    assert!(moved.listed()[0].why.contains("deleted"), "{}", moved.listed()[0].why);
}

/// Nobody can look for it in a conversation that is gone.
#[test]
fn a_message_that_may_have_arrived_in_a_deleted_conversation_says_only_that() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    let (session, message, text) = (HARBOR.to_owned(), "msg_a".to_owned(), "the sea".to_owned());
    let why = Refusal::Unsure("the conversation was deleted".into());
    hear(&mut drawn, Update::NotSent { session, message, text, files: Vec::new(), why });
    assert!(draft(&drawn).listed()[0].why.contains("Look for it in the conversation"));
    let moved = draft(&drawn).moved_to("ses_new".into(), "/work".into(), Some(types::Deleted::default()));
    let [unsent] = moved.listed() else { panic!("{:?}", moved.listed()) };
    assert_eq!(unsent.why, "The conversation was deleted, and the agent may have read this before.");
    assert_eq!(unsent.written.text, "the sea");
}

/// It was written when the conversation was "as set up", and is sent again when the agent may do more.
#[test]
fn a_message_as_set_up_that_was_taken_back_asks_first_too() {
    for (from_here, again) in [(true, true), (false, true), (false, false)] {
        let mut drawn = on_harbor_as_set_up();
        queues(&mut drawn, "one");
        turn_ends(&mut drawn, Outcome::Stopped, true);
        // The text box goes on with something else.
        change(&mut drawn, |draft| draft.pick = Picked::default());
        let id = kept_here(&drawn)[0].0.clone();
        change(&mut drawn, |draft| draft.take_back_later(&id).unwrap());
        assert!(!words(&mut drawn).contains("Ask first"));
        let full = Some(PermissionMode::FullAccess);
        if from_here {
            change(&mut drawn, |draft| draft.pick.permissions = full);
        } else {
            let known = drawn.state.store.session(HARBOR).unwrap().clone();
            hear(&mut drawn, Update::Session(Box::new(Session { permissions: full, ..known })));
        }
        let shown = words(&mut drawn);
        assert!(shown.contains("Ask first") && shown.contains("Will be sent with"), "its row says so: {shown}");
        settle(&mut drawn);
        drawn.frame(1.0);
        let unsent = draft(&drawn).listed()[0].id;
        if again {
            click(&mut drawn, &format!("again-ses_harbor-{unsent}"));
        } else {
            click(&mut drawn, &format!("edit-ses_harbor-{unsent}"));
            press(&mut drawn, Key::Enter);
        }
        let prompt = sent(&drawn).0;
        assert_eq!((&*prompt.text, prompt.permissions), ("one", Some(PermissionMode::AskFirst)));
        assert_eq!(prompt.model, Some(model("garden", "wide")));
    }
}

/// Then all words that were spoken come once more, and belong to the message that the person speaks into.
#[test]
fn a_conversation_that_is_deleted_while_somebody_speaks_into_a_waiting_message_has_each_word_once() {
    let cases = [true, false].map(|kept| [(kept, "mine", true), (kept, "", true), (kept, "mine", false)]);
    for (kept, own, said) in cases.into_iter().flatten() {
        let mut drawn = on_harbor_with(model("garden", "wide"));
        let id = if kept {
            change(&mut drawn, |draft| draft.attach(picture().into()));
            queues(&mut drawn, "waits");
            kept_here(&drawn)[0].0.clone()
        } else {
            let waiting = drawn.state.store.talk(HARBOR).unwrap().waiting.clone();
            waiting[0].message.id.clone()
        };
        if !own.is_empty() {
            type_in(&mut drawn, own);
        }
        let mine = if kept { "large" } else { "wide" };
        change(&mut drawn, |draft| draft.pick.model = Some(model("garden", mine)));
        drawn.update(|s, tx| crate::submit::start_change(s, HARBOR, &id, tx));
        let was = text(&drawn);
        click(&mut drawn, "dictate-ses_harbor");
        // It can also be deleted before the first word.
        if said {
            hears(&mut drawn, Heard::SoFar("light".into()));
        }
        drawn.update(|s, tx| {
            let moved = s.part.draft(HARBOR).unwrap().moved_to(
                "ses_new".into(),
                "/work".into(),
                Some(types::Deleted::default()),
            );
            s.part.insert(moved);
            crate::hear(s, &Update::Gone(HARBOR.into()), tx);
            s.part.remove(HARBOR);
            s.place = Place::Session("ses_new".into());
        });
        hears(&mut drawn, Heard::All("light it".into()));
        let draft = draft(&drawn);
        let all: Vec<String> = draft.unarrived().into_iter().map(|written| written.text).collect();
        let spoken = format!("{was} light it");
        let wanted: Vec<&str> = [own, &spoken].into_iter().filter(|text| !text.is_empty()).collect();
        assert_eq!(all, wanted, "kept: {kept}");
        assert_eq!((text(&drawn), draft.files.len(), draft.listens), (spoken.clone(), usize::from(kept), false));
        assert_eq!(draft.pick.model, Some(model("garden", "wide")));
        if kept && !own.is_empty() {
            assert_eq!(draft.listed()[0].pick.model, Some(model("garden", "large")), "each keeps its own choice");
        }
    }
}

/// Whoever stopped the agent doesn't want it to start again.
#[test]
fn after_a_stop_an_error_or_a_limit_it_waits_until_the_person_goes_on() {
    use types::{Halt, Halted};
    let limit = Session {
        outcome: Some(Outcome::Succeeded),
        halted: Some(Halted { why: Halt::Restart, until: None }),
        ..Session::default()
    };
    let ends = |outcome| Session { outcome, ..Session::default() };
    for (end, by_us) in
        [(ends(Some(Outcome::Stopped)), true), (ends(Some(Outcome::Failed)), true), (ends(None), true), (limit, false)]
    {
        let mut drawn = on_harbor_with(model("garden", "large"));
        queues(&mut drawn, "one");
        let known = drawn.state.store.session(HARBOR).unwrap().clone();
        hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
        let idle = Some(drawn.state.now + 1);
        let runs = Session { outcome: end.outcome, halted: end.halted, idle, ..known };
        hear(&mut drawn, Update::Session(Box::new(runs)));
        hear(&mut drawn, Update::Works { session: HARBOR.into(), works: false });
        for _ in 0..5 {
            wait(&mut drawn, 1.0);
        }
        assert_eq!((asked(&drawn), texts(&drawn)), (vec![], vec!["one".to_owned()]));
        let shown = words(&mut drawn);
        assert!(shown.contains("1 queued message, paused"), "{shown}");
        assert!(shown.contains("Sent when you send the queue, with Large through Garden API"), "{shown}");
        click(&mut drawn, "go-on-ses_harbor");
        let went = matches!(asked(&drawn).last(), Some(Ask::Send { .. }));
        assert_eq!((went, texts(&drawn).is_empty()), (by_us, by_us), "{:?}", asked(&drawn));
    }
    // Without a connection nobody knows.
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    hear(&mut drawn, Update::Offline("gone".into()));
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    assert_eq!(asked(&drawn).len(), 0);
}

#[test]
fn a_message_that_is_kept_can_be_changed_moved_and_taken_back() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
    change(&mut drawn, |draft| draft.attach(picture().into()));
    queues(&mut drawn, "one");
    queues(&mut drawn, "two");
    let [(one, _), (two, _)] = &kept_here(&drawn)[..] else { panic!("two were queued") };
    settle(&mut drawn);
    drawn.frame(1.0);
    click(&mut drawn, &format!("up-ses_harbor-{two}"));
    assert_eq!(texts(&drawn), ["two", "one"]);
    settle(&mut drawn);
    drawn.frame(1.0);
    click(&mut drawn, "text-box-ses_harbor/prompt");
    type_in(&mut drawn, "half a thought");
    click(&mut drawn, &format!("change-ses_harbor-{one}"));
    type_in(&mut drawn, " more");
    let shown = words(&mut drawn);
    assert!(shown.contains("In the text box"), "{shown}");
    // The queue of the harness has nothing to say about it.
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
    assert_eq!(text(&drawn), "one more");
    press(&mut drawn, Key::Enter);
    assert_eq!(
        (texts(&drawn), text(&drawn).as_str()),
        (vec!["two".to_owned(), "one more".to_owned()], "half a thought")
    );
    assert_eq!((draft(&drawn).later()[1].written.files.len(), asked(&drawn).len()), (1, 0));
    settle(&mut drawn);
    drawn.frame(1.0);
    click(&mut drawn, &format!("back-ses_harbor-{one}"));
    assert_eq!((texts(&drawn), beside(&drawn)), (vec!["two".to_owned()], vec!["one more".to_owned()]));
}

/// The turn ends while the person changes it.
#[test]
fn a_message_that_is_being_changed_does_not_go_out() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    queues(&mut drawn, "two");
    let id = kept_here(&drawn)[0].0.clone();
    settle(&mut drawn);
    click(&mut drawn, &format!("change-ses_harbor-{id}"));
    type_in(&mut drawn, " more");
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    assert_eq!((asked(&drawn).len(), texts(&drawn).len()), (0, 2), "nor the one behind it");
    press(&mut drawn, Key::Enter);
    poll(&mut drawn);
    assert_eq!(sent(&drawn).0.text, "one more");
}

/// A choice for later never holds for the work that goes on.
#[test]
fn more_rights_hold_only_from_the_next_turn_on() {
    for (row, now) in [("now", true), ("later", false)] {
        let mut drawn = on(window(Look::dark(), HARBOR));
        works(&mut drawn);
        change(&mut drawn, |draft| draft.pick.permissions = Some(PermissionMode::FullAccess));
        type_in(&mut drawn, "Go on");
        assert!(words(&mut drawn).contains("Your choice starts with the next answer."));
        press(&mut drawn, Key::Enter);
        assert_eq!((asked(&drawn).len(), text(&drawn).as_str()), (0, "Go on"));
        let shown = words(&mut drawn);
        assert!(shown.contains("With Full access"), "{shown}");
        settle(&mut drawn);
        click(&mut drawn, &format!("pick-ses_harbor-{row}"));
        assert_eq!(text(&drawn), "");
        if now {
            let (prompt, when) = sent(&drawn);
            assert_eq!((prompt.permissions, prompt.model, when), (None, None, When::Now));
            // It is still what comes next.
            assert_eq!(draft(&drawn).pick.permissions, Some(PermissionMode::FullAccess));
        } else {
            assert_eq!(asked(&drawn).len(), 0);
            turn_ends(&mut drawn, Outcome::Succeeded, true);
            assert_eq!(sent(&drawn).0.permissions, Some(PermissionMode::FullAccess));
        }
    }
}

/// Nobody is there to see it go out.
#[test]
fn a_message_that_was_kept_does_not_go_out_in_the_next_window() {
    let mut drawn = on_harbor_with(model("garden", "wide"));
    queues(&mut drawn, "one");
    crate::save(&mut drawn.state);
    let mut next = window(Look::dark(), HARBOR);
    next.kept = drawn.state.kept.clone();
    next.part.keeping.window = "next".into();
    next.part.keeping.is_open = |_| false;
    let mut next = draw(next, SIZE, crate::scenes::draw);
    works(&mut next);
    turn_ends(&mut next, Outcome::Succeeded, true);
    wait(&mut next, 5.0);
    assert_eq!((asked(&next).len(), beside(&next)), (0, vec!["one".to_owned()]));
    let shown = words(&mut next);
    assert!(
        shown.contains("the window closed before the agent was done") && shown.contains("Will be sent with Wide"),
        "{shown}"
    );
}

#[test]
fn escape_leaves_a_message_that_waits_as_it_was() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    press_with(&mut drawn, Key::Up, Mods { alt: true, ..Mods::NONE });
    assert_eq!(text(&drawn), "Then the crane.", "the last one");
    press(&mut drawn, Key::Escape);
    assert_eq!((text(&drawn).as_str(), asked(&drawn).len()), ("", 0));
}

#[test]
fn the_pencil_does_not_throw_a_change_away() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    for pencil in ["msg_3", "msg_3", "msg_2"] {
        click(&mut drawn, &format!("change-ses_harbor-{pencil}"));
        if text(&drawn) == "Then the crane." {
            type_in(&mut drawn, "!");
        }
        assert_eq!(text(&drawn), "Then the crane.!", "after the pencil of {pencil}");
    }
    assert!(matches!(last(&drawn), Done::Said(_)));
    // Nor does anything else that would replace it.
    press_with(&mut drawn, Key::Command('s'), CTRL);
    click(&mut drawn, "add-ses_harbor");
    assert_eq!((text(&drawn).as_str(), drawn.state.kept.len()), ("Then the crane.!", 0));
}

#[test]
fn a_change_that_comes_too_late_becomes_a_message() {
    let mut drawn = on(with(Look::dark(), HARBOR, "half a thought"));
    click(&mut drawn, "change-ses_harbor-msg_3");
    type_in(&mut drawn, "!");
    let left = drawn.state.store.talk(HARBOR).unwrap().waiting[..1].to_vec();
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: left });
    assert_eq!((text(&drawn).as_str(), beside(&drawn)), ("Then the crane.!", vec!["half a thought".to_owned()]));
    let notice = draft(&drawn).notice.clone().unwrap();
    // The agent may have it, or somebody took it back.
    assert!(notice.contains("isn't queued any more") && draft(&drawn).changing().is_none(), "{notice}");
}

#[test]
fn the_queue_goes_on_after_a_stop_when_the_user_says_so() {
    let mut working = on(window(Look::dark(), HARBOR));
    assert!(working.find("go-on-ses_harbor").is_none());
    press(&mut working, Key::Escape);
    assert_eq!(asked(&working), [Ask::Stop { session: HARBOR.into() }]);
    let mut stopped = on(queue_stopped(Look::dark()));
    click(&mut stopped, "go-on-ses_harbor");
    assert_eq!(asked(&stopped), [Ask::GoOn { session: HARBOR.into(), model: None, at: None }]);
}

#[test]
fn escape_does_not_stop_the_agent_while_something_is_written() {
    let mut drawn = on(with(Look::dark(), HARBOR, "And"));
    press(&mut drawn, Key::Escape);
    assert_eq!(asked(&drawn), []);
    type_in(&mut drawn, "!");
    assert_eq!(text(&drawn), "And!", "the text box keeps the keyboard");
}

// Commands

/// Types `written`, and Enter.
fn command(session: &str, written: &str) -> Drawn {
    let mut drawn = on(window(Look::dark(), session));
    type_in(&mut drawn, written);
    press(&mut drawn, Key::Enter);
    drawn
}

/// It would be the one that was begun last, and so the project's main channel.
#[test]
fn a_copy_of_the_coordinators_conversation_has_another_role() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    hear(&mut drawn, Update::Session(Box::new(Session { agent: Some(types::COORDINATOR.into()), ..known })));
    type_in(&mut drawn, "/fork");
    press(&mut drawn, Key::Enter);
    let agent = Some("build".to_owned());
    assert_eq!(last(&drawn), &Done::Sent(Ask::Fork { session: HARBOR.into(), before: None, agent }));
}

#[test]
fn commands_do_what_they_say() {
    let here = || HARBOR.to_owned();
    let all = [
        ("/compact", Done::Sent(Ask::Compact { session: here() })),
        ("/stop", Done::Sent(Ask::Stop { session: here() })),
        ("/fork", Done::Sent(Ask::Fork { session: here(), before: None, agent: None })),
        ("/clear", Done::Went(Place::New("/work/lighthouse".into()))),
        ("/usage", Done::Went(Place::Usage)),
        ("/open terminal", Done::Showed(Item::Terminal { name: "terminal".into(), id: None }, Beside::Tab)),
        ("/open mend", Done::Showed(Item::Chat { session: "ses_stairs".into() }, Beside::Tab)),
        (
            "/open https://example.org/Lamp",
            Done::Showed(Item::Web { address: "https://example.org/Lamp".into(), profile: Profile::User }, Beside::Tab),
        ),
    ];
    for (written, wanted) in all {
        let drawn = command(HARBOR, written);
        assert_eq!(last(&drawn), &wanted, "{written}");
        assert!(drawn.state.part.draft(HARBOR).unwrap().is_empty(), "{written} is gone");
    }
}

/// Two clones of a repository are one project for the harness, and it answers later in which one an agent works.
#[test]
fn nothing_new_begins_in_a_clone_that_may_be_the_wrong_one() {
    let task = |done: &Done| matches!(done, Done::Saved(..) | Done::Went(Place::New(_)));
    for written in ["/clear", "/task Paint the door"] {
        let mut stage = window(Look::dark(), HARBOR);
        let mut info = stage.store.session(HARBOR).unwrap().clone();
        (info.directory, info.checkout) = ("/copies/lighthouse".into(), types::Checkout::Unknown);
        stage.hear(Update::Session(Box::new(info.clone())));
        let mut drawn = on(stage);
        type_in(&mut drawn, written);
        press(&mut drawn, Key::Enter);
        assert!(!drawn.state.done.iter().any(task), "{written}: {:?}", drawn.state.done);
        info.checkout = types::Checkout::In("/copies/lighthouse".into());
        drawn.state.hear(Update::Session(Box::new(info)));
        if written == "/clear" {
            type_in(&mut drawn, written);
            press(&mut drawn, Key::Enter);
            assert_eq!(last(&drawn), &Done::Went(Place::New("/copies/lighthouse".into())));
        } else {
            assert_eq!(text(&drawn), written, "the goal isn't lost");
        }
    }
}

#[test]
fn a_copy_opens_once_it_is_there() {
    let mut drawn = command(HARBOR, "/fork");
    let ticket = Ticket(drawn.state.done.len() as u64);
    hear(&mut drawn, Update::Forked { ticket, session: "ses_copy".into() });
    assert_eq!(last(&drawn), &Done::Went(Place::Session("ses_copy".into())));
}

#[test]
fn going_back_asks_to_which_message_and_whether_the_files_go_too() {
    let mut drawn = command(SESSION, "/rewind");
    let said = commands::messages(&drawn.state, SESSION)[0].0.to_owned();
    press(&mut drawn, Key::Enter);
    press(&mut drawn, Key::Down);
    press(&mut drawn, Key::Enter);
    assert_eq!(asked(&drawn), [Ask::Rewind { session: SESSION.into(), to: said, files: true, overwrite: false }]);
}

/// Nothing of the person's is overwritten before they know which files it is.
#[test]
fn going_back_asks_before_it_overwrites_files() {
    let asks = || {
        let mut drawn = command(SESSION, "/rewind");
        press(&mut drawn, Key::Enter);
        click(&mut drawn, "pick-ses_lighthouse-files");
        let ticket = Ticket(drawn.state.done.len() as u64);
        let (files, unclear) = (vec!["src/lamp.rs".into()], vec!["notes.md".into()]);
        hear(
            &mut drawn,
            Update::Refused {
                ticket,
                why: Refusal::Overwrites { why: "?".into(), files, unclear, stays: Vec::new(), nothing: false },
            },
        );
        drawn
    };
    let still = || {
        let mut drawn = asks();
        settle(&mut drawn);
        drawn.frame(1.0);
        drawn
    };
    let mut drawn = still();
    let shown = words(&mut drawn);
    let at = |words: &str| shown.find(words).unwrap_or_else(|| panic!("{words} is missing: {shown}"));
    assert!(at("Changed since") < at("src/lamp.rs"), "{shown}");
    assert!(at("src/lamp.rs") < at("You or the agent changed these since"), "{shown}");
    assert!(at("You or the agent changed these since") < at("notes.md"), "{shown}");
    // With Shift and Tab the keyboard goes to the last answer, and on to the one before it.
    for (tabs, key, wanted) in [(1, Key::Escape, None), (3, Key::Enter, None), (2, Key::Enter, Some(false))] {
        let mut drawn = still();
        for _ in 0..tabs {
            press_with(&mut drawn, Key::Tab, Mods { shift: true, ..Mods::NONE });
        }
        press(&mut drawn, key);
        assert!(!words(&mut drawn).contains("src/lamp.rs"), "it is answered");
        let files = asked(&drawn).get(1).map(|ask| matches!(ask, Ask::Rewind { files: true, .. }));
        assert_eq!(files, wanted, "after {tabs}");
    }
    for (row, with) in [("messages", (false, false)), ("overwrite", (true, true))] {
        // It came up under the pointer, so the first click was meant for something else.
        let mut drawn = asks();
        poll(&mut drawn);
        click(&mut drawn, &format!("pick-ses_lighthouse-{row}"));
        assert_eq!(asked(&drawn).len(), 1);
        settle(&mut drawn);
        click(&mut drawn, &format!("pick-ses_lighthouse-{row}"));
        let all = asked(&drawn);
        let [Ask::Rewind { to: before, .. }, Ask::Rewind { to, files, overwrite, .. }] = &all[..] else {
            panic!("{all:?}")
        };
        assert_eq!((to, (*files, *overwrite)), (before, with));
    }
}

/// The question waits in its conversation. Somewhere else the person hears which one that is.
#[test]
fn a_question_about_files_is_said_where_nobody_sees_it() {
    use host::Host as _;
    for elsewhere in [false, true] {
        let mut drawn = command(SESSION, "/rewind");
        press(&mut drawn, Key::Enter);
        click(&mut drawn, "pick-ses_lighthouse-files");
        let ticket = Ticket(drawn.state.done.len() as u64);
        let place = Place::Session(if elsewhere { HARBOR } else { SESSION }.into());
        drawn.update(|s, _| s.place = place);
        let (files, unclear) = (vec!["src/lamp.rs".into()], Vec::new());
        let refused = Update::Refused {
            ticket,
            why: Refusal::Overwrites { why: "Files.".into(), files, unclear, stays: Vec::new(), nothing: false },
        };
        assert!(crate::shows_itself(&drawn.state, &refused), "the window says nothing");
        let wanted = format!("In #{}: Files.", drawn.state.name(SESSION));
        hear(&mut drawn, refused);
        let said = matches!(last(&drawn), Done::Said(why) if *why == wanted);
        assert_eq!(said, elsewhere, "{:?}", last(&drawn));
    }
}

/// The answer of the harness comes while the person writes on.
#[test]
fn a_question_that_comes_up_takes_no_key_from_who_writes() {
    let mut drawn = command(SESSION, "/rewind");
    press(&mut drawn, Key::Enter);
    click(&mut drawn, "pick-ses_lighthouse-files");
    let ticket = Ticket(drawn.state.done.len() as u64);
    type_in(&mut drawn, "I am wri");
    let (files, unclear) = (vec!["src/lamp.rs".into()], Vec::new());
    hear(
        &mut drawn,
        Update::Refused {
            ticket,
            why: Refusal::Overwrites { why: "?".into(), files, unclear, stays: Vec::new(), nothing: false },
        },
    );
    type_in(&mut drawn, "ting");
    drawn.frame(1.0);
    type_in(&mut drawn, " on");
    for key in [Key::Left, Key::Down, Key::Up, Key::End] {
        press(&mut drawn, key);
    }
    assert_eq!(text(&drawn), "I am writing on");
    assert!(words(&mut drawn).contains("src/lamp.rs"));
    // What is typed still has its own list.
    type_in(&mut drawn, " @");
    assert!(!words(&mut drawn).contains("src/lamp.rs"));
    press(&mut drawn, Key::Backspace);
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).0.text, "I am writing on");
    // It asked about the conversation as it was before that message.
    assert!(!words(&mut drawn).contains("src/lamp.rs"));
    let rewinds = asked(&drawn).iter().filter(|ask| matches!(ask, Ask::Rewind { .. })).count();
    assert_eq!(rewinds, 1);
}

#[test]
fn a_long_path_is_shown_whole_and_a_strange_name_is_one_line() {
    let long = format!("src/{}/lamp.rs", "a_folder_with_a_long_name".repeat(6));
    let mut stage = window(Look::dark(), SESSION);
    let files = vec![long.clone(), "one\nsrc/two.rs".into()];
    crate::menu::ask(
        &mut stage,
        SESSION,
        crate::Kind::Overwrites { to: "msg_1".into(), files, unclear: Vec::new(), stays: Vec::new(), nothing: false },
    );
    let mut drawn = draw(stage, (340.0, 700.0), crate::scenes::draw);
    drawn.frame(1.0);
    let tree = drawn.accessibility_tree();
    let bounds = |words: &str| {
        let mut nodes = tree.nodes.iter().map(|(_, node)| node);
        let found = nodes
            .find(|node| node.value().or(node.label()) == Some(words))
            .unwrap_or_else(|| panic!("{words} is missing"));
        found.bounds().unwrap()
    };
    let at = bounds(&long);
    assert!(at.x1 <= 340.0 && at.y1 - at.y0 > 45.0, "it has several lines: {at:?}");
    let at = bounds("one src/two.rs");
    assert!(at.y1 - at.y0 < 40.0, "{at:?}");
}

#[test]
fn a_copy_is_offered_to_somebody_who_went_elsewhere() {
    let mut drawn = command(HARBOR, "/fork");
    let ticket = Ticket(drawn.state.done.len() as u64);
    drawn.update(|s, _| {
        let mut other = Draft::new("ses_maps".into(), "/work/lighthouse".into());
        other.edit.insert("half a thought");
        s.part.insert(other);
        s.place = Place::Session("ses_maps".into());
    });
    hear(&mut drawn, Update::Forked { ticket, session: "ses_copy".into() });
    assert_eq!(here(&drawn), "ses_maps");
    assert_eq!(text(&drawn), "half a thought");
    click(&mut drawn, "copy-open-ses_maps");
    assert_eq!(last(&drawn), &Done::Went(Place::Session("ses_copy".into())));
}

#[test]
fn a_list_that_stayed_open_elsewhere_does_not_matter_here() {
    let mut stage = window(Look::dark(), HARBOR);
    crate::open(&mut stage, HARBOR, crate::Kind::Rewind, &mut Tx::default());
    stage.part.insert(Draft::new("ses_maps".into(), "/work/lighthouse".into()));
    stage.hear(Update::Works { session: "ses_maps".into(), works: true });
    stage.place = Place::Session("ses_maps".into());
    let mut drawn = on(stage);
    type_in(&mut drawn, "/sto");
    assert!(drawn.find("pick-ses_maps-app:stop").is_some());
    press(&mut drawn, Key::Enter);
    assert_eq!(asked(&drawn), [Ask::Stop { session: "ses_maps".into() }]);
}

/// While it asks which one is meant, a message that comes back leaves what was typed alone.
#[test]
fn choosing_between_two_commands_cuts_nothing_off() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "żółw");
    press(&mut drawn, Key::Enter);
    let id = sent(&drawn).0.id;
    type_in(&mut drawn, "/review the guide");
    press(&mut drawn, Key::Enter);
    let why = Refusal::Failed("no connection".into());
    hear(
        &mut drawn,
        Update::NotSent { session: SESSION.into(), message: id, text: "żółw".into(), files: Vec::new(), why },
    );
    press(&mut drawn, Key::Enter);
    assert_eq!((text(&drawn).as_str(), beside(&drawn)), ("/review the guide", vec!["żółw".to_owned()]));
    assert_eq!(draft(&drawn).written().words(), (Some("command:review".into()), "the guide".into()));
}

#[test]
fn a_task_says_what_its_chips_stand_for_and_takes_no_files() {
    let mut stage = window(Look::dark(), SESSION);
    knows_project(&mut stage);
    let writes = stage.part.draft_mut(SESSION).unwrap();
    writes.edit.insert("/task Read ");
    writes.edit.insert_pill(Chip::File("docs/guide.md".into()).id(), "@guide.md");
    writes.attach(picture().into());
    let mut drawn = on(stage);
    press(&mut drawn, Key::Enter);
    assert!(matches!(last(&drawn), Done::Said(why) if why.contains("can't have files")));
    assert_eq!((text(&drawn).as_str(), draft(&drawn).files.len()), ("/task Read @guide.md", 1));
    click(&mut drawn, "remove-ses_lighthouse-0");
    press(&mut drawn, Key::Enter);
    let Done::Saved(Change::Save { content: Content::Task(task), .. }) = last(&drawn) else {
        panic!("{:?}", last(&drawn))
    };
    assert_eq!(task.goal, "Read @docs/guide.md");
}

fn knows_project(stage: &mut Window) {
    let content = Content::Project(Project {
        name: "Lighthouse".into(),
        directory: "/work/lighthouse".into(),
        state: ProjectState::Active,
    });
    let record = tracker::sample("project_1", Author::User, 1, content);
    stage.hear_tracker(tracker::Update::All(vec![record]));
}

#[test]
fn a_task_and_a_reminder_go_to_the_tracker() {
    let mut stage = window(Look::dark(), SESSION);
    knows_project(&mut stage);
    let mut drawn = on(stage);
    type_in(&mut drawn, "/task Draw the map");
    press(&mut drawn, Key::Enter);
    let Done::Saved(Change::Save { content: Content::Task(task), revision: 0, .. }) = last(&drawn) else {
        panic!("{:?}", last(&drawn))
    };
    assert_eq!((&*task.project, &*task.goal), ("project_1", "Draw the map"));

    let refused = tracker::Update::Refused { ticket: Ticket(1), why: Refusal::Failed("no tracker".into()) };
    drawn.update(|s, tx| crate::hear_tracker(s, &refused, tx));
    assert_eq!(text(&drawn), "/task Draw the map", "it can be tried again");

    change(&mut drawn, |draft| _ = draft.take());
    type_in(&mut drawn, "/remind 2h the lamp");
    press(&mut drawn, Key::Enter);
    let Done::Saved(Change::Save { content: Content::Reminder(reminder), .. }) = last(&drawn) else {
        panic!("{:?}", last(&drawn))
    };
    assert_eq!((reminder.at - drawn.state.now, &*reminder.note), (7_200_000, "the lamp"));
    let messages = &drawn.state.store.talk(SESSION).unwrap().messages;
    // The entry that only says how the run ended is no message.
    assert!(matches!(messages.last(), Some(Message::Notice(_))));
    let latest = messages[messages.len() - 2].id();
    assert_eq!((&*reminder.on.session, &*reminder.on.message), (SESSION, latest));
}

#[test]
fn a_task_for_a_project_that_the_tracker_does_not_know_is_not_lost() {
    let drawn = command(SESSION, "/task Draw the map");
    assert!(draft(&drawn).problem.as_ref().is_some_and(|why| why.contains("this project isn't in the list")));
    assert_eq!(text(&drawn), "/task Draw the map");
}

#[test]
fn the_model_and_the_effort_are_picked_by_command() {
    let mut drawn = command(SESSION, "/model wide");
    assert_eq!(draft(&drawn).pick.model, Some(ModelChoice { effort: Some("high".into()), ..model("garden", "wide") }));
    type_in(&mut drawn, "/effort low");
    press(&mut drawn, Key::Enter);
    assert_eq!(draft(&drawn).pick.model, Some(ModelChoice { effort: Some("low".into()), ..model("garden", "wide") }));
    assert_eq!(text(&drawn), "");
}

/// Without a text box it is the only place where the user sees what they wrote last.
#[test]
fn the_newest_words_that_were_not_sent_are_in_sight() {
    let mut stage = crate::scenes::left_behind(Look::dark());
    let draft = stage.part.draft_mut(THREAD).unwrap();
    for at in 0..5 {
        draft.edit = TextEdit::new(format!("Way number {at}."));
        draft.throw_away();
    }
    draft.edit = TextEdit::new("The stairs.");
    let mut drawn = draw(stage, (760.0, 400.0), crate::scenes::draw_left);
    (0..30).for_each(|_| _ = drawn.frame(FRAME));
    let place = |key: String| drawn.presented(&key).expect("it is there").0;
    let ([_, list, _, high], [_, own, _, tall]) =
        (place(format!("left-{THREAD}")), place(format!("left-{THREAD}-own")));
    assert!(own >= list && own + tall <= list + high + 1.0, "{list} {high}, {own} {tall}");
}

/// Somebody else says who works in a thread, and with what. The user only answers its question.
#[test]
fn an_answer_changes_nothing_about_who_works_there() {
    let mut drawn = on(window(Look::dark(), THREAD));
    for button in ["agent", "model", "effort", "permissions"] {
        assert!(drawn.find(&format!("{button}-{THREAD}")).is_none(), "{button}");
    }
    // The keys for the model, the effort and the mode.
    for key in ['m', 'l', 'a'] {
        press_with(&mut drawn, Key::Command(key), CTRL_SHIFT);
        assert!(
            matches!(last(&drawn), Done::Said(why) if why.contains("only when this agent asks")),
            "{key}: {:?}",
            last(&drawn)
        );
        assert!(drawn.state.part.menu.is_none());
        drawn.state.done.clear();
    }
    for command in ["/model wide", "/effort low", "/rewind"] {
        type_in(&mut drawn, command);
        press(&mut drawn, Key::Enter);
        assert!(matches!(last(&drawn), Done::Said(why) if why.contains("only when this agent asks")), "{command}");
        assert_eq!((asked(&drawn), text(&drawn)), (vec![], command.to_owned()));
        change(&mut drawn, |draft| draft.edit = TextEdit::new(""));
        click(&mut drawn, &format!("text-box-{THREAD}/prompt"));
    }
    // What was picked before doesn't go out either, and a command that was put aside elsewhere is only words.
    let full = Picked {
        permissions: Some(PermissionMode::FullAccess),
        agent: Some("build".into()),
        model: Some(model("garden", "wide")),
    };
    let bare = |drawn: &Drawn, text: &str| {
        let (prompt, when) = sent(drawn);
        assert_eq!((&*prompt.text, when), (text, When::Now));
        assert_eq!((&prompt.agent, &prompt.model, prompt.permissions, &prompt.shortcut), (&None, &None, None, &None));
        prompt
    };
    change(&mut drawn, |draft| {
        draft.pick = full.clone();
        draft.edit.insert_pill(Chip::Shortcut("command:init".into()).id(), "/init");
        draft.edit.insert(" by the long way");
    });
    press(&mut drawn, Key::Enter);
    let prompt = bare(&drawn, "/init by the long way");
    // It comes back beside what is written now, and goes out again with what was picked for it.
    type_in(&mut drawn, "Later.");
    // One that gives more than now wouldn't go out anywhere.
    let other = Picked { permissions: Some(PermissionMode::AskFirst), ..full };
    change(&mut drawn, |draft| {
        draft.pick = Picked::default();
        draft.pick_for(&prompt.id, other.clone());
    });
    let why = Refusal::Failed("The server is busy.".into());
    let (session, message) = (THREAD.to_owned(), prompt.id);
    hear(&mut drawn, Update::NotSent { session, message, text: prompt.text, files: Vec::new(), why });
    let id = draft(&drawn).listed()[0].id;
    assert_eq!(draft(&drawn).listed()[0].pick, other);
    drawn.state.done.clear();
    drawn.update(|s, tx| crate::submit::send_again(s, THREAD, id, tx));
    bare(&drawn, "/init by the long way");
    // One of the harness's commands can bring its own agent and model.
    assert!(commands::all(&drawn.state, THREAD).iter().all(|command| command.from == "This app"));
}

#[test]
fn two_commands_with_one_name_both_show_and_the_picked_one_runs() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "/rev");
    let shown = words(&mut drawn);
    for says in [
        "/review Reviews the changes on this branch Project",
        "/review Reads a text and says what is unclear Your skill",
    ] {
        assert!(shown.contains(says), "{shown}");
    }
    press(&mut drawn, Key::Down);
    press(&mut drawn, Key::Enter);
    type_in(&mut drawn, "the guide");
    press(&mut drawn, Key::Enter);
    let prompt = sent(&drawn).0;
    assert_eq!((prompt.shortcut.as_deref(), &*prompt.text), (Some("skill:review"), "the guide"));
}

#[test]
fn a_name_that_was_typed_out_and_fits_two_is_asked_about() {
    let mut drawn = command(SESSION, "/review the guide");
    assert_eq!(asked(&drawn), []);
    press(&mut drawn, Key::Enter);
    press(&mut drawn, Key::Enter);
    let prompt = sent(&drawn).0;
    assert_eq!((prompt.shortcut.as_deref(), &*prompt.text), (Some("command:review"), "the guide"));

    let drawn = command(SESSION, "/init now");
    let prompt = sent(&drawn).0;
    assert_eq!((prompt.shortcut.as_deref(), &*prompt.text), (Some("command:init"), "now"), "one is clear");
}

#[test]
fn a_message_may_begin_with_a_slash() {
    let drawn = command(SESSION, "/etc/hosts is wrong");
    assert_eq!(sent(&drawn).0.text, "/etc/hosts is wrong");
}

#[test]
fn escape_closes_the_list_until_something_else_is_typed() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "/com");
    assert!(drawn.find("pick-ses_lighthouse-app:compact").is_some());
    press(&mut drawn, Key::Escape);
    drawn.frame(1.0);
    assert!(drawn.find("pick-ses_lighthouse-app:compact").is_none());
    type_in(&mut drawn, "p");
    assert!(drawn.find("pick-ses_lighthouse-app:compact").is_some());
}

#[test]
fn a_click_picks_too() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "/comp");
    // It works while the list still comes in.
    click(&mut drawn, "pick-ses_lighthouse-app:compact");
    assert_eq!(asked(&drawn), [Ask::Compact { session: SESSION.into() }]);
}

// Chips and files

#[test]
fn an_at_makes_chips_of_threads_files_and_models() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "Ask @first");
    press(&mut drawn, Key::Enter);
    type_in(&mut drawn, "about @gui");
    let Some(Done::Sent(Ask::Find { directory, words })) = drawn.state.done.last() else { panic!() };
    assert_eq!((&**directory, &**words), ("/work/lighthouse", "gui"));
    let ticket = Ticket(drawn.state.done.len() as u64);
    hear(&mut drawn, Update::Found { ticket, paths: vec!["docs/guide.md".into()] });
    press(&mut drawn, Key::Tab);
    type_in(&mut drawn, "with @small");
    press(&mut drawn, Key::Enter);
    assert_eq!(text(&drawn), "Ask #first-room about @guide.md with @Small ");
    let chips: Vec<Chip> = draft(&drawn).written().chips.into_iter().map(|(_, _, chip)| chip).collect();
    let thread = Chip::Thread("ses_first_room".into());
    assert_eq!(chips, [thread, Chip::File("docs/guide.md".into()), Chip::Model(model("harbor", "small"))]);
    press(&mut drawn, Key::Enter);
    let wanted = "Ask #first-room (session ses_first_room) about @docs/guide.md with Small (harbor/small)";
    assert_eq!(sent(&drawn).0.text, wanted);
}

#[test]
fn an_address_with_an_at_is_no_mention() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "keeper@small");
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).0.text, "keeper@small");
}

/// Waits until the files that are read are there.
fn read(drawn: &mut Drawn) {
    let started = std::time::Instant::now();
    while drawn.state.part.reading.of(SESSION) > 0 {
        assert!(started.elapsed().as_secs() < 10, "the files are never read");
        std::thread::sleep(std::time::Duration::from_millis(5));
        poll(drawn);
    }
}

#[test]
fn files_are_dropped_and_pasted_and_go_out_with_the_message() {
    let folder = std::env::temp_dir().join(format!("text-box-files-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let [one, two] = ["one.txt", "two.txt"].map(|name| folder.join(name));
    std::fs::write(&one, "foo").unwrap();
    std::fs::write(&two, "bar").unwrap();
    let mut drawn = on(window(Look::dark(), SESSION));
    let at = drawn.find("text-box-ses_lighthouse").unwrap();
    drawn.drop_files(vec![one], Some(at));
    drawn.frame(FRAME);
    assert_eq!(drawn.state.part.reading.of(SESSION), 1);
    read(&mut drawn);
    drawn.paste_content(ClipboardContent::new("").with_files([two]));
    drawn.frame(FRAME);
    read(&mut drawn);
    let names = |drawn: &Drawn| draft(drawn).files.iter().map(|file| file.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&drawn), ["one.txt", "two.txt"]);
    click(&mut drawn, "remove-ses_lighthouse-1");
    press(&mut drawn, Key::Enter);
    let files = sent(&drawn).0.files;
    assert_eq!(files.len(), 1);
    assert_eq!((&*files[0].name, &*files[0].mime, files[0].data.as_deref()), ("one.txt", "text/plain", Some("Zm9v")));

    drawn.drop_files(vec![folder.join("missing.txt")], Some(at));
    drawn.frame(FRAME);
    read(&mut drawn);
    assert!(matches!(last(&drawn), Done::Said(why) if why.contains("missing.txt")));
    std::fs::remove_dir_all(folder).unwrap();
}

/// A folder for the files of one test.
fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("text-box-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn paste_files(drawn: &mut Drawn, files: Vec<std::path::PathBuf>) {
    drawn.paste_content(ClipboardContent::new("").with_files(files));
    drawn.frame(FRAME);
}

fn attached(drawn: &Drawn) -> Vec<String> {
    draft(drawn).files.iter().map(|file| file.name.clone()).collect()
}

#[test]
fn files_that_are_added_together_keep_their_order() {
    let folder = folder("order");
    let names: Vec<String> = (0..40).map(|at| format!("{at}.txt")).collect();
    let files: Vec<_> = names.iter().map(|name| folder.join(name)).collect();
    // The first ones are the largest, so they are read last.
    files.iter().enumerate().for_each(|(at, file)| std::fs::write(file, "a".repeat((40 - at) * 50_000)).unwrap());
    let mut drawn = on(window(Look::dark(), SESSION));
    paste_files(&mut drawn, files);
    read(&mut drawn);
    assert_eq!(attached(&drawn), names);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn every_file_that_is_refused_is_named() {
    let folder = folder("refused");
    let file = |name: &str| folder.join(name);
    std::fs::write(file("good.txt"), "good").unwrap();
    std::fs::File::create(file("large.bin")).unwrap().set_len((20 << 20) + 1).unwrap();
    std::fs::create_dir_all(file("inside")).unwrap();
    let mut drawn = on(window(Look::dark(), SESSION));
    paste_files(&mut drawn, ["large.bin", "gone.txt", "good.txt", "inside"].map(file).to_vec());
    read(&mut drawn);
    assert_eq!(attached(&drawn), ["good.txt"]);
    let Done::Said(why) = last(&drawn) else { panic!("nothing was said") };
    for part in ["large.bin is larger than 20 MB", "gone.txt can't be read", "inside is a folder"] {
        assert!(why.contains(part), "{part}: {why}");
    }
    // Not a whole page of them.
    paste_files(&mut drawn, (0..30).map(|at| file(&format!("gone-{at}.txt"))).collect());
    read(&mut drawn);
    assert!(matches!(last(&drawn), Done::Said(why) if why.ends_with("And 25 more weren't added.")));
    std::fs::remove_dir_all(folder).unwrap();
}

/// Nobody writes into the pipe, so reading it would never end.
#[cfg(unix)]
#[test]
fn only_ordinary_files_are_read() {
    let folder = folder("pipe");
    let pipe = folder.join("pipe");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let mut drawn = on(window(Look::dark(), SESSION));
    paste_files(&mut drawn, vec![pipe, "/dev/zero".into()]);
    read(&mut drawn);
    let Done::Said(why) = last(&drawn) else { panic!("nothing was said") };
    assert!(why.contains("pipe is not an ordinary file") && why.contains("zero is not an ordinary file"), "{why}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_file_that_never_arrives_is_given_up() {
    let mut drawn = on(with(Look::dark(), SESSION, "See"));
    drawn.update(|s, _| s.part.reading = crate::files::Reading::stuck(SESSION));
    poll(&mut drawn);
    drawn.state.clock += 29.0;
    poll(&mut drawn);
    assert_eq!(drawn.state.part.reading.of(SESSION), 1);
    drawn.state.clock += 2.0;
    poll(&mut drawn);
    assert!(matches!(last(&drawn), Done::Said(why) if why.contains("stuck took too long")));
    // When it comes after all, nobody waits for it any more.
    drawn.update(|s, _| s.part.reading.ends(picture().into()));
    poll(&mut drawn);
    assert_eq!(attached(&drawn), [""; 0]);
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).0.text, "See");
}

#[test]
fn reading_can_be_stopped() {
    let mut drawn = on(with(Look::dark(), SESSION, "See"));
    drawn.update(|s, _| {
        s.part.reading = crate::files::Reading::stuck(SESSION);
        crate::files::stop_reading(s, SESSION);
        s.part.reading.ends(picture().into());
    });
    poll(&mut drawn);
    assert_eq!((drawn.state.part.reading.of(SESSION), attached(&drawn).len()), (0, 0));
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).0.text, "See");
}

#[test]
fn a_picture_is_pasted_and_text_stays_text() {
    let mut drawn = on(window(Look::dark(), SESSION));
    let picture = rune::ClipboardImage::from_rgba(1, 1, &[1, 2, 3, 255]).unwrap();
    drawn.paste_content(ClipboardContent::new("").with_image(picture.clone()));
    drawn.frame(FRAME);
    drawn.paste_content(ClipboardContent::new("words").with_image(picture));
    drawn.frame(FRAME);
    assert_eq!((text(&drawn).as_str(), draft(&drawn).files.len()), ("words", 1));
    assert_eq!((&*draft(&drawn).files[0].name, &*draft(&drawn).files[0].mime), ("pasted-1.png", "image/png"));
}

// Drafts and earlier messages

#[test]
fn a_draft_is_put_aside_and_comes_back_with_everything() {
    let mut stage = with(Look::dark(), SESSION, "See ");
    let written = {
        let draft = stage.part.draft_mut(SESSION).unwrap();
        draft.edit.insert_pill("file:docs/guide.md", "@guide.md");
        draft.attach(picture().into());
        draft.written()
    };
    let mut drawn = on(stage);
    press_with(&mut drawn, Key::Command('s'), CTRL);
    assert!(draft(&drawn).box_is_empty());
    // It is there for the next window too.
    let mut next = window(Look::dark(), SESSION);
    (next.kept, next.part.keeping.window) =
        (drawn.state.kept.clone(), format!("after {}", drawn.state.part.keeping.window));
    next.part.keeping.is_open = |_| false;
    let mut next = on(next);
    press_with(&mut next, Key::Command('s'), CTRL);
    assert_eq!(draft(&next).written(), written);
}

/// Until the saved draft names it, the file belongs to nobody that the other window knows of.
#[test]
fn a_saved_draft_has_its_picture_although_another_window_removes_the_file_meanwhile() {
    let mut s = with(Look::dark(), HARBOR, "See this.");
    s.part.keeping.files = Some(std::collections::BTreeMap::new());
    let picture =
        types::Attachment { name: "a.png".into(), mime: "image/png".into(), data: Some("QUJD".repeat(50_000)) };
    crate::insert(&mut s, HARBOR, host::Insert::Attachment(picture.clone()), &mut Tx::default());
    s.part.keeping.loses_files = true;
    crate::aside::put(&mut s, HARBOR);
    assert!(!s.part.keeping.loses_files && s.part.draft(HARBOR).unwrap().is_empty());
    crate::aside::toggle(&mut s, HARBOR, &mut Tx::default());
    let draft = s.part.draft(HARBOR).unwrap();
    assert_eq!(draft.edit.text, "See this.");
    assert!(draft.files.iter().map(|file| &file.file).eq([&picture]));
}

#[test]
fn with_several_drafts_aside_one_is_picked_from_a_list() {
    let mut drawn = on(window(Look::dark(), SESSION));
    for draft in ["first", "second"] {
        type_in(&mut drawn, draft);
        click(&mut drawn, "add-ses_lighthouse");
        click(&mut drawn, "pick-ses_lighthouse-put");
        drawn.frame(1.0);
    }
    press_with(&mut drawn, Key::Command('s'), CTRL);
    type_in(&mut drawn, "fir");
    press(&mut drawn, Key::Enter);
    assert_eq!(text(&drawn), "first");
    press_with(&mut drawn, Key::Command('s'), CTRL);
    assert_eq!(text(&drawn), "", "it can be put aside again");
}

#[test]
fn drafts_that_can_not_be_read_are_not_overwritten() {
    let mut stage = with(Look::dark(), SESSION, "Hello");
    let broken = serde_json::json!({ "aside": "?" });
    stage.kept.insert("text-box".into(), broken.clone());
    let mut drawn = on(stage);
    press_with(&mut drawn, Key::Command('s'), CTRL);
    assert_eq!((text(&drawn).as_str(), &drawn.state.kept["text-box"]), ("Hello", &broken));
    assert!(matches!(last(&drawn), Done::Said(_)));
}

fn says(id: &str, text: &str) -> Message {
    Message::User(UserMessage { id: id.into(), text: text.into(), created: Some(1), ..UserMessage::default() })
}

#[test]
fn the_arrows_bring_back_earlier_messages() {
    let mut stage = window(Look::dark(), SESSION);
    let messages = vec![says("msg_1", "one"), says("msg_2", "two\nlines")];
    stage.hear(Update::Messages { session: SESSION.into(), messages, older: true });
    let mut drawn = on(stage);
    press(&mut drawn, Key::Up);
    assert_eq!(text(&drawn), "two\nlines");
    press(&mut drawn, Key::Up);
    assert_eq!(text(&drawn), "one");
    press(&mut drawn, Key::Up);
    assert_eq!(text(&drawn), "one", "it stays at the oldest one");
    assert_eq!(asked(&drawn), [Ask::Older { session: SESSION.into() }]);
    press(&mut drawn, Key::Down);
    assert_eq!(text(&drawn), "two\nlines");
    press(&mut drawn, Key::Down);
    assert_eq!(text(&drawn), "");
    press(&mut drawn, Key::Up);
    type_in(&mut drawn, "!");
    press(&mut drawn, Key::Up);
    press(&mut drawn, Key::Up);
    assert_eq!(text(&drawn), "two\nlines!", "a changed one is a draft like any other");
}

/// The agent gets the id, and the user reads the name, also in the queue.
#[test]
fn a_waiting_message_that_names_a_thread_is_read_and_changed_by_its_name() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let mut waiting = drawn.state.store.talk(HARBOR).unwrap().waiting.clone();
    let named = waiting.iter_mut().find(|waits| waits.message.id == "msg_3").expect("it waits");
    named.message.text = "Ask #first-room (session ses_first_room) first.".into();
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting });
    let all = host::words(&mut drawn);
    assert!(all.contains("Ask #first-room first.") && !all.contains("ses_first_room"), "{all}");
    settle(&mut drawn);
    drawn.frame(1.0);
    click(&mut drawn, "change-ses_harbor-msg_3");
    let written = draft(&drawn).written();
    assert_eq!(written.text, "Ask #first-room first.");
    assert_eq!(written.chips, [(4, 15, Chip::Thread("ses_first_room".into()))]);
}

/// It went out with its id, for the agent.
#[test]
fn a_thread_in_an_earlier_message_is_a_chip_again() {
    let mut stage = window(Look::dark(), SESSION);
    let messages = vec![says("msg_1", "Ask #first-room (session ses_first_room) first.")];
    stage.hear(Update::Messages { session: SESSION.into(), messages, older: false });
    let mut drawn = on(stage);
    press(&mut drawn, Key::Up);
    let written = draft(&drawn).written();
    assert_eq!(written.text, "Ask #first-room first.");
    assert_eq!(written.chips, [(4, 15, Chip::Thread("ses_first_room".into()))]);
    press(&mut drawn, Key::Down);
    assert_eq!(text(&drawn), "", "it is still the earlier message, and no draft");
    press(&mut drawn, Key::Up);
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).0.text, "Ask #first-room (session ses_first_room) first.");
}

#[test]
fn an_earlier_message_with_a_picture_is_a_draft() {
    let mut drawn = on(window(Look::dark(), SESSION));
    press(&mut drawn, Key::Up);
    let recalled = text(&drawn);
    let picture = rune::ClipboardImage::from_rgba(1, 1, &[1, 2, 3, 255]).unwrap();
    drawn.paste_content(ClipboardContent::new("").with_image(picture));
    drawn.frame(FRAME);
    press(&mut drawn, Key::Up);
    press(&mut drawn, Key::Down);
    assert_eq!((text(&drawn), draft(&drawn).files.len()), (recalled, 1));
}

#[test]
fn drafts_with_large_files_are_not_put_aside() {
    let mut stage = with(Look::dark(), SESSION, "See");
    let large = types::Attachment { data: Some("A".repeat(crate::keep::MOST + 1)), ..picture() };
    stage.part.draft_mut(SESSION).unwrap().attach(large.into());
    let mut drawn = on(stage);
    press_with(&mut drawn, Key::Command('s'), CTRL);
    assert!(matches!(last(&drawn), Done::Said(why) if why.contains("too large")));
    assert_eq!((draft(&drawn).files.len(), drawn.state.kept.len()), (1, 0));
}

/// Another window, or this one after a crash, with what was kept.
fn next_window(drawn: &Drawn) -> Drawn {
    let mut next = opens(window(Look::dark(), SESSION), drawn);
    next.part.keeping.is_open = |_| false;
    let mut next = draw(starts(next), SIZE, crate::scenes::draw);
    poll(&mut next);
    next
}

fn opens(mut next: Window, before: &Drawn) -> Window {
    next.kept = before.state.kept.clone();
    next.part.keeping.window = format!("after {}", before.state.part.keeping.window);
    next
}

/// The app takes the drafts in before it opens a conversation.
fn starts(mut next: Window) -> Window {
    let here = next.part.remove(SESSION).unwrap();
    let place = std::mem::replace(&mut next.place, Place::Home);
    crate::restore(&mut next);
    next.place = place;
    if next.part.draft(SESSION).is_none() {
        next.part.insert(here);
    }
    next.part.draft_mut(SESSION).unwrap().edit.focused = true;
    next
}

fn wait(drawn: &mut Drawn, seconds: f64) {
    drawn.update(|s, _| s.clock += seconds);
    poll(drawn);
}

#[test]
fn what_was_written_is_there_after_a_crash() {
    let mut drawn = on(with(Look::dark(), SESSION, ""));
    poll(&mut drawn);
    type_in(&mut drawn, "half a ");
    change(&mut drawn, |draft| {
        draft.edit.insert_pill(Chip::Thread("ses_first_room".into()).id(), "#first-room");
        draft.attach(picture().into());
        draft.pick.agent = Some("plan".into());
        draft.keep(Written::plain("one that came back"), "no connection".into());
    });
    poll(&mut drawn);
    wait(&mut drawn, 0.5);
    assert!(drawn.state.kept.is_empty(), "not for every letter");
    type_in(&mut drawn, "!");
    poll(&mut drawn);
    wait(&mut drawn, 0.9);
    assert!(drawn.state.kept.is_empty(), "a second after the last change");
    wait(&mut drawn, 0.2);
    let next = next_window(&drawn);
    assert_eq!(draft(&next).written(), draft(&drawn).written());
    assert_eq!((beside(&next), &draft(&next).pick), (beside(&drawn), &draft(&drawn).pick));

    // A message that the server has isn't written any more.
    press(&mut drawn, Key::Enter);
    crate::save(&mut drawn.state);
    let after = next_window(&drawn);
    assert!(beside(&after).iter().any(|text| text.contains("half a")), "it isn't confirmed yet");
    let message = sent(&drawn).0.id;
    hear(&mut drawn, Update::Sent { session: SESSION.into(), message });
    wait(&mut drawn, 1.0);
    wait(&mut drawn, 1.0);
    assert_eq!(beside(&next_window(&drawn)), ["one that came back"]);
}

fn kept_drafts(drawn: &Drawn) -> serde_json::Map<String, serde_json::Value> {
    drawn.state.kept["text-box"]["drafts"].as_object().unwrap().clone()
}

/// The other window is open, and has a draft and a message on its way. Then it ends.
#[test]
fn a_window_leaves_the_drafts_of_another_alone_while_that_is_open() {
    let mut one = on(window(Look::dark(), SESSION));
    one.state.part.keeping.window = "one".into();
    type_in(&mut one, "on its way");
    press(&mut one, Key::Enter);
    type_in(&mut one, "half a thought");
    crate::save(&mut one.state);

    let open = |is_open: fn(&str) -> bool, name: &str, kept| {
        let mut next = window(Look::dark(), SESSION);
        next.kept = kept;
        next.part.keeping.window = name.into();
        next.part.keeping.is_open = is_open;
        let mut next = on(next);
        poll(&mut next);
        next
    };
    let mut two = open(|name| name == "one", "two", one.state.kept.clone());
    assert!(draft(&two).is_empty() && two.state.done.is_empty());
    let ones = kept_drafts(&one);
    type_in(&mut two, "written in the second");
    crate::save(&mut two.state);
    // Neither writes over the other.
    let both = kept_drafts(&two);
    assert_eq!(both.len(), 2);
    assert!(ones.iter().all(|(name, draft)| both[name] == *draft));
    let three = open(|_| false, "three", two.state.kept.clone());
    let mut all: Vec<String> = draft(&three).unarrived().into_iter().map(|written| written.text).collect();
    all.sort();
    assert_eq!(all, ["half a thought", "on its way", "written in the second"]);
    // They are the third one's now, and there once.
    let kept = kept_drafts(&three);
    assert_eq!(kept.keys().collect::<Vec<_>>(), ["ses_lighthouse three"]);
}

#[test]
fn why_a_message_was_not_sent_is_still_said_in_the_next_window() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "hello");
    press(&mut drawn, Key::Enter);
    let (message, why) = (sent(&drawn).0.id, types::Refusal::Failed("No room.".into()));
    hear(
        &mut drawn,
        Update::NotSent { session: SESSION.into(), message, text: "hello".into(), files: Vec::new(), why },
    );
    crate::save(&mut drawn.state);
    let mut next = window(Look::dark(), SESSION);
    next.kept = drawn.state.kept.clone();
    next.part = std::mem::take(&mut next.part).in_window("next".into(), |_| false);
    let mut next = on(next);
    poll(&mut next);
    let draft = draft(&next);
    assert_eq!((&*draft.edit.text, draft.problem.as_deref()), ("hello", Some("Your message wasn't sent: No room.")));
}

/// Another version of the program may have written it.
#[test]
fn one_draft_that_can_not_be_read_does_not_take_the_others_along() {
    let mut drawn = on(with(Look::dark(), SESSION, ""));
    poll(&mut drawn);
    type_in(&mut drawn, "Hello");
    crate::save(&mut drawn.state);
    press_with(&mut drawn, Key::Command('s'), CTRL);
    type_in(&mut drawn, "Hello");
    crate::save(&mut drawn.state);
    let strange = r#"{"session":"ses_a","window":"old","written":{"text":"@x","chips":[[0,2,{"smell":"x"}]]}}"#;
    let kept = drawn.state.kept.get_mut("text-box").unwrap();
    kept["drafts"]["ses_a old"] = strange.into();
    kept["aside"]["0"] = "?".into();
    kept["later"] = 5.into();
    let (name, known) = kept["drafts"].as_object().unwrap().iter().find(|(name, _)| *name != "ses_a old").unwrap();
    let (name, mut known) = (name.clone(), serde_json::from_str::<serde_json::Value>(known.as_str().unwrap()).unwrap());
    known["mood"] = "calm".into();
    kept["drafts"][name] = known.to_string().into();

    let mut next = next_window(&drawn);
    assert!(matches!(last(&next), Done::Said(why) if why.contains("A draft of another window can't be read")));
    assert_eq!(text(&next), "Hello");
    click(&mut next, "text-box-ses_lighthouse/prompt");
    type_in(&mut next, "!");
    crate::save(&mut next.state);
    let kept = &next.state.kept["text-box"];
    assert_eq!((&kept["drafts"]["ses_a old"], &kept["later"]), (&strange.into(), &5.into()));
    let after = next_window(&next);
    assert!(text(&after).contains('!'), "what is written after that is kept");
    let mine = kept_drafts(&after).values().find(|draft| draft.as_str().unwrap().contains("Hello")).unwrap().clone();
    assert!(mine.as_str().unwrap().contains(r#""mood":"calm""#));
    // It is said once.
    let mut after = after;
    let said = |drawn: &Drawn| drawn.state.done.iter().filter(|done| matches!(done, Done::Said(_))).count();
    let before = said(&after);
    drawn_again(&mut after);
    assert_eq!((before, said(&after)), (1, 1));
    // Both that can't be read are in the list, beside the one that was put aside.
    change(&mut after, |draft| _ = draft.take());
    press_with(&mut after, Key::Command('s'), CTRL);
    let shown = words(&mut after);
    assert!(shown.contains("Hello") && shown.matches("Can't be read").count() == 2, "{shown}");
}

/// The person comes back to the window.
fn drawn_again(drawn: &mut Drawn) {
    drawn.update(|s, _| _ = crate::restore(s));
    drawn.frame(FRAME);
}

/// Nobody has to look into a file to get at what is in there, or to be rid of it.
#[test]
fn a_draft_that_can_not_be_read_shows_its_words_and_can_be_thrown_away() {
    let strange = r#"{"window":"old","written":{"text":"About the lamp","chips":[[0,2,{"smell":"x"}]]},
        "unsent":[{"written":{"text":"And the boats"}}]}"#;
    let mut stage = window(Look::dark(), SESSION);
    let kept =
        serde_json::json!({ "drafts": { "a": strange, "b": "{\"text\":\"cut o", "c": "{}5" }, "aside": { "d": 7 } });
    stage.kept.insert("text-box".into(), kept);
    let mut drawn = on(stage);
    poll(&mut drawn);
    let open = |drawn: &mut Drawn, name: &str| {
        press_with(drawn, Key::Command('s'), CTRL);
        drawn.frame(1.0);
        click(drawn, &format!("pick-ses_lighthouse-broken-{name}"));
        drawn.frame(1.0);
        words(drawn)
    };
    let shown = open(&mut drawn, "a");
    assert!(shown.contains("About the lamp") && shown.contains("And the boats") && !shown.contains("smell"), "{shown}");
    // The first thing that Enter does loses nothing.
    press(&mut drawn, Key::Enter);
    assert!(text(&drawn).contains("About the lamp\n\nAnd the boats"));
    assert_eq!(kept_drafts(&drawn)["a"], strange);
    change(&mut drawn, |draft| _ = draft.take());
    assert!(open(&mut drawn, "b").contains("cut o"));
    press(&mut drawn, Key::Escape);
    open(&mut drawn, "a");
    click(&mut drawn, "pick-ses_lighthouse-away");
    let mut names: Vec<String> = kept_drafts(&drawn).keys().cloned().collect();
    names.retain(|name| name.len() == 1);
    assert_eq!(names, ["b", "c"]);
    let shown = open(&mut drawn, "d");
    assert!(!shown.contains("Write its words"), "there are none: {shown}");
    click(&mut drawn, "pick-ses_lighthouse-away");
    assert_eq!(drawn.state.kept["text-box"]["aside"], serde_json::json!({}));
}

/// Its last words are there without a restart, and don't touch what is being written here.
#[test]
fn the_drafts_of_a_window_that_closes_show_up_in_the_open_one() {
    let mut one = on(window(Look::dark(), SESSION));
    one.state.part.keeping.window = "one".into();
    type_in(&mut one, "from the other window");
    crate::save(&mut one.state);
    let two = || {
        let mut two = window(Look::dark(), SESSION);
        (two.kept, two.part.keeping.window) = (one.state.kept.clone(), "two".into());
        two.part.keeping.is_open = |_| true;
        let mut two = on(two);
        poll(&mut two);
        type_in(&mut two, "mine");
        wait(&mut two, 5.0);
        // It closes now.
        two.state.part.keeping.is_open = |_| false;
        two
    };
    // By itself after a while.
    let mut waits = two();
    wait(&mut waits, 4.0);
    assert!(beside(&waits).is_empty());
    wait(&mut waits, 1.5);
    assert_eq!((text(&waits).as_str(), beside(&waits)), ("mine", vec!["from the other window".to_owned()]));
    assert_eq!(kept_drafts(&waits).len(), 1);
    // Or as soon as the person comes to it.
    let mut comes = two();
    drawn_again(&mut comes);
    assert_eq!((text(&comes).as_str(), beside(&comes)), ("mine", vec!["from the other window".to_owned()]));
}

/// What the agent may do changes only when the person changes it.
#[test]
fn a_draft_from_another_window_never_gives_the_agent_more_rights() {
    let other = |mode| {
        let mut other = on(window(Look::dark(), SESSION));
        type_in(&mut other, "theirs");
        change(&mut other, |draft| {
            draft.pick = Picked { agent: Some("plan".into()), model: Some(model("garden", "wide")), permissions: mode };
        });
        crate::save(&mut other.state);
        other
    };
    let here = |other: &Drawn, written: &str| {
        let mut here = opens(window(Look::dark(), SESSION), other);
        here.part.keeping.is_open = |_| true;
        let mut here = on(here);
        poll(&mut here);
        type_in(&mut here, written);
        // The other one closes, and the person comes to this one.
        here.state.part.keeping.is_open = |_| false;
        drawn_again(&mut here);
        here
    };
    let full = other(Some(PermissionMode::FullAccess));
    for written in ["mine", ""] {
        let mut here = here(&full, written);
        let shown = words(&mut here);
        assert!(shown.contains("Ask first") && !shown.contains("Full access"), "{shown}");
        if written.is_empty() {
            assert_eq!(text(&here), "theirs");
        }
        press(&mut here, Key::Enter);
        assert_eq!(sent(&here).0.permissions, None);
        if !written.is_empty() {
            settle(&mut here);
            click(&mut here, "again-ses_lighthouse-0");
            let prompt = sent(&here).0;
            assert_eq!((&*prompt.text, prompt.permissions, prompt.agent), ("theirs", None, None));
        }
    }
    // Other picks stay with the words, and show before they go out.
    let plan = other(Some(PermissionMode::AskFirst));
    let mut here = here(&plan, "mine");
    let shown = words(&mut here);
    assert!(shown.contains("Will be sent with") && shown.contains("Wide"), "{shown}");
    assert_eq!(draft(&here).pick, Picked::default());
    settle(&mut here);
    click(&mut here, "again-ses_lighthouse-0");
    let prompt = sent(&here).0;
    assert_eq!((prompt.agent.as_deref(), prompt.model), (Some("plan"), Some(model("garden", "wide"))));
    click(&mut here, "send-ses_lighthouse");
    let prompt = sent(&here).0;
    assert_eq!((&*prompt.text, prompt.agent, prompt.permissions), ("mine", None, None));
}

/// The person lowered what the agent may do after the message was listed.
#[test]
fn send_again_never_gives_the_agent_more_rights_either() {
    let mut drawn = on(window(Look::dark(), SESSION));
    let may = |drawn: &mut Drawn, mode| {
        let known = drawn.state.store.session(SESSION).unwrap().clone();
        hear(drawn, Update::Session(Box::new(Session { permissions: Some(mode), ..known })));
    };
    may(&mut drawn, PermissionMode::FullAccess);
    type_in(&mut drawn, "mine");
    let draft = format!(
        r#"{{"session":"{SESSION}","window":"old","written":{{"text":"theirs"}},"pick":{{"permissions":"accept_edits"}}}}"#
    );
    drawn.state.kept.insert("text-box".into(), serde_json::json!({ "drafts": { "a": draft } }));
    drawn_again(&mut drawn);
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("Will be sent with"));
    may(&mut drawn, PermissionMode::AskFirst);
    assert!(!words(&mut drawn).contains("Will be sent with"));
    click(&mut drawn, "again-ses_lighthouse-0");
    let prompt = sent(&drawn).0;
    assert_eq!((&*prompt.text, prompt.permissions), ("theirs", None));
}

/// It opened and wrote something after this one had looked, so this one doesn't know of it.
#[test]
fn the_drafts_of_a_window_that_opened_later_show_up_too() {
    let mut first = on(window(Look::dark(), SESSION));
    first.state.part.keeping.is_open = |_| false;
    poll(&mut first);
    let mut later = on(window(Look::dark(), SESSION));
    later.state.part.keeping.window = "later".into();
    type_in(&mut later, "from the later one");
    crate::save(&mut later.state);
    first.state.kept = later.state.kept.clone();
    wait(&mut first, 9.0);
    assert_eq!(text(&first), "");
    wait(&mut first, 1.5);
    assert_eq!(text(&first), "from the later one");
}

/// From the moment it takes a draft over, another window sees that. A crash right after that loses nothing.
#[test]
fn a_draft_that_is_taken_over_is_never_nowhere() {
    let mut one = on(window(Look::dark(), SESSION));
    type_in(&mut one, "half a thought");
    crate::save(&mut one.state);
    let mut two = window(Look::dark(), SESSION);
    (two.kept, two.part.keeping.window) = (one.state.kept.clone(), "two".into());
    two.part.keeping.is_open = |_| false;
    crate::poll(&mut two, &mut Tx::default());
    let written = &two.part.keeping.written;
    assert!(written.len() > 1, "taken over, and then kept with its own");
    for written in written {
        let drafts: Vec<&str> =
            written["drafts"].as_object().unwrap().values().map(|draft| draft.as_str().unwrap()).collect();
        let [draft] = drafts[..] else { panic!("{drafts:?}") };
        assert!(draft.contains(r#""window":"two""#) && draft.contains("half a thought"), "{draft}");
    }
}

#[test]
fn what_can_not_be_kept_is_not_tried_with_every_word() {
    let mut stage = window(Look::dark(), SESSION);
    stage.kept.insert("text-box".into(), serde_json::json!({ "aside": "?" }));
    let mut drawn = on(stage);
    for _ in 0..30 {
        type_in(&mut drawn, "a");
        // A pause that is long enough to keep what was written.
        for _ in 0..3 {
            wait(&mut drawn, 0.5);
        }
    }
    // It also looks for drafts of other windows every ten seconds.
    let tries = drawn.state.part.keeping.written.len();
    assert!((5..=12).contains(&tries), "{tries} times in 45 seconds");
}

/// The disk can be full for a while.
#[test]
fn what_could_not_be_kept_is_kept_later_and_said_once() {
    let mut stage = window(Look::dark(), SESSION);
    stage.kept.insert("text-box".into(), "?".into());
    let mut drawn = on(stage);
    poll(&mut drawn);
    type_in(&mut drawn, "Hello");
    for _ in 0..40 {
        wait(&mut drawn, 0.5);
    }
    let said = drawn.state.done.iter().filter(|done| matches!(done, Done::Said(why) if why.contains("isn't kept")));
    assert_eq!((said.count(), &drawn.state.kept["text-box"]), (1, &serde_json::json!("?")));
    drawn.state.kept.clear();
    for _ in 0..30 {
        wait(&mut drawn, 0.5);
    }
    assert_eq!(text(&next_window(&drawn)), "Hello");
}

/// Chips that don't fit their text brought the window down at every start.
#[test]
fn a_window_opens_whatever_was_kept() {
    for chips in ["[[0,99,{\"file\":\"a\"}]]", "[[1,2,{\"file\":\"a\"}]]", "[[5,3,{\"file\":\"a\"}]]"] {
        let draft = format!(r#"{{"session":"{SESSION}","window":"old","written":{{"text":"żółw","chips":{chips}}}}}"#);
        let mut stage = window(Look::dark(), SESSION);
        stage.kept.insert("text-box".into(), serde_json::json!({ "drafts": { "a": draft } }));
        let mut drawn = draw(stage, SIZE, crate::scenes::draw);
        poll(&mut drawn);
        assert_eq!(text(&drawn), "żółw");
    }
}

/// A crash can come within the second after which a draft is kept.
#[test]
fn a_message_that_went_out_is_never_a_draft_again() {
    let mut drawn = on(window(Look::dark(), SESSION));
    poll(&mut drawn);
    type_in(&mut drawn, "Hello");
    wait(&mut drawn, 1.0);
    wait(&mut drawn, 1.0);
    press(&mut drawn, Key::Enter);
    let mut next = next_window(&drawn);
    assert_eq!((text(&next).as_str(), beside(&next)), ("", vec!["Hello".to_owned()]));
    assert!(words(&mut next).contains("Maybe sent"));
    // The conversation has it.
    let messages = vec![says(&sent(&drawn).0.id, "Hello")];
    hear(&mut next, Update::Messages { session: SESSION.into(), messages, older: false });
    assert!(beside(&next).is_empty());
}

/// The list of conversations comes after the drafts.
#[test]
fn a_draft_knows_that_its_conversation_has_begun() {
    let mut drawn = on(window(Look::dark(), SESSION));
    poll(&mut drawn);
    type_in(&mut drawn, "Hello");
    crate::save(&mut drawn.state);
    let mut next = window(Look::dark(), SESSION);
    (next.kept, next.part.keeping.window) =
        (drawn.state.kept.clone(), format!("after {}", drawn.state.part.keeping.window));
    next.part.keeping.is_open = |_| false;
    next.store = Default::default();
    next.settings = Settings { model: Some(model("harbor", "small")), ..Settings::default() };
    let mut next = draw(next, SIZE, crate::scenes::draw);
    poll(&mut next);
    assert!(draft(&next).has_begun());
    click(&mut next, "send-ses_lighthouse");
    // Not `Start`, and it leaves the model as it is.
    assert_eq!((sent(&next).0.text.as_str(), sent(&next).0.model), ("Hello", None));
}

#[test]
fn somebody_who_never_stops_typing_is_kept_too() {
    let mut drawn = on(window(Look::dark(), SESSION));
    poll(&mut drawn);
    for _ in 0..25 {
        type_in(&mut drawn, "a");
        wait(&mut drawn, 0.5);
    }
    assert!(text(&next_window(&drawn)).len() >= 15);
}

#[test]
fn large_files_are_read_again_from_where_they_are() {
    let folder = std::env::temp_dir().join(format!("text-box-large-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("large.txt");
    std::fs::write(&path, "foo").unwrap();
    let large = |name: &str, path: Option<String>| {
        let file =
            types::Attachment { name: name.into(), mime: "a/b".into(), data: Some("A".repeat(crate::keep::MOST)) };
        Attached { path, ..file.into() }
    };
    let mut drawn = on(window(Look::dark(), SESSION));
    poll(&mut drawn);
    change(&mut drawn, |draft| {
        draft.attach(picture().into());
        draft.attach(large("large.txt", Some(path.to_str().unwrap().into())));
        draft.attach(large("pasted.png", None));
    });
    crate::save(&mut drawn.state);
    let next = next_window(&drawn);
    let files: Vec<_> =
        draft(&next).files.iter().map(|file| (&*file.name, file.data.as_deref().unwrap().len())).collect();
    assert_eq!(files, [("harbor.png", 64_000), ("large.txt", 4)]);
    assert!(matches!(last(&next), Done::Said(why) if why.contains("pasted.png") && !why.contains("large.txt")));
    std::fs::remove_dir_all(folder).unwrap();
}

// Who answers

fn pick(drawn: &mut Drawn, key: &str) {
    click(drawn, &format!("pick-{}-{key}", here(drawn)));
    drawn.frame(1.0);
}

#[test]
fn one_model_can_be_picked_through_either_provider() {
    let mut drawn = on(with(Look::dark(), SESSION, "Hello"));
    assert!(words(&mut drawn).contains("Large, Harbor Max"), "the button says through whom");
    click(&mut drawn, "model-ses_lighthouse");
    let shown = words(&mut drawn);
    assert!(!shown.contains("signed out") && shown.contains("Connect one"), "{shown}");
    let searched = |drawn: &mut Drawn, name: &str| {
        let name = name.to_owned();
        drawn.update(move |s, _| s.part.menu.as_mut().unwrap().search = TextEdit::new(&name));
        drawn.frame(0.1);
        words(drawn)
    };
    assert!(searched(&mut drawn, "orch").contains("Orchard · signed out"));
    let nothing = searched(&mut drawn, "zebra");
    assert!(nothing.contains("Nothing found.") && !nothing.contains("Connect one"), "{nothing}");
    searched(&mut drawn, "");
    pick(&mut drawn, "all:garden/large");
    assert!(words(&mut drawn).contains("Large, Garden API"));
    click(&mut drawn, "text-box-ses_lighthouse/prompt");
    press(&mut drawn, Key::Enter);
    let high = ModelChoice { effort: Some("high".into()), ..model("garden", "large") };
    assert_eq!(sent(&drawn).0.model, Some(high), "the effort stays when the model has it");
}

#[test]
fn a_press_anywhere_in_the_text_box_puts_the_cursor_there() {
    for (size, look) in [((420.0, 460.0), Look::dark()), ((350.0, 460.0), Look::dark().for_touch())] {
        let mut drawn = draw(with(look, SESSION, "Hello"), size, crate::scenes::draw);
        drawn.update(|_, tx| tx.blur());
        drawn.frame(0.1);
        assert!(!draft(&drawn).edit.focused);
        // On the line of the buttons, between them.
        let ([x, y, _, h], _) = drawn.presented("buttons-ses_lighthouse").unwrap();
        drawn.pointer_down(x + 4.0, y + h / 2.0);
        drawn.pointer_up(x + 4.0, y + h / 2.0);
        drawn.frame(0.1);
        assert!(draft(&drawn).edit.focused, "{size:?}");
        assert_eq!(draft(&drawn).edit.range(), (5, 5));
        assert!(drawn.state.part.menu.is_none(), "no button took it");
    }
}

#[test]
fn a_press_beside_the_buttons_leaves_the_cursor_of_whoever_writes() {
    let mut drawn = draw(with(Look::dark(), SESSION, "abcdefgh"), (420.0, 460.0), crate::scenes::draw);
    click(&mut drawn, "text-box-ses_lighthouse/prompt");
    for selected in [(1, 1), (2, 5)] {
        change(&mut drawn, |draft| draft.edit.set_selection(selected.0, selected.1));
        drawn.frame(0.1);
        let ([x, y, _, h], _) = drawn.presented("buttons-ses_lighthouse").unwrap();
        drawn.pointer_down(x + 4.0, y + h / 2.0);
        drawn.frame(0.1);
        drawn.pointer_up(x + 4.0, y + h / 2.0);
        drawn.frame(0.1);
        assert!(draft(&drawn).edit.focused);
        assert_eq!(draft(&drawn).edit.range(), selected);
    }
}

#[test]
fn without_a_provider_the_message_stays_and_what_to_do_stands_above_it() {
    let mut stage = with(Look::dark(), SESSION, "Light the harbor.");
    let known = stage.store.catalog("/work/lighthouse").unwrap().clone().unwrap();
    let hear = |stage: &mut Window, models: Vec<types::Model>| {
        let catalog = Ok(types::Catalog { models, ..known.clone() });
        stage.hear(Update::Catalog { directory: "/work/lighthouse".into(), catalog });
    };
    hear(&mut stage, Vec::new());
    let mut drawn = on(stage);
    // While the server starts, its first list can be empty.
    let later = |drawn: &mut Drawn, seconds: f64| {
        drawn.state.clock += seconds;
        drawn.update(|s, tx| _ = crate::poll(s, tx));
        drawn.frame(0.1);
    };
    later(&mut drawn, 0.0);
    later(&mut drawn, 1.5);
    assert!(!words(&mut drawn).contains("no AI provider is connected"));
    // Whoever wants to send something is told at once.
    let mut sends = with(Look::dark(), SESSION, "Light the harbor.");
    hear(&mut sends, Vec::new());
    let mut sends = on(sends);
    press(&mut sends, Key::Enter);
    assert!(words(&mut sends).contains("no AI provider is connected") && text(&sends) == "Light the harbor.");
    later(&mut sends, 0.0);
    assert!(words(&mut sends).contains("no AI provider is connected"));
    later(&mut drawn, 1.0);
    assert!(words(&mut drawn).contains("no AI provider is connected"));
    // They were there, and are gone for a moment.
    drawn.update(|s, _| hear(s, known.models.clone()));
    later(&mut drawn, 1.0);
    drawn.update(|s, _| hear(s, Vec::new()));
    later(&mut drawn, 1.0);
    assert!(!words(&mut drawn).contains("no AI provider is connected"));
    later(&mut drawn, 2.5);
    let shown = words(&mut drawn);
    assert!(shown.contains("no AI provider is connected"), "{shown}");
    press(&mut drawn, Key::Enter);
    assert_eq!(draft(&drawn).edit.text, "Light the harbor.");
    assert!(
        matches!(last(&drawn), Done::Sent(Ask::Catalog { .. })),
        "somebody may have connected one: {:?}",
        last(&drawn)
    );
    click(&mut drawn, "connect-ses_lighthouse");
    let went = |drawn: &Runtime<Window>| {
        drawn.state.done.iter().filter(|done| **done == Done::Went(Place::Accounts(None))).count()
    };
    assert_eq!(went(&drawn), 1);
    drawn.update(|s, _| s.place = Place::Session(SESSION.into()));
    drawn.frame(1.0);

    // The list has only the row that leads to a provider, and the arrows have nowhere else to go.
    click(&mut drawn, "model-ses_lighthouse");
    drawn.frame(1.0);
    press(&mut drawn, Key::Down);
    press(&mut drawn, Key::Up);
    press(&mut drawn, Key::Enter);
    assert_eq!(went(&drawn), 2);
    drawn.update(|s, _| s.place = Place::Session(SESSION.into()));
    assert_eq!(draft(&drawn).edit.text, "Light the harbor.");

    drawn.update(|s, _| hear(s, known.models.clone()));
    drawn.frame(0.1);
    assert!(!words(&mut drawn).contains("no model provider"));
    click(&mut drawn, "text-box-ses_lighthouse/prompt");
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).0.text, "Light the harbor.");
}

#[test]
fn a_running_thread_gets_another_model_effort_and_permissions_with_the_next_message() {
    let mut drawn = on(with(Look::dark(), HARBOR, "Go on"));
    works(&mut drawn);
    press_with(&mut drawn, Key::Command('m'), CTRL_SHIFT);
    let shown = words(&mut drawn);
    assert!(shown.contains("Small Too small (148k of 100k)"), "{shown}");
    type_in(&mut drawn, "wide");
    press(&mut drawn, Key::Enter);
    drawn.frame(1.0);
    click(&mut drawn, "effort-ses_harbor");
    let shown = words(&mut drawn);
    assert!(shown.contains("Low") && !shown.contains("Medium"), "only what the model has: {shown}");
    pick(&mut drawn, "Low");
    click(&mut drawn, "permissions-ses_harbor");
    pick(&mut drawn, "Full access");
    click(&mut drawn, "send-ses_harbor");
    // Not in the middle of the work, and the person says what else.
    assert_eq!((asked(&drawn).len(), text(&drawn).as_str()), (0, "Go on"));
    settle(&mut drawn);
    click(&mut drawn, "pick-ses_harbor-later");
    turn_ends(&mut drawn, Outcome::Succeeded, true);
    let prompt = sent(&drawn).0;
    let wide = ModelChoice { effort: Some("low".into()), ..model("garden", "wide") };
    assert_eq!((prompt.model.clone(), prompt.permissions), (Some(wide), Some(PermissionMode::FullAccess)));

    // Once it runs with them, a change made elsewhere shows.
    let known = drawn.state.store.session(HARBOR).unwrap().clone();
    let runs = |model| Update::Session(Box::new(Session { model, permissions: prompt.permissions, ..known.clone() }));
    hear(&mut drawn, runs(prompt.model.clone()));
    hear(&mut drawn, runs(Some(model("harbor", "small"))));
    assert_eq!(crate::choice(&drawn.state, HARBOR).model, Some(model("harbor", "small")));
}

#[test]
fn a_model_without_the_effort_starts_with_its_own() {
    let mut drawn = command(SESSION, "/model small");
    assert_eq!(draft(&drawn).pick.model, Some(model("harbor", "small")));
    assert!(drawn.find("effort-ses_lighthouse").is_none(), "it has none to pick");
    press(&mut drawn, Key::Enter);
}

#[test]
fn favorites_stay_and_stand_first() {
    let mut drawn = on(window(Look::dark(), SESSION));
    click(&mut drawn, "model-ses_lighthouse");
    click(&mut drawn, "star-ses_lighthouse-all:garden/wide");
    assert_eq!(drawn.state.settings.favorites, [model("garden", "wide")]);
    drawn.frame(1.0);
    let (first, second) = ("pick-ses_lighthouse-favorite:garden/wide", "pick-ses_lighthouse-all:harbor/large");
    assert!(drawn.find(first).unwrap().1 < drawn.find(second).unwrap().1);
    click(&mut drawn, "star-ses_lighthouse-favorite:garden/wide");
    assert_eq!(drawn.state.settings.favorites, []);
}

#[test]
fn a_click_beside_a_list_closes_it() {
    let mut drawn = on(window(Look::dark(), SESSION));
    click(&mut drawn, "model-ses_lighthouse");
    drawn.pointer_down(20.0, 20.0);
    drawn.pointer_up(20.0, 20.0);
    drawn.frame(FRAME);
    assert!(drawn.state.part.menu.is_none());
    type_in(&mut drawn, "Hello");
    assert_eq!(text(&drawn), "Hello", "the text box has the keyboard again");
}

#[test]
fn how_full_a_thread_is_follows_the_model_that_is_picked() {
    let mut stage = window(Look::dark(), SESSION);
    let context = Context { used: 100_000, holds: Some(1_000_000) };
    stage.hear(Update::Context { session: SESSION.into(), context });
    let mut drawn = on(stage);
    assert!(words(&mut drawn).contains("100k of 1M context used"));
    change(&mut drawn, |draft| draft.pick.model = Some(model("garden", "wide")));
    assert!(words(&mut drawn).contains("100k of 200k context used"));
}

// Dictation

fn hears(drawn: &mut Drawn, heard: Heard) {
    drawn.state.part.ears = Box::new(Script(vec![heard]));
    poll(drawn);
}

#[test]
fn words_appear_while_the_user_speaks_and_stay_to_be_edited() {
    let mut drawn = on(with(Look::dark(), SESSION, "Now: End"));
    change(&mut drawn, |draft| draft.edit.set_caret(4));
    press_with(&mut drawn, Key::Command('d'), CTRL_SHIFT);
    hears(&mut drawn, Heard::Ready);
    assert!(words(&mut drawn).contains("Listening."));
    hears(&mut drawn, Heard::SoFar("light".into()));
    assert_eq!(text(&drawn), "Now: light End");
    hears(&mut drawn, Heard::SoFar("light it when".into()));
    press(&mut drawn, Key::Enter);
    assert_eq!(asked(&drawn), [], "Enter only ends it");
    poll(&mut drawn);
    assert_eq!(text(&drawn), "Now: Light it when the sun is down. End");
    type_in(&mut drawn, "!");
    assert_eq!(text(&drawn), "Now: Light it when the sun is down.! End");
}

#[test]
fn escape_throws_a_dictation_away() {
    let mut drawn = on(with(Look::dark(), SESSION, "Before"));
    click(&mut drawn, "dictate-ses_lighthouse");
    hears(&mut drawn, Heard::SoFar("and more".into()));
    assert_eq!(text(&drawn), "Before and more");
    click(&mut drawn, "text-box-ses_lighthouse/prompt");
    press(&mut drawn, Key::Escape);
    assert_eq!(text(&drawn), "Before");
    hears(&mut drawn, Heard::All("and more".into()));
    assert_eq!(text(&drawn), "Before", "what still comes isn't wanted");
}

#[test]
fn without_hex_the_microphone_says_so() {
    let mut stage = window(Look::dark(), SESSION);
    let why = "Hex isn't running. Start it to dictate.";
    stage.part.ears = Box::new(Script(vec![Heard::Failed(why.into())]));
    let mut drawn = on(stage);
    click(&mut drawn, "dictate-ses_lighthouse");
    poll(&mut drawn);
    assert!(words(&mut drawn).contains(why));
    type_in(&mut drawn, "Then I type");
    assert_eq!(text(&drawn), "Then I type");
}

#[test]
fn a_failed_dictation_can_be_closed_with_the_mouse_and_the_keyboard() {
    for by_key in [false, true] {
        let mut drawn = on(crate::scenes::no_sound(Look::dark()));
        let close = "deaf-close-ses_lighthouse";
        type_in(&mut drawn, "!");
        assert!(words(&mut drawn).contains("no sound"), "nobody misses it because they type");
        let before = draft(&drawn).written();
        assert_eq!((&*before.text, before.files.len()), ("Is the lamp lit at dusk?!", 1));
        let tree = drawn.accessibility_tree();
        assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Close this message")));
        if by_key {
            let leads = (0..40).any(|_| {
                press(&mut drawn, Key::Tab);
                let mut there = false;
                drawn.update(|_, tx| there = tx.focused().is_some_and(|at| at.ends_with(close)));
                there
            });
            assert!(leads, "Tab leads to it");
            press(&mut drawn, Key::Text(" ".into()));
        } else {
            click(&mut drawn, close);
        }
        drawn.frame(1.0);
        assert!(!words(&mut drawn).contains("no sound"), "by key: {by_key}");
        assert!(drawn.find(close).is_none());
        assert_eq!((draft(&drawn).written(), asked(&drawn)), (before, vec![]));
        type_in(&mut drawn, "?");
        assert!(text(&drawn).contains('?'), "the text has the keyboard again");
    }
}

#[test]
fn a_failed_dictation_is_forgotten_with_the_next_one_which_can_fail_too() {
    let mut drawn = on(crate::scenes::no_sound(Look::dark()));
    click(&mut drawn, "dictate-ses_lighthouse");
    hears(&mut drawn, Heard::Ready);
    let said = words(&mut drawn);
    assert!(said.contains("Listening.") && !said.contains("no sound"), "{said}");
    for why in ["Hex couldn't start: lamp-is-out.", "Hex couldn't start: lamp-is-out."] {
        hears(&mut drawn, Heard::Failed(why.into()));
        assert!(words(&mut drawn).contains(why));
        click(&mut drawn, "deaf-close-ses_lighthouse");
        assert!(!words(&mut drawn).contains(why));
        click(&mut drawn, "dictate-ses_lighthouse");
    }
}

#[test]
fn a_failed_dictation_is_forgotten_once_a_message_is_sent() {
    let mut drawn = on(crate::scenes::no_sound(Look::dark()));
    press(&mut drawn, Key::Enter);
    let id = sent(&drawn).0.id;
    assert!(!words(&mut drawn).contains("no sound"));
    // That the message wasn't sent is still wrong, so it can't be closed.
    let why = Refusal::Failed("no connection".into());
    let (session, text) = (SESSION.into(), "Is the lamp lit at dusk?".into());
    hear(&mut drawn, Update::NotSent { session, message: id, text, files: vec![picture()], why });
    assert!(words(&mut drawn).contains("no connection"));
    assert!(drawn.find("deaf-close-ses_lighthouse").is_none());
    // One about dictation stands in front of it only until it is closed.
    click(&mut drawn, "dictate-ses_lighthouse");
    hears(&mut drawn, Heard::Failed("Hex heard nothing.".into()));
    click(&mut drawn, "deaf-close-ses_lighthouse");
    assert!(words(&mut drawn).contains("no connection"));
}

#[test]
fn a_dictation_that_makes_way_leaves_its_words() {
    let mut drawn = on(with(Look::dark(), SESSION, "Before"));
    // The user may have stopped it already, and wait for the last words.
    for ends in [false, true] {
        click(&mut drawn, "dictate-ses_lighthouse");
        hears(&mut drawn, Heard::SoFar("and more".into()));
        if ends {
            click(&mut drawn, "dictate-ses_lighthouse");
        }
        drawn.update(|s, _| dictation::leave(s));
        assert!(!dictation::goes_on(&drawn.state));
        hears(&mut drawn, Heard::All("something else".into()));
    }
    assert_eq!(text(&drawn), "Before and more and more");
    type_in(&mut drawn, "!");
    assert!(text(&drawn).contains('!'), "it can be written in again");
}

#[test]
fn a_dictation_into_a_message_that_waits_leaves_its_words_there() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    click(&mut drawn, "change-ses_harbor-msg_3");
    let before = drawn.state.part.draft(HARBOR).unwrap().edit.text.clone();
    drawn.update(|s, _| dictation::toggle(s, HARBOR));
    hears(&mut drawn, Heard::SoFar("and more".into()));
    drawn.update(|s, _| dictation::leave(s));
    let draft = drawn.state.part.draft(HARBOR).unwrap();
    assert_eq!((&*draft.edit.text, draft.changing()), (&*format!("{before} and more"), Some("msg_3")));
}

#[test]
fn a_message_that_comes_back_does_not_mix_with_the_words() {
    let mut drawn = on(with(Look::dark(), SESSION, "sent"));
    press(&mut drawn, Key::Enter);
    let id = sent(&drawn).0.id;
    click(&mut drawn, "dictate-ses_lighthouse");
    hears(&mut drawn, Heard::SoFar("light".into()));
    let why = Refusal::Failed("no connection".into());
    hear(
        &mut drawn,
        Update::NotSent { session: SESSION.into(), message: id, text: "sent".into(), files: Vec::new(), why },
    );
    hears(&mut drawn, Heard::All("Light it.".into()));
    assert_eq!((text(&drawn).as_str(), beside(&drawn)), ("Light it.", vec!["sent".to_owned()]));
}

// The window around it

#[test]
fn two_text_boxes_on_screen_do_not_mix() {
    use rune::{col, row};
    let mut stage = window(Look::dark(), SESSION);
    stage.part.insert(Draft::new("ses_first_room".into(), "/work/lighthouse".into()));
    let both = |s: &Window, _: &mut rune::Cx<Window>| {
        let half = |session| col().w(370.0).child(crate::view(s, session));
        row().w_full().h_full().items_end().child(half(SESSION)).child(half("ses_first_room"))
    };
    let mut drawn = draw(stage, SIZE, both);
    click(&mut drawn, "text-box-ses_first_room/prompt");
    type_in(&mut drawn, "there");
    click(&mut drawn, "text-box-ses_lighthouse/prompt");
    type_in(&mut drawn, "here");
    let text = |drawn: &Drawn, session: &str| drawn.state.part.draft(session).unwrap().edit.text.clone();
    assert_eq!((text(&drawn, SESSION), text(&drawn, "ses_first_room")), ("here".into(), "there".into()));
    // The keyboard goes back to the text box that the list belongs to.
    click(&mut drawn, "model-ses_first_room");
    press(&mut drawn, Key::Escape);
    drawn.frame(1.0);
    type_in(&mut drawn, "!");
    assert_eq!(text(&drawn, "ses_first_room"), "there!");
}

#[test]
fn f6_leads_to_the_text_and_not_to_the_first_button() {
    let mut stage = window(Look::dark(), SESSION);
    let writes = stage.part.draft_mut(SESSION).unwrap();
    writes.attach(picture().into());
    writes.edit.focused = false;
    let mut drawn = draw(stage, SIZE, crate::scenes::draw);
    press(&mut drawn, Key::Function(6));
    type_in(&mut drawn, "Hello");
    // The arrows still move in the text only.
    for key in [Key::Left, Key::Home, Key::Down, Key::End] {
        press(&mut drawn, key);
    }
    type_in(&mut drawn, "!");
    assert_eq!(text(&drawn), "Hello!");
}

#[test]
fn everything_fits_a_narrow_column() {
    for width in [300.0, 340.0, 480.0, 760.0] {
        let mut drawn = draw(with(Look::dark(), HARBOR, "Hello"), (width, 500.0), crate::scenes::draw);
        for key in ["add", "model", "permissions", "dictate", "send"] {
            let (x, y) = drawn.find(&format!("{key}-{HARBOR}")).unwrap_or_else(|| panic!("{key} is missing"));
            assert!((0.0..width).contains(&x) && (0.0..500.0).contains(&y), "{key} is at {x}, {y} of {width}");
        }
        click(&mut drawn, &format!("dictate-{HARBOR}"));
        assert!(drawn.state.part.listening.is_some(), "the last button works at {width}");
    }
}

/// On the phone, whatever is touched is at least 44 units tall, and inside the window.
#[test]
fn a_finger_finds_everything() {
    let look = Look::dark().for_touch();
    let mut stage = with(look, HARBOR, "Hello");
    stage.part.draft_mut(HARBOR).unwrap().attach(picture().into());
    let mut drawn = draw(stage, (390.0, 800.0), crate::scenes::draw);
    let mut seen = 0;
    for list in ["", "add", "model", "effort", "permissions", "full"] {
        if !list.is_empty() {
            click(&mut drawn, &format!("{list}-{HARBOR}"));
            drawn.frame(1.0);
        }
        for (_, node) in drawn.accessibility_tree().nodes {
            let role = format!("{:?}", node.role());
            let touched = ["Button", "ListBoxOption"].contains(&&*role);
            let Some(bounds) = node.bounds().filter(|_| touched) else { continue };
            let named = node.label().unwrap_or_default();
            seen += 1;
            assert!(bounds.y1 - bounds.y0 >= 43.9, "{named} ({role}) is {} tall", bounds.y1 - bounds.y0);
            assert!(bounds.x0 >= 0.0 && bounds.x1 <= 390.0, "{named} ({role}): {bounds:?}");
        }
        press(&mut drawn, Key::Escape);
        drawn.frame(1.0);
    }
    assert!(seen > 30, "only {seen} were looked at");
    let said = words(&mut drawn);
    assert!(!said.contains("Enter:"), "{said}");
}

#[test]
fn nothing_is_drawn_once_all_is_still() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    click(&mut drawn, "model-ses_harbor");
    press(&mut drawn, Key::Escape);
    drawn.set_system_reduced_motion(false);
    drawn.pointer_down(5.0, 5.0);
    drawn.pointer_up(5.0, 5.0);
    let busy = (0..600).take_while(|_| drawn.frame(FRAME)).count();
    assert!(busy < 300, "it asked for {busy} frames");
}

#[test]
fn what_comes_in_for_a_deleted_conversation_goes_to_the_one_in_its_place() {
    let mut drawn = on(with(Look::dark(), SESSION, "About the lamp:"));
    click(&mut drawn, "dictate-ses_lighthouse");
    hears(&mut drawn, Heard::SoFar("light".into()));
    drawn.update(|s, tx| {
        s.part.reading = crate::files::Reading::stuck(SESSION);
        let moved =
            s.part.draft(SESSION).unwrap().moved_to("ses_new".into(), "/work".into(), Some(types::Deleted::default()));
        s.part.insert(moved);
        crate::hear(s, &Update::Gone(SESSION.into()), tx);
        s.part.remove(SESSION);
        s.place = Place::Session("ses_new".into());
    });
    // Whoever reads this file knows only the old name.
    drawn.update(|s, _| s.part.reading.ends(picture().into()));
    hears(&mut drawn, Heard::All("Light it.".into()));
    assert_eq!((text(&drawn).as_str(), draft(&drawn).files.len()), ("About the lamp: Light it.", 1));
    assert!(!draft(&drawn).listens);
}

#[test]
fn a_conversation_that_is_gone_is_not_listened_for() {
    let mut drawn = on(window(Look::dark(), SESSION));
    click(&mut drawn, "dictate-ses_lighthouse");
    let gone = Update::Gone(SESSION.into());
    drawn.update(|s, tx| crate::hear(s, &gone, tx));
    assert!(drawn.state.part.listening.is_none());
    let mut state = State::default();
    state.insert(Draft::new("ses_a".into(), "/a".into()));
    assert!(state.remove("ses_a").is_some() && state.draft("ses_a").is_none());
}

#[test]
fn a_message_that_waits_with_files_says_so() {
    let mut drawn = on(window(Look::dark(), HARBOR));
    let message = UserMessage { id: "msg_9".into(), text: "See".into(), files: vec![picture()], ..Default::default() };
    let waiting = vec![Waiting { message, when: When::Queued }];
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting });
    assert!(drawn.find("waits-ses_harbor-msg_9").is_some());
}

const ELSEWHERE: &str = "ses_elsewhere";

/// The chat of the harbor, that of the lighthouse beside it as on the display, and a field of somebody else.
fn two_chats(s: &Window, _: &mut rune::Cx<Window>) -> rune::El {
    let edit = &s.part.draft(ELSEWHERE).unwrap().edit;
    let field = rune::text_input(edit, look::text::BODY)
        .key("elsewhere")
        .size(100.0, 30.0)
        .on_edit(|s: &mut Window| &mut s.part.draft_mut(ELSEWHERE).unwrap().edit);
    let chat = |session: &str| rune::col().w(400.0).child(crate::view(s, session));
    rune::row().w_full().h_full().child(chat(HARBOR)).child(chat(SESSION)).child(field)
}

#[test]
fn escape_stops_the_agent_of_the_text_box_that_has_the_keyboard() {
    let both = || {
        let mut stage = window(Look::dark(), HARBOR);
        for session in [SESSION, ELSEWHERE] {
            stage.part.insert(Draft::new(session.into(), "/work".into()));
        }
        let mut drawn = draw(stage, (1000.0, 700.0), two_chats);
        for session in [HARBOR, SESSION] {
            hear(&mut drawn, Update::Works { session: session.into(), works: true });
        }
        drawn
    };
    let stops = |drawn: &Drawn| {
        let asked = asked(drawn).into_iter();
        asked.filter(|ask| matches!(ask, Ask::Stop { .. })).collect::<Vec<_>>()
    };
    let stop = |session: &str| vec![Ask::Stop { session: session.into() }];
    for session in [HARBOR, SESSION] {
        let mut drawn = both();
        click(&mut drawn, &format!("text-box-{session}/prompt"));
        press(&mut drawn, Key::Escape);
        assert_eq!(stops(&drawn), stop(session));
    }
    // Without the keyboard in either, it is for the conversation.
    let mut drawn = both();
    press(&mut drawn, Key::Escape);
    assert_eq!(stops(&drawn), stop(HARBOR));
    // A field elsewhere only lets go of the keyboard.
    let mut drawn = both();
    click(&mut drawn, "elsewhere");
    assert_eq!(drawn.presented_focus_key(), Some("elsewhere"));
    press(&mut drawn, Key::Escape);
    assert_eq!((stops(&drawn), drawn.presented_focus_key()), (Vec::new(), None));
}

/// Nothing is chosen in a list where nothing fits.
#[test]
fn the_keys_do_nothing_in_a_list_without_entries() {
    for kind in [Kind::Model, Kind::Aside, Kind::Rewind, Kind::Earlier, Kind::Effort, Kind::Agent] {
        for key in [Key::Down, Key::Up, Key::Enter, Key::Tab] {
            let mut drawn = on(window(Look::dark(), HARBOR));
            if let Kind::Effort | Kind::Agent = kind {
                // These have no search, but a server can offer none.
                let folder = draft(&drawn).directory.clone();
                let catalog = Box::new(types::Catalog::default());
                hear(&mut drawn, Update::Catalog { directory: folder, catalog: Ok(*catalog) });
            }
            drawn.update(|s, tx| crate::menu::open(s, HARBOR, kind.clone(), tx));
            drawn.frame(FRAME);
            if let Kind::Model | Kind::Aside | Kind::Rewind | Kind::Earlier = kind {
                type_in(&mut drawn, "qqqq");
            }
            press(&mut drawn, key.clone());
            assert!(drawn.state.part.menu.is_some(), "{kind:?} after {key:?}");
        }
    }
}

/// In a low window the models scroll. The name of the list and its search stay, and it doesn't lie over the text box.
#[test]
fn a_list_without_room_for_all_keeps_its_search_and_leaves_the_text_box() {
    let mut drawn = draw(window(Look::dark(), HARBOR), (760.0, 260.0), crate::scenes::draw);
    drawn.update(|s, tx| crate::menu::open(s, HARBOR, Kind::Model, tx));
    drawn.frame(1.0);
    let sides = |key: String| {
        let found = drawn.elements().into_iter().find(|element| element.key.as_deref() == Some(&*key));
        let [_, y, _, high] = found.unwrap_or_else(|| panic!("{key} is drawn")).rect;
        (y, y + high)
    };
    let (menu, search) = (sides(format!("menu-{HARBOR}")), sides(format!("menu-search-{HARBOR}")));
    let button = sides(format!("model-{HARBOR}"));
    assert!(menu.0 >= 0.0 && search.0 > menu.0 && menu.1 <= button.0, "{menu:?} {search:?} {button:?}");
}

/// The middle of everything with a name that is on screen.
fn places(drawn: &Drawn, size: (f32, f32)) -> Vec<(f32, f32, String)> {
    let mut places: Vec<(f32, f32, String)> = Vec::new();
    for element in drawn.elements() {
        let [x, y, w, h] = element.rect;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        let seen = (0.0..size.0).contains(&x) && (0.0..size.1).contains(&y);
        if let Some(key) = element.key.filter(|_| seen && !places.iter().any(|(a, b, _)| (*a, *b) == (x, y))) {
            places.push((x, y, key));
        }
    }
    places
}

/// A click or a key is on its way when the news comes, and acts on what was drawn before it.
#[test]
fn nothing_acts_on_a_text_box_that_is_gone() {
    survives(|s| {
        let Place::Session(session) = s.place.clone() else { return };
        crate::hear(s, &Update::Gone(session.clone()), &mut Tx::default());
        s.part.remove(&session);
    });
}

/// The same when something else is written by then, or nothing at all.
#[test]
fn nothing_acts_on_what_was_written_before() {
    survives(|s| replace(s, ""));
    survives(|s| replace(s, "/mo"));
    survives(|s| replace(s, "@"));
}

fn replace(s: &mut Window, text: &str) {
    let Place::Session(session) = s.place.clone() else { return };
    let focused = s.part.draft(&session).unwrap().edit.focused;
    let mut draft = Draft::new(session, "/work/lighthouse".into());
    draft.edit.insert(text);
    draft.edit.focused = focused;
    s.part.insert(draft);
}

/// Clicks on everything in every scene and presses every key there, right after `change` and before it is drawn. The
/// change is made to the state itself: `Runtime::update` would draw first.
fn survives(change: fn(&mut Window)) {
    let letters = ["a", "/", "@", " "].map(|letter| (Key::Text(letter.into()), Mods::NONE));
    let plain = [Key::Enter, Key::Tab, Key::Escape, Key::Up, Key::Down, Key::Backspace].map(|key| (key, Mods::NONE));
    let held = ["d", "s"].map(|letter| (Key::Text(letter.into()), CTRL));
    let shifted = ["m", "e", "a"].map(|letter| (Key::Text(letter.into()), CTRL_SHIFT));
    let others = [(Key::Enter, CTRL), (Key::Up, Mods { alt: true, ..Mods::NONE })];
    let keys: Vec<(Key, Mods)> = letters.into_iter().chain(plain).chain(held).chain(shifted).chain(others).collect();
    let scene = |name: &str, size: (f32, f32), make: fn(Look) -> Window| {
        let fresh = || {
            let mut drawn = draw(make(Look::dark()), size, crate::scenes::draw);
            // The rows take a click only when they stand still.
            drawn.frame(1.0);
            drawn.frame(1.0);
            drawn
        };
        for (x, y, key) in places(&fresh(), size) {
            println!("{name}: a click on {key}");
            let mut drawn = fresh();
            change(&mut drawn.state);
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            drawn.frame(FRAME);
        }
        for (key, mods) in &keys {
            println!("{name}: {key:?} with {mods:?}");
            let mut drawn = fresh();
            let session = here(&drawn);
            if drawn.state.part.menu.is_none() {
                click(&mut drawn, &format!("text-box-{session}/prompt"));
            }
            // The next frame takes the key in.
            drawn.key(KeyEvent { key: key.clone(), mods: *mods });
            change(&mut drawn.state);
            drawn.frame(FRAME);
        }
    };
    let scenes = std::sync::Mutex::new(crate::scenes::all());
    let next = || scenes.lock().unwrap().pop();
    let work = || {
        while let Some((name, _, size, make)) = next() {
            scene(name, size, make);
        }
    };
    let side_by_side = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|threads| (0..side_by_side).for_each(|_| _ = threads.spawn(work)));
}

#[test]
fn two_quick_clicks_take_off_one_file() {
    for count in [1, 2] {
        let mut drawn = on(window(Look::dark(), HARBOR));
        change(&mut drawn, |draft| {
            for name in ["a.png", "b.png"].into_iter().take(count) {
                draft.attach(types::Attachment { name: name.into(), ..picture() }.into());
            }
        });
        drawn.frame(1.0);
        let (x, y) = drawn.find("remove-ses_harbor-0").unwrap();
        for _ in 0..2 {
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
        }
        drawn.frame(FRAME);
        let left: Vec<&str> = draft(&drawn).files.iter().map(|file| &*file.name).collect();
        assert_eq!(left, &["b.png"][..count - 1]);
    }
}

/// It stays until the words are gone from here or the user read it, also in the next window.
#[test]
fn a_line_says_where_the_words_of_a_deleted_conversation_come_from() {
    const SAYS: &str = "These words were in #rose-bed, which was deleted.";
    let there = |drawn: &mut Drawn| {
        drawn.update(|s, tx| _ = crate::poll(s, tx));
        drawn.frame(FRAME);
        words(drawn).contains(SAYS)
    };
    let new = || {
        let mut drawn = on(crate::scenes::was_in(Look::dark()));
        assert!(there(&mut drawn));
        drawn
    };
    let mut drawn = new();
    type_in(&mut drawn, "!");
    assert!(there(&mut drawn));
    // What is kept for the next window has it as well, and one without it is read too.
    let saved = draft(&drawn).to_save().unwrap();
    let mut kept = serde_json::to_value(&saved).unwrap();
    let load = |kept: serde_json::Value| {
        let mut next = Draft::new("ses_new".into(), "/work".into());
        next.load(serde_json::from_value(kept).unwrap(), Comes::First);
        next.summary().was_in
    };
    assert_eq!(load(kept.clone()), Some(types::Deleted { name: Some("rose-bed".into()) }));
    kept.as_object_mut().unwrap().remove("was_in").unwrap();
    assert_eq!(load(kept), None);

    click(&mut drawn, "was-in-close-ses_new");
    assert!(!there(&mut drawn) && text(&drawn).starts_with("Plant the roses"), "only the line goes");
    let saved = serde_json::to_value(draft(&drawn).to_save().unwrap()).unwrap();
    let mut next = Draft::new("ses_new".into(), "/work".into());
    next.load(serde_json::from_value(saved).unwrap(), Comes::First);
    assert!(draft(&drawn).summary().replaces && next.summary().replaces, "it still begins in the place of that one");
    assert_eq!(draft(&drawn).to_save().map(|saved| load(serde_json::to_value(saved).unwrap())), Some(None));

    // The words go out, or the user takes them away. Others that are written after that are not from there.
    for sends in [true, false] {
        let mut drawn = new();
        if sends {
            press(&mut drawn, Key::Enter);
        } else {
            change(&mut drawn, |draft| draft.edit = TextEdit::new(""));
        }
        drawn.update(|s, tx| _ = crate::poll(s, tx));
        change(&mut drawn, |draft| draft.edit = TextEdit::new("Something else"));
        assert!(!there(&mut drawn), "sent: {sends}");
    }
}

/// A message that came back is from there as well, and the line stays while it is here.
#[test]
fn the_line_stays_while_a_message_of_the_deleted_conversation_is_here() {
    let mut stage = with(Look::dark(), SESSION, "First");
    crate::submit::send(&mut stage, SESSION, When::Now, &mut Tx::default()).expect("something to send");
    stage.part.draft_mut(SESSION).unwrap().edit = TextEdit::new("Second");
    let was = types::Deleted { name: None };
    let mut moved = stage.part.draft(SESSION).unwrap().moved_to("ses_new".into(), "/work".into(), Some(was.clone()));
    assert_eq!(moved.unarrived_text(), "First\n\nSecond");
    moved.edit = TextEdit::new("");
    assert!(!moved.forget_deleted());
    assert_eq!(moved.summary().was_in, Some(was));
}

// Who answers, and with what

/// A new conversation in the folder of the lighthouse, with Build among the agents.
fn new_one(mut stage: Window, session: &str) -> Drawn {
    let mut catalog = crate::scenes::catalog();
    let known = |id: &str, name: &str| types::Agent {
        id: id.into(),
        name: name.into(),
        description: "The default agent. Executes tools.".into(),
        for_people: true,
        model: None,
    };
    catalog.agents.extend([known("build", "Build"), known("plan", "Plan")]);
    stage.hear(Update::Catalog { directory: "/work/lighthouse".into(), catalog: Ok(catalog) });
    // It is a channel beside the Coordinator's.
    let main = stage.store.session(SESSION).expect("it is in the recording").clone();
    stage.hear(Update::Session(Box::new(types::Session { agent: Some(types::COORDINATOR.into()), ..main })));
    let mut draft = Draft::new(session.into(), "/work/lighthouse".into());
    draft.edit = TextEdit::new("Hello");
    stage.part.insert(draft);
    stage.place = Place::Session(session.into());
    on(stage)
}

/// Until nothing moves any more.
fn rest(drawn: &mut Drawn) {
    (0..60).for_each(|_| _ = drawn.frame(FRAME));
}

fn picks(drawn: &mut Drawn, button: &str, row: &str) {
    let session = here(drawn);
    click(drawn, &format!("{button}-{session}"));
    rest(drawn);
    click(drawn, &format!("pick-{session}-{row}"));
}

/// What a new conversation starts with.
fn begins_with(drawn: &mut Drawn) -> Picked {
    press(drawn, Key::Enter);
    let asked = asked(drawn);
    let Some(Ask::Start(start)) = asked.last() else { panic!("{asked:?}") };
    Picked { agent: start.prompt.agent.clone(), model: start.prompt.model.clone(), permissions: start.permissions }
}

/// Another window, which has only what was kept.
fn later(drawn: &Drawn, settings: Settings) -> Drawn {
    let mut stage = window(Look::dark(), SESSION);
    (stage.kept, stage.settings) = (drawn.state.kept.clone(), settings);
    new_one(stage, "ses_later")
}

/// What stands on the button for the model.
fn model_button(drawn: &mut Drawn) -> String {
    rest(drawn);
    let all = words(drawn);
    let named = all.lines().find_map(|line| line.strip_prefix("Model (")?.split_once("): "));
    named.unwrap_or_else(|| panic!("no button for the model: {all}")).1.to_owned()
}

fn hear_catalog(drawn: &mut Drawn, change: impl FnOnce(&mut types::Catalog)) {
    let mut catalog = drawn.state.store.catalog("/work/lighthouse").unwrap().clone().unwrap();
    change(&mut catalog);
    hear(drawn, Update::Catalog { directory: "/work/lighthouse".into(), catalog: Ok(catalog) });
}

#[test]
fn without_a_choice_the_button_names_the_model_that_answers() {
    let mut drawn = on(crate::scenes::model_default(Look::dark()));
    let standard = |drawn: &Drawn| crate::choice::now(&drawn.state, SESSION).model;
    // The recording's answers came from a model that isn't there any more, so it is the app's own.
    assert_eq!(model_button(&mut drawn), "Large, Harbor Max (default)");
    // It follows when that changes.
    hear_catalog(&mut drawn, |catalog| catalog.default_model = Some(model("garden", "wide")));
    assert_eq!(model_button(&mut drawn), "Wide (default)");
    // The one that answered last here goes on, also when another conversation was used since.
    hear_catalog(&mut drawn, |catalog| {
        catalog.models.push(types::Model { provider: "standin".into(), id: "standin".into(), ..<_>::default() });
        catalog.models.last_mut().unwrap().name = "Stand-in".into();
    });
    assert_eq!(model_button(&mut drawn), "Stand-in (default)");
    // The agent's own comes before both, with its effort.
    let high = ModelChoice { effort: Some("high".into()), ..model("harbor", "small") };
    hear_catalog(&mut drawn, |catalog| catalog.agents[0].model = Some(high.clone()));
    assert_eq!((model_button(&mut drawn), standard(&drawn)), ("Small (default)".into(), Some(high)));
    // One that no provider has is passed over, as the app does.
    hear_catalog(&mut drawn, |catalog| catalog.agents[0].model = Some(model("gone", "gone")));
    assert_eq!(model_button(&mut drawn), "Stand-in (default)");
    // A choice is no default.
    picks(&mut drawn, "model", "all:garden/wide");
    assert_eq!(model_button(&mut drawn), "Wide");
    // Nothing goes out with a message that only the button showed.
    let mut drawn = on(crate::scenes::model_default(Look::dark()));
    type_in(&mut drawn, "Hello");
    press(&mut drawn, Key::Enter);
    assert_eq!(sent(&drawn).0.model, None);
}

/// The name gives way and the mark doesn't: without it nobody sees that the model wasn't chosen.
#[test]
fn a_name_that_is_cut_off_keeps_the_mark_of_the_default() {
    let stage = || {
        let mut stage = crate::scenes::model_default(Look::dark().for_touch());
        let mut catalog = crate::scenes::catalog();
        catalog.models[0].name = "A model with a very long name indeed".into();
        stage.hear(Update::Catalog { directory: "/work/lighthouse".into(), catalog: Ok(catalog) });
        stage
    };
    let whole = rune::text::measure(crate::choice::DEFAULT_MODEL, &[], look::text::SMALL, None).0;
    // From a small phone to one that still has no room for the whole name.
    for width in [320.0, 360.0, 390.0, 430.0] {
        let mut drawn = draw(stage(), (width, 420.0), crate::scenes::draw);
        rest(&mut drawn);
        let [button, mark] = ["model-ses_lighthouse", "model-ses_lighthouse-mark"]
            .map(|key| drawn.presented(key).unwrap_or_else(|| panic!("{key} isn't drawn at {width}")).0);
        assert!(mark[2] >= whole.floor(), "all of it at {width}: {mark:?}");
        assert!(mark[0] >= button[0] && mark[0] + mark[2] <= button[0] + button[2], "inside the button at {width}");
        assert!(button[0] + button[2] <= width, "and the button in the window at {width}: {button:?}");
        assert!(mark[0] - button[0] > 40.0, "something of the name is left before it at {width}");
    }
}

#[test]
fn a_new_conversation_names_the_model_of_who_answers_there() {
    let mut drawn = new_one(crate::scenes::model_default(Look::dark()), "ses_new");
    assert_eq!(model_button(&mut drawn), "Large, Harbor Max (default)");
    let small = model("harbor", "small");
    hear_catalog(&mut drawn, |catalog| {
        catalog.agents.iter_mut().find(|agent| agent.id == "plan").unwrap().model = Some(small);
    });
    assert_eq!(model_button(&mut drawn), "Large, Harbor Max (default)", "another agent answers");
    picks(&mut drawn, "agent", "plan");
    assert_eq!(model_button(&mut drawn), "Small (default)");
    assert_eq!(begins_with(&mut drawn).model, None, "the app decides it, as the button said");
    // What the settings name was chosen.
    let mut stage = crate::scenes::model_default(Look::dark());
    stage.settings.model = Some(model("garden", "wide"));
    assert_eq!(model_button(&mut new_one(stage, "ses_set")), "Wide");
}

#[test]
fn the_button_says_only_model_while_nobody_can_know_which_one_answers() {
    // Just after the start the lists are empty.
    let mut drawn = on(crate::scenes::model_unknown(Look::dark()));
    assert_eq!(model_button(&mut drawn), "Model");
    hear_catalog(&mut drawn, |catalog| *catalog = crate::scenes::catalog());
    assert_eq!(model_button(&mut drawn), "Large, Harbor Max (default)");
    // The app has no model at all.
    hear_catalog(&mut drawn, |catalog| catalog.default_model = None);
    assert_eq!(model_button(&mut drawn), "Model");
    // Who answered last isn't known before the messages are here.
    let mut stage = crate::scenes::model_default(Look::dark());
    let begun = Session { id: "ses_unread".into(), model: None, ..stage.store.session(SESSION).unwrap().clone() };
    stage.hear(Update::Session(Box::new(begun)));
    stage.part.insert(Draft::new("ses_unread".into(), "/work/lighthouse".into()));
    stage.place = Place::Session("ses_unread".into());
    let mut drawn = on(stage);
    assert_eq!(model_button(&mut drawn), "Model");
    let messages = Update::Messages { session: "ses_unread".into(), messages: Vec::new(), older: false };
    hear(&mut drawn, messages);
    assert_eq!(model_button(&mut drawn), "Large, Harbor Max (default)");
}

#[test]
fn a_new_conversation_starts_with_what_was_picked_last_in_its_project() {
    let mut drawn = new_one(window(Look::dark(), SESSION), "ses_new");
    assert_eq!(crate::choice::now(&drawn.state, "ses_new").permissions, None, "nothing was picked in this project");
    picks(&mut drawn, "agent", "build");
    picks(&mut drawn, "model", "all:garden/wide");
    picks(&mut drawn, "effort", "Low");
    picks(&mut drawn, "permissions", "Accept edits");
    let low = ModelChoice { effort: Some("low".into()), ..model("garden", "wide") };
    let all = |permissions| Picked { agent: Some("build".into()), model: Some(low.clone()), permissions };
    let mode = Some(PermissionMode::AcceptEdits);
    assert_eq!(begins_with(&mut later(&drawn, Settings::default())), all(mode));
    // What the settings say after that is newer.
    let settings = Settings { model: Some(model("harbor", "small")), ..Settings::default() };
    assert_eq!(begins_with(&mut later(&drawn, settings)).model, Some(model("harbor", "small")));
    // All rights are given to one conversation, and never go over to the next.
    picks(&mut drawn, "permissions", "Full access");
    assert_eq!(crate::choice::now(&drawn.state, "ses_new").permissions, Some(PermissionMode::FullAccess));
    assert_eq!(begins_with(&mut later(&drawn, Settings::default())), all(Some(PermissionMode::AskFirst)));
    picks(&mut drawn, "permissions", "default");
    assert_eq!(crate::choice::now(&drawn.state, "ses_new").permissions, None);
    assert_eq!(begins_with(&mut later(&drawn, Settings::default())), all(None));
}

/// Whoever writes the file of the window can't give the next agent all rights with it.
#[test]
fn full_access_that_was_kept_is_ask_first() {
    let mut stage = window(Look::dark(), SESSION);
    let last = r#"{"permissions":"full_access","model":{"provider":"gone","id":"gone"},"agent":"gone"}"#;
    let kept = serde_json::json!({"picked": {"/work/lighthouse": last}});
    stage.kept.insert("text-box".into(), kept);
    let mut drawn = new_one(stage, "ses_new");
    let wanted =
        Picked { agent: Some("build".into()), permissions: Some(PermissionMode::AskFirst), ..Picked::default() };
    assert_eq!(begins_with(&mut drawn), wanted, "and nobody has that agent or that model");
}

#[test]
fn the_permissions_that_hold_are_named_and_marked() {
    let mut drawn = new_one(window(Look::dark(), SESSION), "ses_new");
    assert!(words(&mut drawn).contains("without asking (Ctrl+Shift+A): Default permissions"));
    click(&mut drawn, "permissions-ses_new");
    let marked = |drawn: &Drawn| {
        let rows = crate::choice::permissions(&drawn.state, &here(drawn));
        rows.into_iter().filter(|row| row.checked).map(|row| row.title).collect::<Vec<_>>()
    };
    assert_eq!(marked(&drawn), ["Default permissions"]);
    click(&mut drawn, "pick-ses_new-Ask first");
    assert_eq!(marked(&drawn), ["Ask first"]);
    // Nobody can take away again which mode a conversation has.
    let running = on(window(Look::dark(), SESSION));
    assert_eq!(crate::choice::permissions(&running.state, SESSION).len(), 3);
}

#[test]
fn build_is_not_called_the_default_agent() {
    let mut drawn = new_one(window(Look::dark(), SESSION), "ses_new");
    click(&mut drawn, "agent-ses_new");
    let shown = words(&mut drawn);
    assert!(shown.contains("Build Does the work itself") && !shown.contains("The default agent"), "{shown}");
}

/// A list stands above its own button, in sight of what holds now.
#[test]
fn a_list_opens_above_its_button_at_what_is_picked() {
    let mut stage = window(Look::dark(), SESSION);
    let mut catalog = crate::scenes::catalog();
    let one = catalog.models[0].clone();
    catalog.models =
        (0..60).map(|at| types::Model { id: format!("m{at}"), name: format!("M {at}"), ..one.clone() }).collect();
    stage.hear(Update::Catalog { directory: "/work/lighthouse".into(), catalog: Ok(catalog) });
    stage.part.draft_mut(SESSION).unwrap().pick.model = Some(model("harbor", "m47"));
    let mut drawn = on(stage);
    for (button, row) in [("model", "all:harbor/m47"), ("permissions", "Ask first")] {
        click(&mut drawn, &format!("{button}-{SESSION}"));
        rest(&mut drawn);
        let place = |key: &str| drawn.presented(key).unwrap_or_else(|| panic!("{key} is missing")).0;
        let [left, top, wide, high] = place(&format!("menu-{SESSION}"));
        let [x, y, ..] = place(&format!("{button}-{SESSION}"));
        assert!((left - x).abs() < 2.0 && (wide - 360.0).abs() < 2.0, "{button}: {left}, {wide}, and it is at {x}");
        assert!(top + high <= y && y - (top + high) < 10.0, "{button}: {top} and {high}, and it is at {y}");
        let [_, at, _, tall] = place(&format!("pick-{SESSION}-{row}"));
        assert!(at >= top && at + tall <= top + high, "{row} is at {at} in {top} and {high}");
        press(&mut drawn, Key::Escape);
        rest(&mut drawn);
    }
}

/// Whatever is written or picked, nothing else changes its place, and nothing sticks out.
#[test]
fn the_text_box_has_the_same_two_lines_whatever_is_in_it() {
    for width in [320.0, 480.0, 760.0, 1400.0] {
        for name in ["a", "A model with a name that nobody can read in one breath, and that goes on"] {
            let mut stage = window(Look::dark(), SESSION);
            let mut catalog = crate::scenes::catalog();
            catalog.models[0].name = name.into();
            stage.hear(Update::Catalog { directory: "/work/lighthouse".into(), catalog: Ok(catalog) });
            let mut drawn = draw(stage, (width, 700.0), crate::scenes::draw);
            let places = |drawn: &Drawn| {
                let keys = ["add", "model", "effort", "permissions", "dictate"].map(|key| format!("{key}-{SESSION}"));
                keys.map(|key| drawn.presented(&key).unwrap_or_else(|| panic!("{key} at {width}")).0)
            };
            rest(&mut drawn);
            let before = places(&drawn);
            let send = drawn.presented(&format!("no-send-{SESSION}")).expect("its place is there").0;
            click(&mut drawn, &format!("text-box-{SESSION}/prompt"));
            type_in(&mut drawn, "H");
            rest(&mut drawn);
            assert_eq!(places(&drawn), before, "{width}, {name}: the first letter moves nothing");
            assert_eq!(drawn.presented(&format!("send-{SESSION}")).unwrap().0, send);
            let [add, model, effort, permissions, dictate] = before;
            for one in [model, effort, permissions] {
                assert_eq!(one[1], add[1], "{width}, {name}: the pickers are in one line");
                assert!(one[0] + one[2] <= width && one[2] > 20.0, "{width}, {name}: {one:?}");
            }
            assert!(dictate[1] + dictate[3] <= add[1], "and what sends is above them");
        }
    }
    // While an agent works, there is a button more at the end of the first line.
    for width in [340.0, 545.0, 760.0] {
        let mut stage = window(Look::dark(), HARBOR);
        stage.hear(Update::Works { session: HARBOR.into(), works: true });
        stage.part.draft_mut(HARBOR).unwrap().pick.permissions = Some(PermissionMode::AcceptEdits);
        let mut drawn = draw(stage, (width, 700.0), crate::scenes::draw);
        let place = |drawn: &Drawn, key: &str| drawn.presented(&format!("{key}-{HARBOR}")).unwrap().0;
        let pickers = |drawn: &Drawn| ["add", "model", "permissions", "full"].map(|key| place(drawn, key));
        rest(&mut drawn);
        let before = pickers(&drawn);
        click(&mut drawn, &format!("text-box-{HARBOR}/prompt"));
        type_in(&mut drawn, "H");
        rest(&mut drawn);
        assert_eq!(pickers(&drawn), before, "{width}");
        let ends = before.iter().chain([&place(&drawn, "send")]).all(|[x, _, wide, _]| x + wide <= width);
        assert!(ends && place(&drawn, "other")[1] < before[0][1], "{width}: {before:?}");
    }
}

/// The answer above would jump with it.
#[test]
fn the_text_box_stays_where_it_is_when_an_agent_begins_and_ends() {
    for (width, look) in
        [(340.0, Look::dark()), (545.0, Look::dark()), (760.0, Look::dark()), (390.0, Look::dark().for_touch())]
    {
        for written in ["", "And paint it red."] {
            let mut stage = with(look, HARBOR, written);
            stage.hear(Update::Works { session: HARBOR.into(), works: false });
            let mut drawn = draw(stage, (width, 700.0), crate::scenes::draw);
            let mut stood = Vec::new();
            for works in [false, true, false] {
                drawn.update(|s, _| s.hear(Update::Works { session: HARBOR.into(), works }));
                rest(&mut drawn);
                let place = |key: &str| drawn.presented(key).expect("it is drawn").0;
                let ([_, y, _, high], [_, add, ..]) =
                    (place(&format!("text-box-{HARBOR}/prompt")), place(&format!("add-{HARBOR}")));
                stood.push((y, high, add));
            }
            assert!(stood[0] == stood[1] && stood[1] == stood[2], "{width}, {written:?}: {stood:?}");
        }
    }
}

/// The folder of a project that just opened tells its models a moment later. Who clicks into the text box just then would
/// hit a button below it.
#[test]
fn nothing_moves_once_the_models_of_a_folder_are_known() {
    for (width, look) in [(545.0, Look::dark()), (1100.0, Look::dark()), (390.0, Look::dark().for_touch())] {
        let mut stage = window(look, SESSION);
        let mut draft = Draft::new("ses_new".into(), "/work/new".into());
        draft.edit.focused = true;
        stage.part.insert(draft);
        stage.place = Place::Session("ses_new".into());
        let mut drawn = draw(stage, (width, 700.0), crate::scenes::draw);
        rest(&mut drawn);
        let place = |drawn: &Drawn| drawn.presented("text-box-ses_new").unwrap().0;
        let before = place(&drawn);
        let catalog = Update::Catalog { directory: "/work/new".into(), catalog: Ok(crate::scenes::catalog()) };
        drawn.update(|s, tx| {
            s.hear(catalog.clone());
            crate::hear(s, &catalog, tx);
        });
        rest(&mut drawn);
        assert!(drawn.presented("model-ses_new").is_some());
        assert_eq!(place(&drawn), before, "{width}");
    }
}

/// Two letters of a name tell nobody who answers.
#[test]
fn who_answers_can_be_read_beside_the_display() {
    let pickers = |width: f32, name: &str, picks: Option<PermissionMode>| {
        let mut stage = window(Look::dark(), SESSION);
        let mut catalog = crate::scenes::catalog();
        catalog.models[0].name = name.into();
        let known =
            |name: &str| types::Agent { id: name.into(), name: name.into(), for_people: true, ..<_>::default() };
        catalog.agents.extend([known("Build"), known("Plan")]);
        stage.hear(Update::Catalog { directory: "/work/lighthouse".into(), catalog: Ok(catalog) });
        stage.hear(Update::Works { session: SESSION.into(), works: true });
        stage.part.draft_mut(SESSION).unwrap().pick.permissions = picks;
        let mut drawn = draw(stage, (width, 700.0), crate::scenes::draw);
        rest(&mut drawn);
        let wide = |key: &str| drawn.presented(&format!("{key}-{SESSION}")).unwrap_or_else(|| panic!("{key}")).0[2];
        let [agent, model, effort, permissions] = ["agent", "model", "effort", "permissions"].map(wide);
        (model, [agent, effort, permissions])
    };
    let long = "A model with a name that nobody can read in one breath, and that goes on";
    for picks in [None, Some(PermissionMode::AcceptEdits)] {
        // There is room for all of it.
        let whole = pickers(1400.0, "Stand-in 4.5", picks);
        for width in [470.0, 545.0, 760.0] {
            assert_eq!(pickers(width, "Stand-in 4.5", picks), whole, "{width}, {picks:?}");
            let (model, others) = pickers(width, long, picks);
            assert_eq!(others, whole.1, "only the name of the model gives way: {width}, {picks:?}");
            assert!(model >= whole.0, "as much of a long name can be read: {width}, {picks:?}: {model}");
        }
        // Without room for the words there is a sign, and never a word with its end cut off.
        for width in [330.0, 380.0, 420.0] {
            for name in ["Stand-in 4.5", long] {
                let (model, others) = pickers(width, name, picks);
                let sign = look::size::BUTTON;
                let whole = others.iter().zip(whole.1).all(|(wide, words)| *wide == words || *wide == sign);
                assert!(whole && (width > 400.0 || others[2] == sign), "{width}, {picks:?}: {others:?}");
                assert!(model > 100.0, "{width}, {picks:?}: {model}");
            }
        }
    }
}

#[test]
fn a_long_message_gets_a_third_of_the_window() {
    let high = |window_high: f32| {
        let text = "A line.\n".repeat(100);
        let mut drawn = draw(with(Look::dark(), SESSION, &text), (760.0, window_high), crate::scenes::draw);
        rest(&mut drawn);
        drawn.presented(&format!("text-box-{SESSION}/prompt")).unwrap().0[3]
    };
    for window_high in [600.0, 900.0, 1500.0] {
        let part = high(window_high) / window_high;
        assert!((0.28..0.38).contains(&part), "{part} of {window_high}");
    }
}

#[test]
fn a_picture_is_shown_small_and_can_be_taken_off() {
    let mut drawn = on(crate::scenes::pictures(Look::dark()));
    rest(&mut drawn);
    let place = |drawn: &Drawn, name: &str| drawn.presented(&format!("file-{SESSION}-{name}")).map(|(place, _)| place);
    let lamp = place(&drawn, "lamp.png").expect("it is there");
    assert_eq!((lamp[2], lamp[3]), (look::small::SIDE, look::small::SIDE));
    let shown = words(&mut drawn);
    assert!(shown.contains("lamp.png, 3 KB") && shown.contains("harbor.png"), "their names are said: {shown}");
    assert!(place(&drawn, "harbor.png").unwrap()[3] < look::small::SIDE, "what is no picture has only its name");
    click(&mut drawn, &format!("remove-{SESSION}-0"));
    rest(&mut drawn);
    assert!(place(&drawn, "lamp.png").is_none() && draft(&drawn).files.len() == 1);
}

/// A click does it, or Space like for every button. The one that takes it off never does.
#[test]
fn a_small_picture_opens_large_and_the_draft_stays() {
    let mut stage = crate::scenes::pictures(Look::dark());
    let file = |name: &str, mime: &str, data: Option<&str>| types::Attachment {
        name: name.into(),
        mime: mime.into(),
        data: data.map(Into::into),
    };
    let files = &mut stage.part.draft_mut(SESSION).unwrap().files;
    files.extend([file("notes.txt", "text/plain", Some("QQ==")).into(), file("gone.png", "image/png", None).into()]);
    let mut drawn = on(stage);
    rest(&mut drawn);
    let before = draft(&drawn).written();
    let large = |at: usize| format!("large-{SESSION}-{at}");
    let shows = |at| {
        let item = Item::Attached { session: SESSION.into(), message: String::new(), step: None, at };
        Done::Showed(item, Beside::Over)
    };
    let shown = |drawn: &Drawn| drawn.state.done.iter().filter(|done| matches!(done, Done::Showed(..))).count();

    // The second one can't be shown small, and the dialog says why.
    for at in [0, 1] {
        click(&mut drawn, &large(at));
        assert_eq!(last(&drawn), &shows(at));
    }
    assert!(drawn.find(&large(2)).is_none() && drawn.find(&large(3)).is_none(), "no picture, and one that isn't here");
    assert!(words(&mut drawn).contains("Show lamp.png"));
    assert_eq!(draft(&drawn).written(), before);
    type_in(&mut drawn, "!");
    assert_eq!(text(&drawn), format!("{}!", before.text), "who clicks goes on writing");

    let focused = |drawn: &Drawn| drawn.elements().into_iter().find(|element| element.focused)?.key;
    let mut way = Vec::new();
    while way.last() != Some(&large(0)) && way.len() < 10 {
        press_with(&mut drawn, Key::Tab, Mods { shift: true, ..Mods::NONE });
        way.extend(focused(&drawn));
    }
    let remove = |at: usize| format!("remove-{SESSION}-{at}");
    assert_eq!(way, [remove(3), remove(2), remove(1), large(1), remove(0), large(0)]);
    press(&mut drawn, Key::Text(" ".into()));
    drawn.key_up(KeyEvent { key: Key::Text(" ".into()), mods: Mods::NONE });
    drawn.frame(FRAME);
    assert_eq!((last(&drawn), shown(&drawn)), (&shows(0), 3));

    click(&mut drawn, &format!("remove-{SESSION}-0"));
    assert_eq!((shown(&drawn), draft(&drawn).files.len()), (3, 3));
}

/// Without the reason, the words would only seem not to have gone out.
#[test]
fn why_a_task_was_not_added_is_in_sight() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "/task Light the lamp");
    press(&mut drawn, Key::Enter);
    rest(&mut drawn);
    let shown = words(&mut drawn);
    assert!(shown.contains("The task wasn't added") && text(&drawn) == "/task Light the lamp", "{shown}");
    assert!(drawn.find(&format!("menu-rows-{SESSION}")).is_none(), "nothing lies over it");
    type_in(&mut drawn, "s");
    assert!(drawn.find(&format!("menu-rows-{SESSION}")).is_some(), "it helps again with the next letter");

    let mut stage = window(Look::dark(), SESSION);
    knows_project(&mut stage);
    let mut drawn = on(stage);
    type_in(&mut drawn, "/task Light the lamp");
    press(&mut drawn, Key::Enter);
    let Some(Done::Saved(_)) = drawn.state.done.last() else { panic!("{:?}", drawn.state.done) };
    let ticket = Ticket(drawn.state.done.len() as u64);
    drawn.update(|s, tx| crate::hear_tracker(s, &tracker::Update::Done(ticket), tx));
    rest(&mut drawn);
    assert!(words(&mut drawn).contains("Added the task “Light the lamp”."), "{}", words(&mut drawn));
}

#[test]
fn a_message_that_comes_back_says_why() {
    let mut drawn = on(window(Look::dark(), SESSION));
    type_in(&mut drawn, "Light the lamp");
    press(&mut drawn, Key::Enter);
    let ticket = Ticket(drawn.state.done.len() as u64);
    hear(&mut drawn, Update::Refused { ticket, why: Refusal::Failed("The lamp is out.".into()) });
    assert_eq!(text(&drawn), "Light the lamp");
    let shown = words(&mut drawn);
    assert!(shown.contains("wasn't sent") && shown.contains("The lamp is out."), "{shown}");
}

/// Without Git, or for a file that it ignores, the server has no older version. Whoever goes back hears that first.
#[test]
fn what_does_not_go_back_is_said_before_the_step() {
    let shown = |files: &[&str], nothing: bool| {
        let mut stage = window(Look::dark(), SESSION);
        let files = files.iter().map(|file| (*file).to_owned()).collect();
        let stays = vec!["local.env".to_owned()];
        let kind = crate::Kind::Overwrites { to: "msg_1".into(), files, unclear: Vec::new(), stays, nothing };
        crate::menu::ask(&mut stage, SESSION, kind);
        let mut drawn = draw(stage, (560.0, 700.0), crate::scenes::draw);
        drawn.frame(1.0);
        words(&mut drawn)
    };
    let some = shown(&[], false);
    for words in
        ["Some file changes can't be undone", "Undo the other files", "These files stay as they are now", "local.env"]
    {
        assert!(some.contains(words), "{words}: {some}");
    }
    assert!(!some.contains("Overwrite the files"), "{some}");
    assert!(shown(&["a.rs"], false).contains("Overwrite the files"));
    let none = shown(&[], true);
    assert!(none.contains("The file changes can't be undone") && none.contains("Keep the files as they are"), "{none}");
    assert!(!none.contains("Undo the other files") && !none.contains("Overwrite the files"), "{none}");
}
