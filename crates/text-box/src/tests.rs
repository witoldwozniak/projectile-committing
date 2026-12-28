//! Uses the text box like a person: with keys and clicks.

use std::collections::BTreeMap;

use host::{Beside, Done, Insert, Place, click, draw, words};
use look::Look;
use rune::{ClipboardContent, Ime, Key, KeyEvent, Mods, Runtime, TextEdit, Tx};
use types::agents::{PermissionMode, Place as Folder, Waiting, When};
use types::recordings::LIGHTHOUSE_COORDINATOR as SESSION;
use types::tracker::{self, Author, Change, Content, Mark, Project, ProjectState, Record};
use types::{
    Command as Ask, Context, Item, Message, ModelChoice, Profile, Prompt, Refusal, Session, Settings, Ticket, Update,
    UserMessage,
};

use crate::dictation::Heard;
use crate::scenes::{HARBOR, Script, Window, model, picture, queue_stopped, window, with};
use crate::{Chip, Draft, State, commands};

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
    let prompt = draft.post("msg_1".into()).unwrap();
    assert!(prompt.text.ends_with("@docs/guide.md"), "{}", prompt.text);
    assert_eq!(prompt.files, [picture()]);
}

#[test]
fn a_message_that_was_not_sent_is_drawn_again() {
    let mut drawn = on(with(Look::dark(), SESSION, "Is the lamp lit at dusk?"));
    press(&mut drawn, Key::Enter);
    let prompt = sent(&drawn).0;
    let why = Refusal::Failed("no connection".into());
    let back = Update::NotSent { session: SESSION.into(), message: prompt.id, text: prompt.text, why };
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
        writes.files.push(picture());
        let written = writes.written();
        let mut drawn = on(stage);
        press_with(&mut drawn, Key::Enter, CTRL);
        let ticket = Ticket(drawn.state.done.len() as u64);
        assert!(draft(&drawn).is_empty() && draft(&drawn).sending());
        type_in(&mut drawn, "since");
        hear(&mut drawn, Update::Refused { ticket, why: Refusal::NotSupported("not yet".into()) });
        let back = draft(&drawn);
        assert_eq!(back.edit.text, "@guide.md\n\nsince");
        assert_eq!((back.written().chips, back.files.clone()), (written.chips, written.files));
        assert!(back.unsent() && !back.sending());
    }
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
        let mut drawn = on(stage);
        let said = words(&mut drawn);
        let (steers, queues) = ("sends into the work that goes on", "keeps the message until the work is finished");
        let (first, second) = if enter == Now { (steers, queues) } else { (queues, steers) };
        assert!(said.contains(&format!("Enter {first}. Ctrl+Enter {second}.")), "{said}");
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
    assert!(draft(&drawn).is_empty() && draft(&drawn).changing.is_none());
    // Throwing a dictation away.
    click(&mut drawn, "dictate-ses_harbor");
    hears(&mut drawn, Heard::SoFar("light it".into()));
    click(&mut drawn, "other-ses_harbor");
    assert!(draft(&drawn).is_empty() && drawn.state.part.listening.is_none());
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
    assert_eq!(text(&drawn), "Then the crane. Soon.\n\nhalf a thought", "a change that failed isn't lost");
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
fn a_change_that_comes_too_late_becomes_a_message() {
    let mut drawn = on(with(Look::dark(), HARBOR, "half a thought"));
    click(&mut drawn, "change-ses_harbor-msg_3");
    let left = drawn.state.store.talk(HARBOR).unwrap().waiting[..1].to_vec();
    hear(&mut drawn, Update::Queue { session: HARBOR.into(), waiting: left });
    assert_eq!(text(&drawn), "Then the crane.\n\nhalf a thought");
    assert!(draft(&drawn).notice.is_some() && draft(&drawn).changing.is_none());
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

#[test]
fn commands_do_what_they_say() {
    let here = || HARBOR.to_owned();
    let all = [
        ("/compact", Done::Sent(Ask::Compact { session: here() })),
        ("/stop", Done::Sent(Ask::Stop { session: here() })),
        ("/fork", Done::Sent(Ask::Fork { session: here(), before: None })),
        ("/clear", Done::Went(Place::New("/work/lighthouse".into()))),
        ("/usage", Done::Went(Place::Usage)),
        ("/open terminal", Done::Showed(Item::Terminal { name: "terminal".into() }, Beside::Tab)),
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
    assert_eq!(asked(&drawn), [Ask::Rewind { session: SESSION.into(), to: said, files: true }]);
}

fn knows_project(stage: &mut Window) {
    let made = Mark { by: Author::User, at: 1 };
    let content = Content::Project(Project {
        name: "Lighthouse".into(),
        directory: "/work/lighthouse".into(),
        state: ProjectState::Active,
    });
    let record = Record { id: "project_1".into(), revision: 1, made: made.clone(), changed: made, content };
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
    assert!(matches!(last(&drawn), Done::Said(_)));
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
        draft.files.push(picture());
        draft.written()
    };
    let mut drawn = on(stage);
    press_with(&mut drawn, Key::Command('s'), CTRL);
    assert!(draft(&drawn).is_empty());
    // It is there for the next window too.
    let mut next = window(Look::dark(), SESSION);
    next.kept = drawn.state.kept.clone();
    let mut next = on(next);
    press_with(&mut next, Key::Command('s'), CTRL);
    assert_eq!(draft(&next).written(), written);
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
    assert!(shown.contains("Orchard · signed out"), "{shown}");
    pick(&mut drawn, "all:garden/large");
    assert!(words(&mut drawn).contains("Large, Garden API"));
    click(&mut drawn, "text-box-ses_lighthouse/prompt");
    press(&mut drawn, Key::Enter);
    let high = ModelChoice { effort: Some("high".into()), ..model("garden", "large") };
    assert_eq!(sent(&drawn).0.model, Some(high), "the effort stays when the model has it");
}

#[test]
fn a_running_thread_gets_another_model_effort_and_permissions_with_the_next_message() {
    let mut drawn = on(with(Look::dark(), HARBOR, "Go on"));
    press_with(&mut drawn, Key::Command('m'), CTRL_SHIFT);
    let shown = words(&mut drawn);
    assert!(shown.contains("Small Holds 100k, and this thread has 148k"), "{shown}");
    type_in(&mut drawn, "wide");
    press(&mut drawn, Key::Enter);
    drawn.frame(1.0);
    click(&mut drawn, "effort-ses_harbor");
    let shown = words(&mut drawn);
    assert!(shown.contains("Low") && !shown.contains("Medium"), "only what the model has: {shown}");
    pick(&mut drawn, "Low");
    click(&mut drawn, "permissions-ses_harbor");
    pick(&mut drawn, "full access");
    click(&mut drawn, "send-ses_harbor");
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
    assert!(words(&mut drawn).contains("100k of 1M tokens used"));
    change(&mut drawn, |draft| draft.pick.model = Some(model("garden", "wide")));
    assert!(words(&mut drawn).contains("100k of 200k tokens used"));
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
fn a_message_that_comes_back_does_not_mix_with_the_words() {
    let mut drawn = on(with(Look::dark(), SESSION, "sent"));
    press(&mut drawn, Key::Enter);
    let id = sent(&drawn).0.id;
    click(&mut drawn, "dictate-ses_lighthouse");
    hears(&mut drawn, Heard::SoFar("light".into()));
    let why = Refusal::Failed("no connection".into());
    hear(&mut drawn, Update::NotSent { session: SESSION.into(), message: id, text: "sent".into(), why });
    hears(&mut drawn, Heard::All("Light it.".into()));
    assert_eq!(text(&drawn), "sent\n\nLight it.");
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
    writes.files.push(picture());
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
    stage.part.draft_mut(HARBOR).unwrap().files.push(picture());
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
    assert!(said.contains("Queue keeps the message") && !said.contains("Ctrl+Enter keeps"), "{said}");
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
