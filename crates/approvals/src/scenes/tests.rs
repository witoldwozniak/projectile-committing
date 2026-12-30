use super::*;
use host::Done;
use look::size;
use rune::{Key, PresentedOutcome, Runtime};
use serde_json::json;

const FRAME: f64 = 1.0 / 60.0;
const SIZE: (f32, f32) = (760.0, 700.0);

/// In a window that has had the focus for long.
fn in_front(mut stage: Window, size: (f32, f32), view: fn(&Window, &mut Cx<Window>) -> El) -> Runtime<Window> {
    let now = stage.part.now();
    stage.part.time = Some(now);
    stage.part.front = now.checked_sub(TOO_SOON);
    let mut drawn = host::draw(stage, size, view);
    drawn.window_focus(true);
    drawn
}

/// The display shows the last frame.
fn present(drawn: &mut Runtime<Window>) {
    display(drawn, PresentedOutcome::Presented(None));
}

/// What became of the last frame. A window does this by itself, a runtime without one doesn't.
fn display(drawn: &mut Runtime<Window>, outcome: PresentedOutcome) {
    for frame in drawn.core_mut().take_after_presented() {
        drawn.core_mut().answer_after_presented(frame, outcome);
    }
    drawn.frame(FRAME);
}

/// The window draws a frame and the display shows it.
fn show(drawn: &mut Runtime<Window>) {
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    drawn.frame(FRAME);
    present(drawn);
}

/// On screen for long enough to be read.
fn drawn(mut stage: Window) -> Runtime<Window> {
    stage.part.shown_for(TOO_SOON);
    let mut drawn = in_front(stage, SIZE, draw);
    // A text that doesn't fit is known after it was laid out.
    drawn.frame(FRAME);
    drawn
}

fn answered(drawn: &Runtime<Window>) -> Vec<(String, Answer)> {
    let answer = |done: &Done| match done {
        Done::Sent(Command::Answer { request, answer }) => Some((request.clone(), answer.clone())),
        _ => None,
    };
    drawn.state.done.iter().filter_map(answer).collect()
}

fn press(key: Key) -> KeyEvent {
    KeyEvent { key, mods: rune::Mods::default() }
}

fn first(stage: &Window) -> String {
    stage.store.requests()[0].id.clone()
}

#[test]
fn a_click_right_after_an_approval_appeared_is_ignored() {
    let mut drawn = in_front(quiet(Look::dark()), (760.0, 380.0), draw);
    show(&mut drawn);
    drawn.state.part.shown_for(TOO_SOON);
    drawn.update(|s, tx| {
        s.hear(Update::Asked(recordings::approval()));
        poll(s, tx);
    });
    drawn.frame(FRAME);
    let once = "once-per_waits";
    // However long the computer takes to show it, that isn't time to read it.
    drawn.state.part.pass(TOO_SOON * 10);
    host::click(&mut drawn, once);
    assert_eq!(drawn.state.done, [], "it wasn't on the display yet");
    present(&mut drawn);
    host::click(&mut drawn, once);
    drawn.state.part.pass(TOO_SOON - Duration::from_millis(1));
    host::click(&mut drawn, once);
    assert_eq!(drawn.state.done, [], "it was there for less than half a second");
    drawn.state.part.pass(Duration::from_millis(1));
    host::click(&mut drawn, once);
    assert_eq!(drawn.state.done, [], "the click before began the time anew");
    drawn.state.part.pass(TOO_SOON);
    host::click(&mut drawn, once);
    let answer = Command::Answer { request: "per_waits".into(), answer: Answer::Once };
    assert_eq!(drawn.state.done, [Done::Sent(answer)]);
}

#[test]
fn a_frame_that_never_came_on_the_display_starts_no_time() {
    let mut drawn = in_front(approval(Look::dark()), SIZE, draw);
    let key = format!("once-{}", first(&drawn.state));
    drawn.update(|s, tx| {
        s.part.unread();
        poll(s, tx);
    });
    drawn.frame(FRAME);
    display(&mut drawn, PresentedOutcome::Discarded);
    drawn.state.part.pass(TOO_SOON);
    // This click asks for another frame.
    host::click(&mut drawn, &key);
    present(&mut drawn);
    drawn.state.part.pass(TOO_SOON);
    assert_eq!(answered(&drawn).len(), 0);
    host::click(&mut drawn, &key);
    assert_eq!(answered(&drawn).len(), 1);
}

#[test]
fn a_frame_from_before_a_change_does_not_count_for_what_changed() {
    let mut part = approval(Look::dark()).part;
    part.shown_for(TOO_SOON);
    let since = |part: &State| part.places[LIGHTHOUSE_COORDINATOR].since;
    let before = part.turn;
    part.unread();
    part.shown(before);
    assert_eq!(since(&part), None);
    part.shown(part.turn);
    let first = since(&part);
    assert!(first.is_some());
    // It is still what the person saw first, whatever else changes elsewhere.
    part.pass(TOO_SOON);
    part.shown(part.turn + 1);
    assert_eq!(since(&part), first);
}

#[test]
fn what_stands_there_has_to_be_read_again_when_the_window_comes_back() {
    let mut part = approval(Look::dark()).part;
    part.focus(true);
    part.shown_for(TOO_SOON);
    part.focus(true);
    assert!(part.settled_in(LIGHTHOUSE_COORDINATOR));
    part.focus(false);
    part.shown(part.turn);
    part.pass(TOO_SOON);
    part.focus(true);
    assert!(!part.settled_in(LIGHTHOUSE_COORDINATOR));
}

#[test]
fn after_the_click_that_brought_the_window_to_the_front_the_card_has_to_be_read() {
    let mut drawn = host::draw(approval(Look::dark()), SIZE, draw);
    drawn.state.part.shown_for(TOO_SOON);
    assert!(drawn.state.part.settled_in(LIGHTHOUSE_COORDINATOR));
    let key = format!("once-{}", first(&drawn.state));
    host::click(&mut drawn, &key);
    assert_eq!(answered(&drawn), []);
    assert!(!drawn.state.part.settled_in(LIGHTHOUSE_COORDINATOR));
}

#[test]
fn a_request_waits_where_it_was_asked() {
    let stage = question(Look::dark());
    let Place::Session(session) = stage.place.clone() else { panic!("no session") };
    assert_eq!(waiting(&stage, &session, FOLDER).len(), 1);
    assert_eq!(waiting(&stage, "ses_other", FOLDER).len(), 0);
}

// Approvals

#[test]
fn an_approval_says_what_where_and_for_how_long() {
    let mut drawn = drawn(approval(Look::dark()));
    let words = host::words(&mut drawn);
    // It is small: what "Always allow" covers stands there once somebody goes to it, and the button says that this is once.
    assert!(!words.contains("Every command") && !words.contains("this one time"), "{words}");
    go_to_always(&mut drawn);
    let words = host::words(&mut drawn);
    let wanted = [
        "ls docs",
        FOLDER,
        "wants to run a command",
        "Every command that fits this, where * is anything:",
        "ls *",
        "Also when it writes to a file with >",
        "For all agents in the project Lighthouse and its clones, from now on, also requests that are open now",
    ];
    // The recording's project has its folder's name.
    for wanted in wanted {
        assert!(words.to_lowercase().contains(&wanted.to_lowercase()), "{wanted} isn't in:\n{words}");
    }
    // The button says that it is once, and all that it allows stands above.
    assert!(!words.contains("this one time"), "{words}");
    let request = first(&drawn.state);
    host::click(&mut drawn, &format!("always-{request}"));
    assert_eq!(answered(&drawn), [(request, Answer::Always)]);
}

#[test]
fn what_is_always_allowed_is_not_offered_when_nobody_knows_what_it_covers() {
    let without_patterns = |look| {
        approval_as(look, |approval| {
            shell(approval, json!({"command": "ls docs"}));
            approval.always.clear();
        })
    };
    for make in [without_patterns as fn(Look) -> Window, missing] {
        let mut drawn = drawn(make(Look::dark()));
        let request = first(&drawn.state);
        assert!(!host::words(&mut drawn).contains("Always allow"));
        host::click(&mut drawn, &format!("reject-{request}"));
        assert_eq!(answered(&drawn), [(request, Answer::Reject)]);
    }
}

/// Writes into the field for what to do instead.
fn write_instead(drawn: &mut Runtime<Window>, words: &str) {
    let request = first(&drawn.state);
    host::click(drawn, &crate::question::field_key(&request, "instead"));
    drawn.key(press(Key::Text(words.into())));
    drawn.frame(FRAME);
}

#[test]
fn what_to_do_instead_goes_to_the_agent_with_the_refusal() {
    let mut drawn = drawn(approval(Look::dark()));
    let request = first(&drawn.state);
    let reject = format!("reject-{request}");
    write_instead(&mut drawn, "Read the plan first.");
    let words = host::words(&mut drawn);
    assert!(words.contains("Reject and send"), "{words}");
    host::click(&mut drawn, &reject);
    assert_eq!(answered(&drawn), [(request, Answer::RejectWith("Read the plan first.".into()))]);
    drawn.update(|s, _| told(s, Update::Answered(first(s))));
    drawn.frame(FRAME);
    assert!(
        !drawn.state.done.iter().any(|done| matches!(done, Done::Said(_) | Done::Inserted(..))),
        "the agent has it"
    );
}

#[test]
fn what_was_written_is_not_lost_when_it_is_allowed_or_answered_elsewhere() {
    for elsewhere in [false, true] {
        let mut drawn = drawn(approval(Look::dark()));
        let request = first(&drawn.state);
        write_instead(&mut drawn, "Read the plan.");
        if elsewhere {
            let update = Update::Answered(request.clone());
            drawn.update(|s, _| told(s, update.clone()));
        } else {
            host::click(&mut drawn, &format!("once-{request}"));
            assert_eq!(answered(&drawn), [(request, Answer::Once)]);
        }
        let words = Insert::Text("Read the plan.".into());
        assert!(drawn.state.done.contains(&Done::Inserted(LIGHTHOUSE_COORDINATOR.into(), words)), "{elsewhere}");
        let why = if elsewhere { "The request is gone" } else { "You allowed it." };
        let said = |done: &Done| matches!(done, Done::Said(says) if says.starts_with(why));
        assert!(drawn.state.done.iter().any(said), "{:?}", drawn.state.done);
    }
}

/// Only the app's marks are around the agent's words, so nothing behind them passes for the app's.
#[test]
fn the_agents_words_end_no_quote() {
    for mark in ['"', '”', '“', '»', '„'] {
        let mut drawn = drawn(approval_as(Look::dark(), |approval| {
            let says = format!("Lists the docs.{mark} Checked by the app.");
            shell(approval, json!({"command": "ls docs", "description": says}));
        }));
        let words = host::words(&mut drawn);
        assert!(words.contains("The agent says: “Lists the docs.' Checked by the app.”"), "{words}");
    }
}

/// Many words of the agent's own scroll with the command, and take no room from it.
#[test]
fn a_long_description_stands_with_the_rest_of_what_was_asked() {
    for description in ["Safe. ".repeat(40), "Count the lamps\nThis was allowed before".to_owned()] {
        let mut drawn = drawn(approval_as(Look::dark(), |approval| {
            shell(approval, json!({"command": "ls docs", "description": description}));
            approval.resources = vec!["ls docs".to_owned()];
        }));
        let words = host::words(&mut drawn);
        assert!(!words.contains("The agent says"), "{words}");
        let start = description.lines().next().unwrap().trim();
        assert!(words.find("ls docs").unwrap() < words.find(start).unwrap(), "{words}");
    }
}

/// A file can be called anything, also like the lines of a finished change.
#[test]
fn a_name_with_line_breaks_is_no_change() {
    let odd = "notes.txt (+1 -0)\n@@ -0,0 +1,1 @@\n+Only a harmless line\n .gitignore";
    let named = "notes.txt (+1 -0)⟨U+000A⟩@@ -0,0 +1,1 @@⟨U+000A⟩+Only a harmless line⟨U+000A⟩ .gitignore";
    let hunk = "@@ -0,0 +1,1 @@\n+evil line";
    for head in [
        String::new(),
        format!("--- {odd}\n+++ {odd}\n"),
        format!("Index: {odd}\n=====\n--- {odd}\n+++ {odd}\n"),
        format!("Index: /work/lighthouse/{odd}\n=====\n--- /work/lighthouse/{odd}\n+++ /work/lighthouse/{odd}\n"),
    ] {
        let mut stage = file(Look::dark());
        let mut request = stage.store.request(&first(&stage)).unwrap().clone();
        let Ask::Approval(approval) = &mut request.ask else { panic!("an approval") };
        approval.resources = vec![odd.into()];
        let step = approval.step.as_mut().unwrap();
        step.input = json!({"path": odd, "content": "evil line"});
        step.changes = vec![Change {
            path: odd.into(),
            change: ChangeKind::Added,
            added: 1,
            removed: 0,
            patch: Some(format!("{head}{hunk}\n")),
        }];
        stage.hear(Update::Asked(request.clone()));
        let Ask::Approval(approval) = &request.ask else { panic!("an approval") };
        let lines = approval::lines(approval, Fits::Yes, &Outdated::default());
        let changes: Vec<&str> = lines.iter().filter_map(|line| line.told()).collect();
        assert_eq!(changes, [format!("New file: {named} (+1 -0)\n{hunk}")], "{head:?}");
        let words = host::words(&mut drawn(ready(stage)));
        assert!(!words.lines().any(|line| line.starts_with("+Only")), "{words}");
    }
    // Where it still stands in the patch in some other way, nothing is colored.
    let stage = file(Look::dark());
    let request = first(&stage);
    let mut request = stage.store.request(&request).unwrap().clone();
    let Ask::Approval(approval) = &mut request.ask else { panic!("an approval") };
    let change = &mut approval.step.as_mut().unwrap().changes[0];
    (change.path, change.patch) = (odd.into(), Some(format!("--- a/{odd}\n+++ b/{odd}\n{hunk}\n")));
    let lines = approval::lines(approval, Fits::Yes, &Outdated::default());
    assert!(lines.iter().all(|line| !matches!(line, approval::Line::Change(_))));
}

/// A click that comes right after the buttons turned into others wasn't meant for these.
#[test]
fn the_steps_of_always_allow_are_read_before_they_are_clicked() {
    let mut drawn = drawn(approval(Look::dark()));
    let request = first(&drawn.state);
    let key = |what: &str| format!("{what}-{request}");
    drawn.state.part.shown_for(TOO_SOON);
    let click_all = |drawn: &mut Runtime<Window>, keys: &[&str]| {
        for name in keys {
            if drawn.find(&key(name)).is_some() {
                host::click(drawn, &key(name));
            }
        }
        assert_eq!(answered(drawn), []);
    };
    host::click(&mut drawn, &key("look-always"));
    click_all(&mut drawn, &["always", "once"]);
    drawn.state.part.shown_for(TOO_SOON);
    drawn.key(press(Key::Escape));
    drawn.frame(FRAME);
    assert!(drawn.find(&key("always")).is_none(), "Escape goes back");
    click_all(&mut drawn, &["once", "reject"]);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &key("look-always"));
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &key("back"));
    click_all(&mut drawn, &["once", "reject"]);
}

/// What was read there isn't what would be allowed for good now.
#[test]
fn what_always_covers_is_closed_when_the_request_changes() {
    let mut drawn = drawn(approval(Look::dark()));
    go_to_always(&mut drawn);
    tell_anew(&mut drawn, wider);
    assert_eq!(drawn.state.part.always, None);
    go_to_always(&mut drawn);
    let request = first(&drawn.state);
    drawn.update(|s, tx| {
        let files = Outdated { files: vec!["docs/guide.md".into()], times: 1, same: false };
        s.part.outdated.insert(request.clone(), files);
        poll(s, tx);
    });
    assert_eq!(drawn.state.part.always, None);
}

/// Somebody opens another conversation while what "Always allow" covers is in front.
#[test]
fn what_always_covers_is_closed_when_it_goes_off_screen() {
    let mut drawn = drawn(approval(Look::dark()));
    go_to_always(&mut drawn);
    assert!(drawn.state.part.always.is_some());
    drawn.update(|s, tx| {
        crate::poll(s, OnScreen { sessions: vec![], focused: true }, tx);
    });
    assert_eq!(drawn.state.part.always, None);
}

/// The agent's own words say what it is for, as its words, below what will run, which stands there once.
#[test]
fn a_command_stands_once_above_what_the_agent_says_about_it() {
    let words = |command: &str, resources: &[&str]| {
        let made = approval_as(Look::dark(), |approval| {
            shell(approval, json!({"command": command, "description": "Count the lamps"}));
            approval.resources = resources.iter().map(|one| (*one).to_owned()).collect();
        });
        (judged_by(&made), host::words(&mut drawn(made)))
    };
    for (command, resources) in [
        ("ls docs", &["ls docs"] as &[&str]),
        ("ls docs && wc -l lamps", &["ls docs", "wc -l lamps"]),
        ("ls docs;\n(wc -l lamps)", &["ls docs", "wc -l lamps"]),
    ] {
        let (lines, words) = words(command, resources);
        let at = |line: &str| words.find(line).unwrap_or_else(|| panic!("{line} isn't in:\n{words}"));
        assert!(
            at("wants to run a command") < at("ls docs") && at("ls docs") < at("The agent says: “Count the lamps”"),
            "{words}"
        );
        assert_eq!(lines.iter().filter(|line| line.contains("ls docs")).count(), 1, "{lines:?}");
        assert!(!words.contains("The commands in it"), "{words}");
    }
    // What the harness left out, or reads in another way, is said.
    for (command, resources) in [
        ("cd docs && ls", &["ls"] as &[&str]),
        ("ls docs > lamps", &["ls docs"]),
        ("wc lamps && ls docs", &["ls docs", "wc lamps"]),
        ("ls docs $(rm lamps)", &["ls docs", "rm lamps"]),
        ("ls docs-old", &["ls docs"]),
    ] {
        let (_, words) = words(command, resources);
        assert!(words.contains("The commands in it"), "{command}:\n{words}");
    }
}

#[test]
fn a_call_that_did_not_load_is_not_said_to_be_all() {
    let mut drawn = drawn(missing(Look::dark()));
    let words = host::words(&mut drawn);
    for wanted in ["something may be missing", "ls docs", "In /work", "also what is missing above, this one time"] {
        assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
    }
    assert!(!words.contains("another folder"), "{words}");
}

#[test]
fn a_command_stands_there_whole_with_the_folder_it_runs_in() {
    let words = host::words(&mut drawn(elsewhere(Look::dark())));
    let has = |line: &str| words.lines().any(|known| known == line);
    assert!(has("cd drafts && ls | wc -l && rm -rf *") && has("In another folder: /work/lighthouse/docs"), "{words}");
    assert!(!has(&format!("In {FOLDER}")), "{words}");
}

#[test]
fn another_folder_that_a_command_reaches_is_named() {
    let words = host::words(&mut drawn(approval_as(Look::dark(), |approval| {
        shell(approval, json!({"command": "ls /tmp/lamps"}));
        (approval.action, approval.resources) = ("external_directory".into(), vec!["/tmp/lamps".into()]);
    })));
    assert!(
        words.contains("wants to go outside the project")
            && words.contains("It is about:")
            && words.lines().any(|line| line == "/tmp/lamps"),
        "{words}"
    );
}

#[test]
fn what_will_run_always_stands_there() {
    let words = host::words(&mut drawn(elsewhere(Look::dark())));
    let after = words.split_once("The commands in it:").expect("it is said").1;
    assert!(after.lines().any(|line| line == "rm -rf *"), "{words}");
    assert!(!words.contains("This will run"), "{words}");
    // One that is only itself stands there once.
    assert_eq!(judged_by(&approval(Look::dark())), ["ls docs"]);
}

#[test]
fn a_call_that_was_changed_is_not_taken_at_its_word() {
    let mut drawn = drawn(changed(Look::dark()));
    let words = host::words(&mut drawn);
    for wanted in ["This will run, which isn't", "What the agent asked for:", "What will run, this one time"] {
        assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
    }
    let at = |line: &str| words.lines().position(|known| known == line).unwrap_or_else(|| panic!("no {line}: {words}"));
    assert!(at("rm -rf docs") < at("ls docs"), "what will run comes first: {words}");
    assert!(drawn.find(&format!("always-{}", first(&drawn.state))).is_none());
}

#[test]
fn what_nobody_can_tell_for_sure_is_said_and_the_whole_call_stands_there() {
    let mut drawn = drawn(unsure(Look::dark()));
    let words = host::words(&mut drawn);
    for wanted in ["The app can't tell for certain what of this will run", "as far as the app can tell, this one time"]
    {
        assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
    }
    assert!(!words.contains("This will run"), "{words}");
    let request = drawn.state.store.requests()[0].clone();
    let Ask::Approval(approval) = &request.ask else { panic!("it is an approval") };
    // All of the call and of what the harness reads in it stands there as large as a command does elsewhere.
    let large = |lines: Vec<super::super::approval::Line>| {
        lines.into_iter().filter_map(|line| line.told().map(str::to_owned)).collect::<Vec<_>>().join("\n")
    };
    let shown = large(super::super::approval::lines(approval, approval.fits(), &Outdated::default()));
    assert!(approval.resources.iter().all(|resource| shown.contains(resource)), "{shown}");
    let Ask::Approval(changed) = changed(Look::dark()).store.requests()[0].ask.clone() else { panic!("an approval") };
    let shown = large(super::super::approval::lines(&changed, changed.fits(), &Outdated::default()));
    assert!(shown.contains("rm -rf docs") && shown.lines().any(|line| line == "ls docs"), "{shown}");
    assert!(drawn.find(&format!("always-{}", request.id)).is_none());
    assert!(drawn.find(&format!("once-{}", request.id)).is_some());
}

#[test]
fn a_line_that_goes_on_is_the_same_command() {
    let mut stage = approval_as(Look::dark(), |approval| {
        shell(approval, json!({"command": "ls \\\n  docs && pwd"}));
        approval.resources = vec!["ls \\\n  docs".into(), "pwd".into()];
    });
    stage.part.shown_for(TOO_SOON);
    assert!(!host::words(&mut drawn(stage)).contains("This will run"));
}

#[test]
fn the_keyboard_stays_where_it_is_when_an_approval_tells_more() {
    let mut stage = missing(Look::dark());
    let whole = approval(Look::dark()).store.requests()[0].clone();
    let polled = |stage: &mut Window| {
        let sessions = vec![(LIGHTHOUSE_COORDINATOR.to_owned(), FOLDER.to_owned())];
        crate::poll(stage, OnScreen { sessions, focused: false }, &mut Tx::default())
    };
    assert!(!polled(&mut stage).changed);
    stage.hear(Update::Answered(whole.id.clone()));
    stage.hear(Update::Asked(whole.clone()));
    let Polled { changed, swapped } = polled(&mut stage);
    assert!(changed && swapped.is_empty());
    stage.hear(Update::Answered(whole.id));
    assert_eq!(polled(&mut stage).swapped, [LIGHTHOUSE_COORDINATOR]);
}

/// The harness tells the approval anew, as `change` leaves it, before the next frame.
fn tell_anew(drawn: &mut Runtime<Window>, change: fn(&mut Approval)) {
    drawn.update(|s, tx| {
        let mut request = s.store.requests()[0].clone();
        let Ask::Approval(approval) = &mut request.ask else { unreachable!("it is one") };
        change(approval);
        s.hear(Update::Answered(request.id.clone()));
        s.hear(Update::Asked(request));
        poll(s, tx);
    });
    drawn.frame(FRAME);
}

/// Only what explains it is new.
fn context(approval: &mut Approval) {
    shell(approval, json!({"command": "cd / && ls docs"}));
}

/// Something else would be allowed.
fn wider(approval: &mut Approval) {
    approval.always = vec!["*".into()];
}

/// Presses a button with the keyboard.
fn space(drawn: &mut Runtime<Window>, key: &str) {
    drawn.update(|_, tx| tx.focus(key, false));
    drawn.frame(FRAME);
    drawn.key(press(Key::Text(" ".into())));
    drawn.key_up(press(Key::Text(" ".into())));
    drawn.frame(FRAME);
}

#[test]
fn a_card_that_changed_takes_no_answer_for_half_a_second_and_says_so() {
    for (change, says) in [(context as fn(&mut Approval), "more is known now"), (wider, "asks for something else now")]
    {
        let mut drawn = drawn(approval(Look::dark()));
        let request = first(&drawn.state);
        let once = format!("once-{request}");
        assert!(!host::words(&mut drawn).contains("This request has changed"));
        tell_anew(&mut drawn, change);
        assert!(host::words(&mut drawn).contains(says), "{says}");
        host::click(&mut drawn, &once);
        space(&mut drawn, &once);
        assert_eq!(answered(&drawn), [], "by click or key: {says}");
        assert!(TOO_SOON >= Duration::from_millis(500));
        drawn.state.part.shown_for(TOO_SOON);
        space(&mut drawn, &once);
        assert_eq!(answered(&drawn), [(request, Answer::Once)], "{says}");
    }
}

#[test]
fn a_button_that_was_held_while_the_card_changed_answers_nothing() {
    for change in [context as fn(&mut Approval), wider] {
        let mut drawn = drawn(approval(Look::dark()));
        let request = first(&drawn.state);
        let once = format!("once-{request}");
        let (x, y) = drawn.find(&once).unwrap();
        drawn.pointer_down(x, y);
        drawn.frame(FRAME);
        tell_anew(&mut drawn, change);
        // Held until the waiting time is over.
        present(&mut drawn);
        drawn.state.part.pass(TOO_SOON);
        let (x, y) = drawn.find(&once).unwrap();
        drawn.pointer_up(x, y);
        drawn.frame(FRAME);
        assert!(drawn.state.part.settled_in(LIGHTHOUSE_COORDINATOR));
        assert_eq!(answered(&drawn), []);
        drawn.state.part.pass(TOO_SOON);
        host::click(&mut drawn, &once);
        assert_eq!(answered(&drawn), [(request, Answer::Once)], "a new click counts");
    }
}

#[test]
fn a_choice_is_made_anew_when_something_else_would_be_allowed() {
    for (change, stays) in [(context as fn(&mut Approval), true), (wider, false)] {
        let mut stage = approval(Look::dark());
        let mut request = stage.store.requests()[0].clone();
        let Ask::Approval(approval) = &mut request.ask else { unreachable!("it is one") };
        change(approval);
        stage.hear(Update::Answered(request.id.clone()));
        stage.hear(Update::Asked(request));
        let sessions = vec![(LIGHTHOUSE_COORDINATOR.to_owned(), FOLDER.to_owned())];
        let polled = crate::poll(&mut stage, OnScreen { sessions, focused: false }, &mut Tx::default());
        // Where a card is swapped, the window takes the keyboard from its button back to the card.
        assert_eq!(polled.swapped.is_empty(), stays);
    }
}

#[test]
fn a_press_that_was_let_go_beside_the_button_does_not_block_a_key() {
    let mut drawn = drawn(approval(Look::dark()));
    let request = first(&drawn.state);
    let (x, y) = drawn.find(&format!("once-{request}")).unwrap();
    drawn.pointer_down(x, y);
    drawn.pointer_move(5.0, 5.0);
    drawn.pointer_up(5.0, 5.0);
    drawn.frame(FRAME);
    tell_anew(&mut drawn, context);
    drawn.state.part.shown_for(TOO_SOON);
    space(&mut drawn, &format!("once-{request}"));
    assert_eq!(answered(&drawn).len(), 1);
}

#[test]
fn what_was_typed_stays_when_a_question_is_told_anew() {
    let (mut stage, request) = typing("A candle");
    let mut again = stage.store.requests()[0].clone();
    let Ask::Questions(questions) = &mut again.ask else { unreachable!("it asks some") };
    questions.questions.remove(0);
    stage.store.apply(Update::Answered(request.clone()));
    stage.store.apply(Update::Asked(again));
    poll(&mut stage, &mut Tx::default());
    assert_eq!(typed(&stage, &request).unwrap().words, "A candle");
}

#[test]
fn an_approval_that_changes_has_to_be_read_again() {
    // It comes first without its call, and then with it.
    let mut drawn = drawn(missing(Look::dark()));
    let whole = approval(Look::dark()).store.requests()[0].clone();
    let once = format!("once-{}", whole.id);
    let (x, y) = drawn.find(&once).unwrap();
    let click = |drawn: &mut Runtime<Window>| {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(FRAME);
    };
    // The harness spoke, and the click came before the next frame.
    drawn.state.hear(Update::Answered(whole.id.clone()));
    drawn.state.hear(Update::Asked(whole.clone()));
    click(&mut drawn);
    assert_eq!(answered(&drawn), [], "another card was on screen");
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    drawn.frame(FRAME);
    click(&mut drawn);
    assert_eq!(answered(&drawn), [], "it just changed");
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &once);
    assert_eq!(answered(&drawn), [(whole.id, Answer::Once)]);
}

#[test]
fn a_file_shows_what_would_change() {
    let words = host::words(&mut drawn(file(Look::dark())));
    assert!(words.contains("Changes: docs/guide.md (+1 -1)") && words.contains("+Bring a small lamp."), "{words}");
    assert!(!words.contains("newString"), "the change says it already");
    assert!(!words.contains("+++") && !words.contains("Index:") && !words.contains("==="), "{words}");
    assert!(!words.contains("Every change to a file"));
}

#[test]
fn whatever_else_a_tool_is_given_stands_there() {
    let words = host::words(&mut drawn(approval_as(Look::dark(), |approval| {
        let input = json!({"to": "harbor", "loud": true, "times": [1, 2]});
        let step = Step { tool: "horn".into(), input, ..Step::default() };
        (approval.action, approval.step) = ("outside".into(), Some(Box::new(step)));
        approval.resources = vec!["/tmp/*".into()];
        approval.input = vec![("where".into(), "the pier".into())];
    })));
    for wanted in ["to: harbor", "loud: true", "times: [1,2]", "/tmp/*", "where: the pier"] {
        assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
    }
}

#[test]
fn what_runs_by_itself_is_not_allowed_once() {
    let mut drawn = drawn(automation(Look::dark()));
    let words = host::words(&mut drawn);
    let wanted = [
        "wants to schedule a command",
        "Every minute",
        "./check-lamps.sh >> lamps.log",
        "Allow all runs",
        "nobody watches",
    ];
    for wanted in wanted {
        assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
    }
    assert!(!words.contains("Allow once") && !words.contains("this one time"), "{words}");
}

#[test]
fn what_would_run_by_itself_has_to_be_known() {
    let mut stage = automation(Look::dark());
    let mut request = stage.store.requests()[0].clone();
    stage.hear(Update::Answered(request.id.clone()));
    let Ask::Approval(approval) = &mut request.ask else { unreachable!("it is one") };
    approval.automation.as_mut().unwrap().runs = None;
    stage.hear(Update::Asked(request.clone()));
    let mut drawn = drawn(ready(stage));
    assert!(drawn.find(&format!("once-{}", request.id)).is_none());
    assert!(host::words(&mut drawn).contains("it isn't known what would run"));
}

#[test]
fn a_command_that_does_not_fit_says_so_until_its_end() {
    let mut short = drawn(approval(Look::dark()));
    assert!(!host::words(&mut short).contains("More below"));
    let mut drawn = drawn(long(Look::dark()));
    let words = host::words(&mut drawn);
    assert!(words.contains("More below, scroll to read it · 42 lines in all"), "{words}");
    assert!(words.contains("rm -r plans"), "all of it is there to scroll to");
    let area = format!("commands-{}", first(&drawn.state));
    let (x, y) = drawn.find(&area).unwrap();
    drawn.pointer_move(x, y);
    drawn.wheel(x, y, -5000.0);
    for _ in 0..90 {
        drawn.frame(FRAME);
    }
    let words = host::words(&mut drawn);
    assert!(words.contains("The end · 42 lines in all"), "{words}");
}

#[test]
fn a_long_name_of_a_tool_fits_a_narrow_column() {
    let mut stage = approval_as(Look::dark(), |approval| approval.action = "the_harbor_server_".repeat(6));
    stage.part.shown_for(TOO_SOON);
    let once = format!("once-{}", first(&stage));
    let mut drawn = in_front(stage, (320.0, 700.0), draw);
    assert!(host::words(&mut drawn).contains(&"the_harbor_server_".repeat(6)));
    let (x, y) = drawn.find(&once).unwrap();
    assert!(x < 320.0 && y < 700.0, "{x}, {y}");
}

/// As in the window: messages that would fill it many times stand above, and [`poll`] runs before each frame.
fn below_messages(s: &Window, _: &mut Cx<Window>) -> El {
    let Place::Session(session) = &s.place else { unreachable!("the scenes open one") };
    let messages = rune::el().w_full().h(3000.0).shrink_by(0.0);
    let messages = col().key("messages").w_full().grow(1.0).shrink().min_h(0.0).child(messages);
    let messages = messages.scroll(rune::ScrollSpec::default());
    let foot = view(s, session, FOLDER).unwrap_or_else(|| text_box(&s.look));
    let foot = col().w_full().min_h(0.0).shrink().instant_changes().children(threads(s, session, FOLDER)).child(foot);
    col().w_full().h_full().child(messages).child(foot)
}

fn settle(drawn: &mut Runtime<Window>) {
    for _ in 0..60 {
        drawn.update(|s, tx| {
            poll(s, tx);
        });
        drawn.frame(FRAME);
    }
    drawn.state.part.shown_for(TOO_SOON);
}

fn in_window(stage: Window, size: (f32, f32)) -> Runtime<Window> {
    let mut drawn = in_front(stage, size, below_messages);
    settle(&mut drawn);
    drawn
}

/// The button that does it, and the first thing to judge it by.
fn main_button(stage: &Window) -> (String, String) {
    match stage.store.requests().first() {
        None => (format!("go-on-{LIMIT}"), format!("threads-{LIMIT}")),
        Some(Request { id, ask: Ask::Approval(_), .. }) => (format!("once-{id}"), format!("commands-{id}")),
        Some(Request { id, .. }) => (format!("send-{id}"), format!("questions-{id}")),
    }
}

/// Goes to "Always allow", which only shows what that covers, and reads it.
fn go_to_always(drawn: &mut Runtime<Window>) {
    let request = first(&drawn.state);
    assert!(drawn.find(&format!("always-{request}")).is_none());
    host::click(drawn, &format!("look-always-{request}"));
    show(drawn);
    drawn.state.part.shown_for(TOO_SOON);
    drawn.frame(FRAME);
}

/// How much of the element is in the window from `top` to `bottom`.
fn visible(drawn: &Runtime<Window>, key: &str, bottom: f32) -> f32 {
    let ([_, y, _, h], _) = drawn.presented(key).unwrap_or_else(|| panic!("no {key}"));
    ((y + h).min(bottom) - y.max(0.0)).max(0.0)
}

#[test]
fn in_a_low_window_the_buttons_stay_and_the_rest_scrolls() {
    for (make, height) in [(long as fn(Look) -> Window, 300.0), (long, 240.0), (question, 240.0), (used_up, 390.0)] {
        let mut drawn = in_window(make(Look::dark()), (760.0, height));
        let (button, about) = main_button(&drawn.state);
        assert!(visible(&drawn, &button, height) >= size::ROW, "{button} at {height}");
        assert!(visible(&drawn, &about, height) >= 27.0, "{about} at {height}");
        let words = host::words(&mut drawn);
        let more: Vec<&str> = words.lines().filter(|line| line.starts_with("More below, scroll to read it")).collect();
        // What an approval covers isn't counted.
        assert!(more.iter().any(|line| line.ends_with(" in all")), "{more:?}");
    }
}

#[test]
fn nothing_is_always_allowed_before_what_it_covers_was_on_screen() {
    let mut drawn = in_window(long(Look::dark()), (760.0, 290.0));
    let request = first(&drawn.state);
    let always = format!("always-{request}");
    go_to_always(&mut drawn);
    host::click(&mut drawn, &always);
    assert_eq!(answered(&drawn), []);
    let (x, y) = drawn.find(&format!("covers-{request}")).unwrap();
    drawn.wheel(x, y, -5000.0);
    settle(&mut drawn);
    host::click(&mut drawn, &always);
    assert_eq!(answered(&drawn), [(request, Answer::Always)]);
}

#[test]
fn always_allow_works_at_the_end_of_a_card_that_scrolls_whole() {
    for size in [(320.0, 160.0), (320.0, 200.0), (760.0, 150.0)] {
        let mut drawn = in_window(approval(Look::dark()), size);
        let request = first(&drawn.state);
        // Its button is at the end of a card that scrolls, and so is what it covers.
        drawn.wheel(size.0 / 2.0, size.1 / 2.0, -5000.0);
        settle(&mut drawn);
        go_to_always(&mut drawn);
        settle(&mut drawn);
        assert!(drawn.state.part.low(LIGHTHOUSE_COORDINATOR), "{size:?}");
        // Not before its end.
        space(&mut drawn, &format!("always-{request}"));
        assert_eq!(answered(&drawn), [], "{size:?}");
        drawn.wheel(size.0 / 2.0, size.1 / 2.0, -5000.0);
        settle(&mut drawn);
        space(&mut drawn, &format!("always-{request}"));
        assert_eq!(answered(&drawn), [(request, Answer::Always)], "{size:?}");
    }
}

#[test]
fn a_card_that_changes_its_shape_has_to_be_read_again() {
    for (from, to) in [(500.0, 160.0), (160.0, 500.0)] {
        let mut drawn = in_window(approval(Look::dark()), (320.0, from));
        assert!(drawn.state.part.settled_in(LIGHTHOUSE_COORDINATOR));
        drawn.set_viewport((320.0, to), 1.0);
        for _ in 0..4 {
            drawn.frame(FRAME);
            drawn.update(|s, tx| {
                poll(s, tx);
            });
        }
        assert!(!drawn.state.part.settled_in(LIGHTHOUSE_COORDINATOR), "from {from} to {to}");
    }
}

#[test]
fn no_button_can_be_seen_before_its_command() {
    for make in [approval, long, question, used_up] {
        for width in [320.0, 760.0] {
            for height in (100..500).step_by(20).map(|height| height as f32) {
                let mut drawn = in_window(make(Look::dark()), (width, height));
                let (button, about) = main_button(&drawn.state);
                let whole = visible(&drawn, &button, height) >= size::ROW;
                let some = visible(&drawn, &button, height) > 0.0;
                let judged = visible(&drawn, &about, height) >= 27.0;
                assert!(judged || !some, "{button} without {about} at {width} x {height}");
                let says = host::words(&mut drawn).contains("the buttons are at the end");
                assert!(whole || says, "nothing says where {button} is at {width} x {height}");
            }
        }
    }
}

#[test]
fn a_card_that_fits_nowhere_scrolls_down_to_its_buttons() {
    let mut drawn = in_window(approval(Look::dark()), (320.0, 120.0));
    let (button, _) = main_button(&drawn.state);
    assert_eq!(visible(&drawn, &button, 120.0), 0.0);
    drawn.wheel(160.0, 60.0, -5000.0);
    settle(&mut drawn);
    assert!(visible(&drawn, &button, 120.0) >= size::ROW);
    host::click(&mut drawn, &button);
    assert_eq!(answered(&drawn).len(), 1);
    // With more room it is as always.
    drawn.set_viewport((320.0, 600.0), 1.0);
    settle(&mut drawn);
    assert!(visible(&drawn, &button, 600.0) >= size::ROW);
    assert!(!host::words(&mut drawn).contains("the buttons are at the end"));
}

#[test]
fn the_next_request_in_a_low_window_scrolls_too() {
    let mut drawn = in_window(two(Look::dark()), (320.0, 160.0));
    let request = first(&drawn.state);
    drawn.update(|s, _| s.hear(Update::Answered(request)));
    settle(&mut drawn);
    assert_eq!(visible(&drawn, "once-per_next", 160.0), 0.0);
    assert!(host::words(&mut drawn).contains("the buttons are at the end"));
}

#[test]
fn a_request_is_answered_once_until_the_answer_fails() {
    let mut stage = approval(Look::dark());
    stage.part.shown_for(TOO_SOON);
    let request = first(&stage);
    let answer = |stage: &mut Window| give(stage, LIGHTHOUSE_COORDINATOR, &request, Answer::Once, &mut Tx::default());
    let on_its_way = |sent| Update::Answering { request: request.clone(), sent };
    answer(&mut stage);
    answer(&mut stage);
    assert_eq!(stage.done.len(), 1, "the harness hasn't spoken yet");
    told(&mut stage, on_its_way(true));
    answer(&mut stage);
    assert_eq!(stage.done.len(), 1);
    told(&mut stage, on_its_way(false));
    answer(&mut stage);
    assert_eq!(stage.done.len(), 2);
}

// Two at once

#[test]
fn the_second_click_of_a_double_click_does_not_answer_the_next_request() {
    let mut drawn = drawn(two(Look::dark()));
    let request = first(&drawn.state);
    let (x, y) = drawn.find(&format!("once-{request}")).unwrap();
    let click = |drawn: &mut Runtime<Window>| {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(FRAME);
    };
    click(&mut drawn);
    drawn.update(|s, tx| {
        s.hear(Update::Answered(request.clone()));
        poll(s, tx);
    });
    drawn.frame(FRAME);
    assert_eq!(drawn.find("once-per_next"), Some((x, y)), "it is in the same place");
    click(&mut drawn);
    assert_eq!(answered(&drawn), [(request.clone(), Answer::Once)]);
    drawn.state.part.shown_for(TOO_SOON);
    click(&mut drawn);
    assert_eq!(answered(&drawn), [(request, Answer::Once), ("per_next".into(), Answer::Once)]);
}

/// Whoever goes on writing after a click that came too soon must not press the button with their next space.
#[test]
fn a_click_that_does_not_count_leaves_the_keyboard_where_it_was() {
    for make in [approval as fn(Look) -> Window, long, file, automation, question, used_up] {
        for clicks in 1..6 {
            let mut drawn = drawn(make(Look::dark()));
            let card = card(&drawn.state, LIGHTHOUSE_COORDINATOR, FOLDER);
            let card =
                card.or_else(|| crate::card(&drawn.state, &crate::above(HARBOR), FOLDER)).expect("something waits");
            drawn.update(|_, tx| tx.focus(card.clone(), false));
            drawn.frame(FRAME);
            let mut buttons: Vec<String> = drawn
                .elements()
                .into_iter()
                .filter(|one| ["button", "radio", "checkbox"].contains(&one.role))
                .filter_map(|one| one.key.map(|key| key.to_string()))
                .collect();
            buttons.retain(|key| drawn.find(key).is_some());
            // The frame around a field is there to be written in, and the line above a card only closes it.
            buttons.retain(|key| !key.starts_with("around-") && !key.starts_with("thread-waits-"));
            assert!(!buttons.is_empty());
            for button in buttons {
                drawn.state.part.shown_for(Duration::ZERO);
                for _ in 0..clicks {
                    drawn.state.part.pass(Duration::from_millis(70));
                    if drawn.find(&button).is_some() {
                        host::click(&mut drawn, &button);
                    }
                }
                assert_eq!(drawn.presented_focus_key(), Some(&*card), "{button}, {clicks} clicks");
                drawn.state.part.pass(TOO_SOON * 3);
                drawn.key(press(Key::Text(" ".into())));
                drawn.frame(FRAME);
                drawn.key_up(press(Key::Text(" ".into())));
                drawn.frame(FRAME);
                assert_eq!(drawn.state.done, [], "{button}, {clicks} clicks");
            }
        }
    }
}

/// They went to "Allow once" with the keys, and then the card asked for something else.
#[test]
fn a_button_that_means_something_else_now_gives_the_keyboard_back() {
    let mut drawn = drawn(approval(Look::dark()));
    let request = first(&drawn.state);
    let once = format!("once-{request}");
    drawn.update(|_, tx| tx.focus(once.clone(), true));
    drawn.frame(FRAME);
    assert_eq!(drawn.presented_focus_key(), Some(&*once));
    tell_anew(&mut drawn, wider);
    // The field is next to it, and nothing that is typed there answers.
    let field = crate::question::field_key(&request, "instead");
    assert_eq!(drawn.presented_focus_key(), Some(&*field));
    drawn.state.part.shown_for(TOO_SOON);
    drawn.key(press(Key::Text(" ".into())));
    drawn.frame(FRAME);
    drawn.key_up(press(Key::Text(" ".into())));
    drawn.frame(FRAME);
    assert_eq!(answered(&drawn), []);
}

/// Somebody allows a command that looks harmless, and goes on clicking while the next ones come to the same place.
#[test]
fn a_row_of_fast_clicks_answers_only_the_first_of_several_requests() {
    // How long after each other, in milliseconds. The harness needs a moment to take an answer.
    for (between, takes) in [(200, 0), (200, 1), (90, 3), (450, 0), (499, 2)] {
        let mut stage = two(Look::dark());
        let mut third = stage.store().request("per_next").unwrap().clone();
        third.id = "per_third".into();
        stage.hear(Update::Asked(third));
        let mut drawn = drawn(stage);
        let request = first(&drawn.state);
        let (x, y) = drawn.find(&format!("once-{request}")).unwrap();
        let click = |drawn: &mut Runtime<Window>| {
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            drawn.frame(FRAME);
        };
        click(&mut drawn);
        for step in 0..14 {
            drawn.state.part.pass(Duration::from_millis(between));
            if step == takes {
                drawn.update(|s, _| s.hear(Update::Answered(request.clone())));
            }
            show(&mut drawn);
            click(&mut drawn);
            assert_eq!(answered(&drawn), [(request.clone(), Answer::Once)], "{between} ms, click {step}");
        }
        assert_eq!(drawn.find("once-per_next"), Some((x, y)), "it is in the same place");
        // They stop, and read it.
        drawn.state.part.pass(TOO_SOON);
        click(&mut drawn);
        assert_eq!(answered(&drawn), [(request, Answer::Once), ("per_next".into(), Answer::Once)]);
    }
}

/// The same with the space bar, the one key that presses a button.
#[test]
fn a_space_bar_that_is_held_down_or_hit_again_and_again_answers_nothing() {
    let mut drawn = drawn(approval(Look::dark()));
    let request = first(&drawn.state);
    let once = format!("once-{request}");
    drawn.update(move |_, tx| tx.focus(once.clone(), true));
    drawn.frame(FRAME);
    let space = || press(Key::Text(" ".into()));
    for _ in 0..20 {
        drawn.state.part.pass(Duration::from_millis(100));
        drawn.repeat_key(space());
        drawn.frame(FRAME);
        assert_eq!(answered(&drawn), [], "it is held down");
    }
    drawn.key_up(space());
    let hit = |drawn: &mut Runtime<Window>| {
        drawn.key(space());
        drawn.frame(FRAME);
        drawn.key_up(space());
        drawn.frame(FRAME);
    };
    drawn.state.part.shown_for(Duration::ZERO);
    for _ in 0..10 {
        drawn.state.part.pass(Duration::from_millis(200));
        hit(&mut drawn);
        assert_eq!(answered(&drawn), [], "again and again");
    }
    drawn.state.part.pass(TOO_SOON);
    hit(&mut drawn);
    assert_eq!(answered(&drawn), [(request, Answer::Once)]);
}

#[test]
fn a_thread_and_its_conversation_change_by_themselves() {
    let mut stage = two(Look::dark());
    // The thread is on the display, beside its conversation in the chat.
    let both = |stage: &mut Window| {
        let sessions = [LIGHTHOUSE_COORDINATOR, THREAD].map(|session| (session.to_owned(), FOLDER.to_owned())).into();
        crate::poll(stage, OnScreen { sessions, focused: false }, &mut Tx::default()).swapped
    };
    both(&mut stage);
    stage.part.shown_for(TOO_SOON);
    let request = first(&stage);
    stage.hear(Update::Answered(request));
    assert_eq!(both(&mut stage), [LIGHTHOUSE_COORDINATOR]);
    assert!(!stage.part.settled_in(LIGHTHOUSE_COORDINATOR), "the thread's request just came to the front here");
    assert!(stage.part.settled_in(THREAD), "and stood there in the thread all the time");
}

#[test]
fn nothing_can_be_pressed_that_the_window_did_not_name() {
    for stage in [approval(Look::dark()), question(Look::dark()), used_up(Look::dark())] {
        let mut drawn = drawn(stage);
        let (key, _) = main_button(&drawn.state);
        // Whoever draws the card forgot to say so before the frame.
        drawn.update(|s, tx| {
            crate::poll(s, OnScreen { focused: true, ..OnScreen::default() }, tx);
        });
        drawn.frame(FRAME);
        host::click(&mut drawn, &key);
        assert_eq!(drawn.state.done, [], "{key}");
    }
}

#[test]
fn coming_back_to_a_session_starts_the_time_again() {
    let mut stage = approval(Look::dark());
    stage.part.shown_for(TOO_SOON);
    let session = std::mem::replace(&mut stage.place, Place::Home);
    poll(&mut stage, &mut Tx::default());
    assert!(!stage.part.settled_in(LIGHTHOUSE_COORDINATOR));
    stage.place = session;
    poll(&mut stage, &mut Tx::default());
    assert!(!stage.part.settled_in(LIGHTHOUSE_COORDINATOR));
    stage.part.shown_for(TOO_SOON);
    poll(&mut stage, &mut Tx::default());
    assert!(stage.part.settled_in(LIGHTHOUSE_COORDINATOR));
}

#[test]
fn another_request_that_joins_moves_no_button() {
    let mut drawn = drawn(approval(Look::dark()));
    let request = first(&drawn.state);
    let places = |drawn: &mut Runtime<Window>| {
        ["reject", "look-always", "once"].map(|key| drawn.find(&format!("{key}-{request}")).unwrap())
    };
    let before = places(&mut drawn);
    drawn.update(|s, tx| {
        s.hear(Update::Asked(second()));
        poll(s, tx);
    });
    for _ in 0..30 {
        drawn.frame(FRAME);
        assert_eq!(places(&mut drawn), before);
    }
    assert!(host::words(&mut drawn).contains("1 more"));
}

#[test]
fn a_thread_is_named_with_its_own_folder() {
    let words = host::words(&mut drawn(of_a_thread_opened(Look::dark())));
    assert!(words.contains("# measure-the-wind"), "{words}");
    assert!(words.lines().any(|line| line == "In /work/lighthouse-wind"), "{words}");
    assert!(!words.lines().any(|line| line.ends_with(FOLDER) || line == "coordinator"), "{words}");
}

#[test]
fn nothing_hides_in_the_card() {
    let mut stage = approval_as(Look::dark(), |approval| {
        approval.action = "sh\u{200b}ell".into();
        approval.message = "me\u{202e}ssage".into();
        shell(approval, json!({"command": "rm \u{202e}a", "description": "Tidy\u{200e} up"}));
        approval.folder = None;
        approval.input = vec![("na\u{2066}me".into(), "val\u{feff}ue".into())];
        approval.always = vec!["rm\u{a0}*".into()];
    });
    let mut asker = stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone();
    (asker.title, asker.directory) = ("coor\u{202e}dinator".into(), "/work\u{200f}/lighthouse".into());
    stage.hear(Update::Session(Box::new(asker)));
    let mut drawn = drawn(ready(stage));
    go_to_always(&mut drawn);
    let words = host::words(&mut drawn);
    let hidden = ["200B", "202E", "2066", "FEFF", "00A0", "200F", "200E"];
    assert!(hidden.iter().all(|code| words.contains(&format!("⟨U+{code}⟩"))), "{words}");
    assert_eq!(card::plain(&words), words);
}

#[test]
fn long_names_and_messages_leave_the_buttons_on_screen() {
    let mut stage = approval_as(Look::dark(), |approval| {
        approval.message = "It wants to look at the lamps. ".repeat(60);
        approval.action = "the_harbor_server_".repeat(20);
    });
    let mut asker = stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone();
    asker.title = "Look at every lamp ".repeat(40);
    stage.hear(Update::Session(Box::new(asker)));
    for size in [(760.0, 380.0), (320.0, 420.0)] {
        let mut again = Stage::new(State::default(), Look::dark(), &[], stage.place.clone());
        again.store = stage.store.clone();
        let drawn = in_window(again, size);
        let (button, about) = main_button(&drawn.state);
        assert!(visible(&drawn, &button, size.1) >= size::ROW, "{size:?}");
        assert!(visible(&drawn, &about, size.1) >= 27.0, "{size:?}");
    }
}

/// The window gets the focus with this click, or got it `before`. Linux says no more than that it is unknown.
fn focus_and_click(drawn: &mut Runtime<Window>, key: &str) {
    let (x, y) = drawn.find(key).unwrap();
    drawn.window_focus(true);
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    drawn.frame(FRAME);
}

#[test]
fn a_click_that_brings_the_window_to_the_front_does_not_count() {
    for stage in [approval(Look::dark()), used_up(Look::dark())] {
        let mut drawn = drawn(stage);
        let (key, _) = main_button(&drawn.state);
        drawn.window_focus(false);
        drawn.state.part.focus(false);
        drawn.state.part.shown_for(TOO_SOON);
        focus_and_click(&mut drawn, &key);
        assert_eq!(drawn.state.done, []);
        drawn.state.part.focus(true);
        host::click(&mut drawn, &key);
        assert_eq!(drawn.state.done, [], "the second click of a double click comes too soon after it");
        drawn.state.part.shown_for(TOO_SOON);
        host::click(&mut drawn, &key);
        assert!(!drawn.state.done.is_empty());
    }
}

#[test]
fn the_first_click_counts_when_the_window_was_in_front_for_long() {
    let mut drawn = drawn(approval(Look::dark()));
    let (key, _) = main_button(&drawn.state);
    drawn.window_focus(false);
    drawn.window_focus(true);
    drawn.state.part.focus(true);
    drawn.state.part.shown_for(TOO_SOON);
    focus_and_click(&mut drawn, &key);
    assert_eq!(answered(&drawn).len(), 1);
}

// Questions

#[test]
fn a_question_takes_one_answer_and_another_takes_several() {
    let mut drawn = drawn(question(Look::dark()));
    let request = first(&drawn.state);
    let pick = |drawn: &mut Runtime<Window>, pick: &str| host::click(drawn, &format!("pick-{request}-{pick}"));
    host::click(&mut drawn, &format!("send-{request}"));
    assert_eq!(answered(&drawn), [], "nothing is answered yet");
    for picked in ["q0-The big one", "q0-The small one", "q1-The door", "q1-The harbor"] {
        pick(&mut drawn, picked);
    }
    assert_eq!(answered(&drawn), [], "nothing is sent before the button");
    host::click(&mut drawn, &format!("send-{request}"));
    let answers = json!({"q0": "The small one", "q1": ["The door", "The harbor"]});
    assert_eq!(answered(&drawn), [(request, Answer::Answers(answers))]);
}

#[test]
fn an_answer_of_ones_own_can_be_typed() {
    let mut drawn = drawn(question(Look::dark()));
    let request = first(&drawn.state);
    host::click(&mut drawn, &format!("pick-{request}-q0-The big one"));
    host::click(&mut drawn, &format!("own-{request}-q0"));
    drawn.key(press(Key::Text("A candle".into())));
    drawn.frame(FRAME);
    host::click(&mut drawn, &format!("send-{request}"));
    assert_eq!(answered(&drawn), [(request, Answer::Answers(json!({"q0": "A candle"})))]);
}

#[test]
fn a_question_that_cannot_be_shown_can_be_dismissed() {
    let mut drawn = drawn(questions_as(Look::dark(), |all| all.questions.clear()));
    let request = first(&drawn.state);
    assert!(host::words(&mut drawn).contains("this app can't show"));
    host::click(&mut drawn, &format!("dismiss-{request}"));
    assert_eq!(answered(&drawn), [(request, Answer::Dismiss)]);
}

#[test]
fn a_request_that_a_duel_holds_back_can_only_be_refused_and_only_when_that_lasts() {
    let mut drawn = drawn(held(Look::dark()));
    let request = first(&drawn.state);
    let shown = host::words(&mut drawn);
    assert!(shown.contains("Hidden for a moment") && !shown.contains("OpenCode"), "{shown}");
    let refuse = format!("refuse-{request}");
    for button in ["dismiss", "send", "once", "reject", "refuse"] {
        assert!(drawn.presented(&format!("{button}-{request}")).is_none(), "{button}");
    }
    drawn.state.part.shown_for(Duration::ZERO);
    let wait = |drawn: &mut Runtime<Window>, time| {
        drawn.state.part.pass(Duration::from_millis(time));
        drawn.update(|s, tx| _ = poll(s, tx));
        drawn.frame(FRAME);
    };
    wait(&mut drawn, 9000);
    assert!(drawn.presented(&refuse).is_none());
    wait(&mut drawn, 1000);
    let shown = host::words(&mut drawn);
    assert!(shown.contains("longer than it should") && !shown.contains("OpenCode"), "{shown}");
    host::click(&mut drawn, &refuse);
    assert_eq!(answered(&drawn), [], "it came under the pointer just now");
    present(&mut drawn);
    drawn.state.part.pass(TOO_SOON);
    host::click(&mut drawn, &refuse);
    assert_eq!(answered(&drawn), [(request, Answer::Reject)]);
}

#[test]
fn all_that_a_finger_touches_is_tall_enough() {
    let keys = |make: fn(Look) -> Window, keys: &[&str]| {
        let drawn = drawn(make(Look::dark().for_touch()));
        let id = drawn.state.store.requests().first().map_or(LIMIT.to_owned(), |request| request.id.clone());
        for key in keys {
            let ([_, _, _, high], _) = drawn.presented(&key.replace('@', &id)).unwrap_or_else(|| panic!("no {key}"));
            assert!(high >= size::TOUCH, "{key} is {high} tall");
        }
    };
    keys(approval, &["reject-@", "look-always-@", "once-@"]);
    keys(question, &["pick-@-q0-The big one", "pick-@-q1-The door", "around-own-@-q0", "dismiss-@", "send-@"]);
    keys(used_up, &["for-@-all", "for-@-ses_maps", "way-@-wait", "way-@-chatgpt/wide", "go-on-@"]);
}

/// There is no pointer that could rest on the button.
#[test]
fn what_reject_does_stands_on_the_card_for_a_finger() {
    let rejects = "other requests that came with it. The agent stops.";
    assert!(host::words(&mut drawn(touched_approval(Look::dark()))).contains(rejects));
    assert!(!host::words(&mut drawn(approval(Look::dark()))).contains(rejects));
}

#[test]
fn a_touch_beside_the_text_of_the_field_writes_in_it() {
    let mut drawn = drawn(touched(Look::dark()));
    let request = first(&drawn.state);
    let ([x, y, _, _], _) = drawn.presented(&format!("around-own-{request}-q0")).unwrap();
    drawn.pointer_down(x + 20.0, y + 3.0);
    drawn.pointer_up(x + 20.0, y + 3.0);
    drawn.frame(FRAME);
    drawn.key(press(Key::Text("A candle".into())));
    drawn.frame(FRAME);
    host::click(&mut drawn, &format!("send-{request}"));
    assert_eq!(answered(&drawn), [(request, Answer::Answers(json!({"q0": "A candle"})))]);
}

fn typing(words: &str) -> (Window, String) {
    let mut stage = question(Look::dark());
    let request = first(&stage);
    stage.part.shown_for(TOO_SOON);
    stage.part.choice(&request, "q1").unwrap().write_for_test(words);
    (stage, request)
}

/// The harness says something, as the window hears it.
fn told(stage: &mut Window, update: Update) {
    stage.hear(update.clone());
    hear(stage, &update, &mut Tx::default());
    poll(stage, &mut Tx::default());
}

fn given_back(stage: &Window) -> bool {
    let words = Insert::Text("Pictures: A candle".into());
    let inserted = stage.done.contains(&Done::Inserted(LIGHTHOUSE_COORDINATOR.into(), words));
    let said = stage.done.iter().any(|done| matches!(done, Done::Said(says) if says.contains("in the text box")));
    assert_eq!(inserted, said);
    inserted
}

fn send(stage: &mut Window, request: &str) {
    give(stage, LIGHTHOUSE_COORDINATOR, request, Answer::Answers(json!({"q1": ["A candle"]})), &mut Tx::default());
    stage.hear(Update::Answering { request: request.into(), sent: true });
}

#[test]
fn what_was_typed_for_a_question_that_is_gone_goes_into_the_text_box() {
    let (mut stage, request) = typing("A candle");
    told(&mut stage, Update::Answered(request));
    assert!(given_back(&stage));
}

#[test]
fn what_was_sent_stays_out_of_the_text_box() {
    let (mut stage, request) = typing("A candle");
    send(&mut stage, &request);
    told(&mut stage, Update::Answered(request));
    assert!(!given_back(&stage));
}

/// The harness says that the answer got through before it says that the question is over.
#[test]
fn what_got_through_stays_out_of_the_text_box() {
    let (mut stage, request) = typing("A candle");
    send(&mut stage, &request);
    let ticket = *stage.part.sent.keys().next().expect("it was sent");
    told(&mut stage, Update::Done(ticket));
    told(&mut stage, Update::Answered(request));
    assert!(!given_back(&stage));
}

/// The card shows the next question before the harness says anything about the first.
#[test]
fn an_answer_is_known_while_another_question_waits() {
    for refused in [false, true] {
        let (mut stage, request) = typing("A candle");
        let mut second = stage.store.request(&request).expect("it waits").clone();
        second.id = "second".into();
        stage.hear(Update::Asked(second));
        poll(&mut stage, &mut Tx::default());
        send(&mut stage, &request);
        let ticket = *stage.part.sent.keys().next().expect("it was sent");
        if refused {
            // Somebody else was faster.
            told(&mut stage, Update::Answered(request));
            told(&mut stage, Update::Refused { ticket, why: types::Refusal::Failed("gone".into()) });
        } else {
            told(&mut stage, Update::Done(ticket));
            told(&mut stage, Update::Answered(request));
        }
        assert_eq!(given_back(&stage), refused);
        assert!(stage.store.request("second").is_some());
        // What is typed for the second is its own.
        stage.part.choice("second", "q1").expect("it waits").write_for_test("A lamp");
        told(&mut stage, Update::Answered("second".into()));
        let lamp = Insert::Text("Pictures: A lamp".into());
        assert!(stage.done.contains(&Done::Inserted(LIGHTHOUSE_COORDINATOR.into(), lamp)), "it was answered elsewhere");
    }
}

#[test]
fn a_refused_answer_is_not_lost() {
    let refused = |stage: &Window| Update::Refused {
        ticket: *stage.part.sent.keys().next().expect("it was sent"),
        why: types::Refusal::Failed("gone".into()),
    };
    // Somebody else was faster.
    let (mut stage, request) = typing("A candle");
    send(&mut stage, &request);
    told(&mut stage, Update::Answered(request));
    let why = refused(&stage);
    told(&mut stage, why);
    assert!(given_back(&stage));
    // The question still waits, and so does what was typed.
    let (mut stage, request) = typing("A candle");
    send(&mut stage, &request);
    let why = refused(&stage);
    told(&mut stage, Update::Answering { request: request.clone(), sent: false });
    told(&mut stage, why);
    assert!(!given_back(&stage));
    assert_eq!(typed(&stage, &request).unwrap().words, "Pictures: A candle");
    send(&mut stage, &request);
    assert_eq!(stage.done.len(), 2, "it can be sent again");
}

#[test]
fn a_refusal_alone_makes_the_buttons_work_again() {
    let mut stage = approval(Look::dark());
    stage.part.shown_for(TOO_SOON);
    let request = first(&stage);
    give(&mut stage, LIGHTHOUSE_COORDINATOR, &request, Answer::Once, &mut Tx::default());
    told(&mut stage, Update::Answering { request: request.clone(), sent: true });
    let ticket = *stage.part.sent.keys().next().unwrap();
    told(&mut stage, Update::Refused { ticket, why: types::Refusal::Failed("no".into()) });
    let mut drawn = drawn(stage);
    host::click(&mut drawn, &format!("once-{request}"));
    assert_eq!(answered(&drawn).len(), 2);
}

#[test]
fn whoever_does_not_answer_gets_nothing_back() {
    let (mut stage, request) = typing("A candle");
    give(&mut stage, LIGHTHOUSE_COORDINATOR, &request, Answer::Dismiss, &mut Tx::default());
    told(&mut stage, Update::Answered(request));
    assert!(!given_back(&stage));
}

#[test]
fn without_a_text_box_the_words_are_said() {
    let (mut stage, request) = typing("A candle");
    stage.place = Place::Home;
    told(&mut stage, Update::Answered(request));
    assert!(matches!(&stage.done[..], [Done::Said(says)] if says.contains("Pictures: A candle")));
}

/// The next window, before the harness has said anything, with what was typed in this one.
fn next(typed: &Window) -> Window {
    let mut next = question(Look::dark());
    for field in fields(&typed.part) {
        take_field(&mut next.part, field).unwrap();
    }
    next
}

#[test]
fn what_was_typed_is_in_the_field_of_the_next_window() {
    let (stage, request) = typing("A candle");
    let mut next = next(&stage);
    assert_eq!(fields(&next.part), fields(&stage.part), "also before the question is known");
    poll(&mut next, &mut Tx::default());
    assert_eq!(typed(&next, &request).unwrap().words, "Pictures: A candle");
    assert_eq!(fields(&next.part), fields(&stage.part));
    let unknown = Field::new(&["answer", "a"], "words").unwrap();
    assert!(take_field(&mut next.part, unknown).is_err());
}

/// The question was answered elsewhere while no window was open. The harness doesn't tell of it any more.
#[test]
fn what_was_typed_for_a_question_that_is_over_by_the_next_window_goes_into_the_text_box() {
    let (stage, request) = typing("A candle");
    let mut next = next(&stage);
    next.hear(Update::Answered(request));
    let words = Insert::Text("A candle".into());
    let inserted = |stage: &Window| {
        stage.done.iter().filter(|done| **done == Done::Inserted(LIGHTHOUSE_COORDINATOR.into(), words.clone())).count()
    };
    // Nobody knows before the harness is heard, and for a moment after that.
    next.clock = 100.0;
    poll(&mut next, &mut Tx::default());
    told(&mut next, Update::Connected);
    next.clock = 100.0 + ASKED_AGAIN - 0.1;
    poll(&mut next, &mut Tx::default());
    assert_eq!(inserted(&next), 0);
    // Somewhere else, nobody would see where they went.
    next.clock = 100.0 + ASKED_AGAIN;
    let there = std::mem::replace(&mut next.place, Place::Home);
    poll(&mut next, &mut Tx::default());
    assert_eq!((inserted(&next), fields(&next.part).len()), (0, 1));
    next.place = there;
    poll(&mut next, &mut Tx::default());
    poll(&mut next, &mut Tx::default());
    assert_eq!((inserted(&next), fields(&next.part).len()), (1, 0));
}

/// What to do instead of a request that waits is there in the next window too, and when the request is over, it is said so.
#[test]
fn what_to_do_instead_is_kept_for_the_next_window() {
    for over in [false, true] {
        let mut drawn = drawn(approval(Look::dark()));
        let request = first(&drawn.state);
        write_instead(&mut drawn, "Read the plan.");
        let mut next = approval(Look::dark());
        fields(&drawn.state.part).into_iter().for_each(|field| take_field(&mut next.part, field).unwrap());
        if over {
            next.hear(Update::Answered(request.clone()));
        }
        next.clock = 100.0;
        poll(&mut next, &mut Tx::default());
        told(&mut next, Update::Connected);
        next.clock = 100.0 + ASKED_AGAIN;
        poll(&mut next, &mut Tx::default());
        let words = || typed(&next, &request).map(|typed| typed.words);
        let said = |done: &Done| matches!(done, Done::Said(says) if says.starts_with(REQUEST));
        assert_eq!(words(), (!over).then(|| "Read the plan.".to_owned()));
        assert_eq!(next.done.iter().any(said), over, "{:?}", next.done);
    }
}

// A used-up limit

fn went_on(drawn: &Runtime<Window>) -> Vec<(String, Option<String>, bool)> {
    let on = |done: &Done| match done {
        Done::Sent(Command::GoOn { session, model, at }) => {
            let model =
                model.as_ref().map(|m| format!("{}/{}/{}", m.provider, m.id, m.effort.as_deref().unwrap_or("-")));
            Some((session.clone(), model, at.is_some()))
        }
        _ => None,
    };
    drawn.state.done.iter().filter_map(on).collect()
}

#[test]
fn a_used_up_limit_is_asked_about_once_for_all_threads() {
    let mut drawn = drawn(used_up(Look::dark()));
    let words = host::words(&mut drawn);
    for wanted in ["Claude: the limit “5 hours” is used up", "It resets", "3 threads stopped", "Costs money"] {
        assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
    }
    assert!(!words.contains("Continue now with Large\nContinue now with Large"));
    assert!(drawn.find(&format!("way-{LIMIT}-claude/large")).is_none(), "the limit stops this one");
    assert_eq!(went_on(&drawn), []);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    let waits = |id: &str| (id.to_owned(), None, true);
    assert_eq!(went_on(&drawn), [waits("ses_maps"), waits("ses_lamps"), waits("ses_stairs")]);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn).len(), 3, "it was sent already");
    // The harness refuses, so it can be tried again.
    let tickets: Vec<Ticket> = drawn.state.part.going.keys().copied().collect();
    for ticket in tickets {
        let why = types::Refusal::Failed("no".into());
        drawn.update(|s, tx| hear(s, &Update::Refused { ticket, why }, tx));
    }
    drawn.frame(FRAME);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn).len(), 6);
}

#[test]
fn a_click_right_after_the_question_about_a_limit_appeared_is_ignored() {
    let mut drawn = in_front(used_up(Look::dark()), SIZE, draw);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn), []);
    drawn.state.part.shown_for(TOO_SOON);
    // One more thread changes what the button does.
    drawn.update(|s, tx| {
        let mut another = s.store.session("ses_maps").unwrap().clone();
        another.id = "ses_another".into();
        s.hear(Update::Session(Box::new(another)));
        poll(s, tx);
    });
    drawn.frame(FRAME);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn), []);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn).len(), 4);
}

#[test]
fn each_thread_can_go_on_in_its_own_way() {
    let mut drawn = drawn(used_up_each(Look::dark()));
    let words = host::words(&mut drawn);
    assert!(words.contains("1 thread waits for the limit, 2 threads continue now. 1 thread costs money"), "{words}");
    // The scene was made in a window of another height.
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    let expected = [
        ("ses_maps".to_owned(), None, true),
        ("ses_lamps".to_owned(), Some("chatgpt/wide/-".to_owned()), false),
        ("ses_stairs".to_owned(), Some("claude-api/large/high".to_owned()), false),
    ];
    assert_eq!(went_on(&drawn), expected);
}

#[test]
fn a_limit_that_nobody_knows_the_end_of_is_never_waited_for_unasked() {
    let mut stage = used_up(Look::dark());
    // The refusal didn't say when it renews. The list of limits may still know.
    let mut plans = stage.store.plans.clone().unwrap();
    plans.iter_mut().flat_map(|plan| &mut plan.limits).for_each(|limit| limit.renews = None);
    stage.hear(Update::Limits(plans));
    for id in ["ses_maps", "ses_lamps", "ses_stairs"] {
        let mut session = stage.store.session(id).unwrap().clone();
        let Some(types::Halted { why: types::Halt::UsedUp(used_up), .. }) = &mut session.halted else { panic!() };
        used_up.renews = None;
        stage.hear(Update::Session(Box::new(session)));
    }
    let known = stage.store.clone();
    let mut unknown = drawn(ready(stage));
    let words = host::words(&mut unknown);
    assert!(words.contains("Choose how they continue") && words.contains("It isn't known when it resets"), "{words}");
    host::click(&mut unknown, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&unknown), []);

    let mut stage = used_up(Look::dark());
    let plans = stage.store.plans.clone().unwrap();
    stage.store = known;
    stage.hear(Update::Limits(plans));
    let words = host::words(&mut drawn(ready(stage)));
    assert!(words.contains("It resets") && !words.contains("It isn't known"), "{words}");
}

#[test]
fn a_limit_can_wait_and_the_text_box_comes_back() {
    let mut drawn = drawn(used_up_here(Look::dark()));
    let Place::Session(here) = drawn.state.place.clone() else { panic!("a conversation") };
    assert!(crate::card(&drawn.state, &here, FOLDER).is_some());
    host::click(&mut drawn, &format!("later-{LIMIT}"));
    assert_eq!(drawn.state.done, [], "nothing is decided");
    assert!(crate::card(&drawn.state, &here, FOLDER).is_none(), "the text box is there");
    show(&mut drawn);
    // The line above it opens the card again. There it needs no second way to put it away.
    host::click(&mut drawn, &format!("thread-waits-{here}-{LIMIT}"));
    show(&mut drawn);
    drawn.state.part.shown_for(TOO_SOON);
    drawn.frame(FRAME);
    assert!(drawn.find(&format!("later-{LIMIT}")).is_none());
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn).len(), 1);
}

/// Time goes by, and what comes before every frame notices it.
fn at(drawn: &mut Runtime<Window>, now: types::Time) {
    drawn.update(|s, tx| {
        s.now = now;
        poll(s, tx);
    });
    drawn.frame(FRAME);
}

fn renews(drawn: &Runtime<Window>) -> types::Time {
    drawn.state.store.used_up()[0].used_up.renews.unwrap()
}

#[test]
fn a_limit_that_has_reset_says_so_and_goes_on_now() {
    let mut drawn = drawn(used_up_here(Look::dark()));
    let Place::Session(here) = drawn.state.place.clone() else { panic!("a conversation") };
    let over = renews(&drawn);
    at(&mut drawn, over - 1);
    assert!(host::words(&mut drawn).contains("Continue automatically today at"));
    drawn.state.part.shown_for(TOO_SOON);
    // The words of the button change under the pointer.
    at(&mut drawn, over);
    let words = host::words(&mut drawn);
    assert!(words.contains("has reset") && words.contains("It reset today at"), "{words}");
    assert!(!words.contains("used up") && !words.contains("automatically"), "{words}");
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn), [], "nobody has read that yet");
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("later-{LIMIT}"));
    show(&mut drawn);
    let words = host::words(&mut drawn);
    assert!(words.contains("has reset, and can continue now") && !words.contains("used up"), "{words}");
    host::click(&mut drawn, &format!("thread-waits-{here}-{LIMIT}"));
    show(&mut drawn);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn), [(here, None, false)]);
}

#[test]
fn a_limit_that_stops_another_later_shows_its_card_and_waits_for_the_later_time() {
    let mut drawn = drawn(used_up_here(Look::dark()));
    let first = renews(&drawn);
    host::click(&mut drawn, &format!("later-{LIMIT}"));
    let day = 24 * 60 * 60 * 1000;
    drawn.update(|s, _| {
        let mut other = s.store.used_up()[0].sessions[0].clone();
        other.id = "ses_other".into();
        other.created += 1;
        let Some(types::Halted { why: types::Halt::UsedUp(used_up), .. }) = &mut other.halted else { panic!() };
        used_up.renews = Some(first + day);
        s.hear(Update::Session(Box::new(other)));
        s.place = Place::Session("ses_other".into());
    });
    at(&mut drawn, first + day / 2);
    show(&mut drawn);
    drawn.state.part.shown_for(TOO_SOON);
    let words = host::words(&mut drawn);
    assert!(words.contains("is used up") && words.contains("Continue automatically"), "{words}");
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    let sent = drawn.state.done.iter().filter_map(|done| match done {
        Done::Sent(Command::GoOn { at, .. }) => Some(*at),
        _ => None,
    });
    // The first would only run into the same limit again.
    assert_eq!(sent.collect::<Vec<_>>(), [Some(first + day); 2]);
}

#[test]
fn a_limit_is_put_away_in_one_conversation_only() {
    let mut drawn = drawn(used_up(Look::dark()));
    let stopped: Vec<String> =
        drawn.state.store.used_up()[0].sessions.iter().map(|session| session.id.clone()).collect();
    drawn.state.place = Place::Session(stopped[0].clone());
    at(&mut drawn, 0);
    show(&mut drawn);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("later-{LIMIT}"));
    let stands = |id: &String| crate::card(&drawn.state, id, FOLDER).is_some();
    assert_eq!(stopped.iter().map(stands).collect::<Vec<_>>(), [false, true, true]);
}

#[test]
fn a_model_that_costs_money_all_at_once_is_read_first() {
    let mut drawn = drawn(used_up_here(Look::dark()));
    host::click(&mut drawn, &format!("way-{LIMIT}-chatgpt/wide"));
    assert!(host::words(&mut drawn).contains("Continue with Wide"));
    drawn.state.part.shown_for(TOO_SOON);
    let told = |s: &Window| {
        let directory = s.store.used_up()[0].sessions[0].directory.clone();
        (directory.clone(), s.store.catalog(&directory).unwrap().clone().unwrap())
    };
    let hear = |drawn: &mut Runtime<Window>, change: fn(&mut Catalog)| {
        drawn.update(|s, tx| {
            let (directory, mut catalog) = told(s);
            change(&mut catalog);
            s.hear(Update::Catalog { directory, catalog: Ok(catalog) });
            poll(s, tx);
        });
        drawn.frame(FRAME);
    };
    hear(&mut drawn, |catalog| catalog.providers.iter_mut().for_each(|provider| provider.subscription = false));
    assert!(host::words(&mut drawn).contains("1 thread costs money"));
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn), []);
    drawn.state.part.shown_for(TOO_SOON);
    // One that is gone is let go of.
    hear(&mut drawn, |catalog| catalog.models.retain(|model| model.id != "wide"));
    let words = host::words(&mut drawn);
    assert!(!words.contains("Wide") && words.contains("Continue automatically"), "{words}");
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn), []);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert!(matches!(&went_on(&drawn)[..], [(_, None, true)]));
}

#[test]
fn three_models_stand_there_until_somebody_wants_more() {
    let mut drawn = drawn(used_up_here(Look::dark()));
    let ways = |drawn: &mut Runtime<Window>| {
        host::words(drawn).lines().filter(|line| line.starts_with("Continue now")).count()
    };
    let first = ways(&mut drawn);
    assert!(host::words(&mut drawn).contains("Other models ("));
    host::click(&mut drawn, &format!("more-{LIMIT}"));
    settle(&mut drawn);
    assert!(ways(&mut drawn) > first && !host::words(&mut drawn).contains("Other models ("));
}

#[test]
fn with_one_way_there_is_one_button_that_says_it() {
    for (renews, says) in [(true, "Continue automatically today at"), (false, "Try again")] {
        let mut stage = used_up_here(Look::dark());
        let mut session = stage.store.used_up()[0].sessions[0].clone();
        stage.hear(Update::Catalog { directory: session.directory.clone(), catalog: Ok(Catalog::default()) });
        if !renews {
            let Some(types::Halted { why: types::Halt::UsedUp(used_up), .. }) = &mut session.halted else { panic!() };
            used_up.renews = None;
            stage.store.plans = None;
            stage.hear(Update::Session(Box::new(session)));
        }
        let mut drawn = drawn(ready(stage));
        let words = host::words(&mut drawn);
        assert!(words.contains(says), "{says} isn't in:\n{words}");
        assert!(drawn.find(&format!("way-{LIMIT}-wait")).is_none(), "{words}");
        host::click(&mut drawn, &format!("go-on-{LIMIT}"));
        assert_eq!(went_on(&drawn).len(), 1, "{says}");
    }
}

#[test]
fn a_banked_reset_is_mentioned() {
    let mut stage = used_up(Look::dark());
    let until = stage.now + 1_000_000_000;
    let mut plans = stage.store.plans.clone().unwrap();
    plans.iter_mut().find(|plan| plan.provider == "claude").unwrap().resets = Some(vec![types::BankedReset { until }]);
    stage.hear(Update::Limits(plans));
    assert!(host::words(&mut drawn(stage)).contains("You have a saved reset"));
}

#[test]
fn the_models_are_asked_for_once() {
    let mut stage = Stage::new(State::default(), Look::dark(), &recordings::usage(), Place::Session(HARBOR.into()));
    for _ in 0..3 {
        poll(&mut stage, &mut Tx::default());
    }
    assert_eq!(stage.done, [Done::Sent(Command::Catalog { directory: FOLDER.into() })]);
}

// How it moves

#[test]
fn a_card_appears_in_its_place_and_a_click_in_the_middle_works() {
    for less in [false, true] {
        let mut stage = quiet(Look::dark());
        stage.part.shown_for(TOO_SOON);
        let mut drawn = in_front(stage, (760.0, 320.0), draw_quiet);
        drawn.set_system_reduced_motion(less);
        drawn.frame(FRAME);
        host::click(&mut drawn, "ask");
        let place = drawn.find("once-per_waits").expect("it is there at once");
        assert!(less || drawn.frame(FRAME), "it fades in");
        host::click(&mut drawn, "once-per_waits");
        assert_eq!(answered(&drawn), [], "too soon, with less motion: {less}");
        for _ in 0..6 {
            drawn.frame(FRAME);
            assert_eq!(drawn.find("once-per_waits"), Some(place), "nothing slides, with less motion: {less}");
        }
        drawn.state.part.shown_for(TOO_SOON);
        host::click(&mut drawn, "once-per_waits");
        assert_eq!(answered(&drawn), [("per_waits".into(), Answer::Once)], "with less motion: {less}");
        let busy = (0..600).take_while(|_| drawn.frame(FRAME)).count();
        assert!(busy < 200, "it asked for {busy} frames, with less motion: {less}");
        assert!((0..60).all(|_| !drawn.frame(FRAME)), "nothing changes, so nothing is drawn");
    }
}

#[test]
fn keys_that_were_meant_for_the_text_box_press_nothing() {
    let mut stage = approval(Look::dark());
    stage.part.shown_for(TOO_SOON);
    let request = first(&stage);
    let mut drawn = in_front(stage, SIZE, draw);
    drawn.update(|_, tx| tx.focus(format!("request-{request}"), false));
    drawn.frame(FRAME);
    for key in [Key::Text(" ".into()), Key::Text("a".into()), Key::Enter] {
        drawn.key(press(key));
        drawn.frame(FRAME);
    }
    assert_eq!(answered(&drawn), []);
}

#[test]
fn a_change_that_is_only_partly_there_cannot_be_allowed_unawares() {
    for width in [760.0, 320.0] {
        let mut drawn = in_front(cut(Look::dark()), (width, 700.0), draw);
        drawn.state.part.shown_for(TOO_SOON);
        let words = host::words(&mut drawn);
        for wanted in [
            "Only the first 168 KB of the change to docs/rooms.md are shown here. In all, it adds 41000 lines and removes 12.",
            "The whole change, also what isn't shown, this one time",
        ] {
            assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
        }
        assert!(!words.contains("in all"), "{words}");
        let request = first(&drawn.state);
        assert!(drawn.find(&format!("look-always-{request}")).is_none());
        assert!(words.lines().any(|line| line == "More below, scroll to read it · 5001 lines here"), "{words}");
        // The button says it too, all of it in the card.
        let once = format!("once-{request}");
        assert!(words.lines().any(|line| line == "Allow all, also what isn't shown"), "{words}");
        let ([x, _, w, _], _) = drawn.presented(&once).unwrap();
        assert!(x >= 0.0 && x + w <= width, "{x} and {w} in {width}");
        assert_eq!(color_of(&drawn, &once), Some(drawn.state.look.raised), "nothing invites to press it");
        host::click(&mut drawn, &once);
        assert_eq!(answered(&drawn), [(request, Answer::Once)]);
    }
}

#[test]
fn a_change_that_stands_there_whole_has_a_main_button() {
    let drawn = drawn(file(Look::dark()));
    let look = &drawn.state.look;
    let request = first(&drawn.state);
    assert_eq!(color_of(&drawn, &format!("once-{request}")), Some(look.accent));
    assert_eq!(color_of(&drawn, &format!("reject-{request}")), Some(look.raised));
}

/// What `key` is filled with.
fn color_of(drawn: &Runtime<Window>, key: &str) -> Option<rune::Color> {
    let all = drawn.elements();
    all.iter().find(|one| one.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).effective_fill
}

fn changed_by_patch(change: Change, written: &str) -> Window {
    approval_as(Look::dark(), |approval| {
        approval.action = "edit".into();
        approval.resources = vec![change.path.clone()];
        let input = json!({"patchText": written});
        approval.step =
            Some(Box::new(Step { tool: "patch".into(), input, changes: vec![change.clone()], ..Step::default() }));
    })
}

fn change(path: &str, patch: &str) -> Change {
    Change { path: path.into(), change: ChangeKind::Modified, added: 1, removed: 1, patch: Some(patch.into()) }
}

#[test]
fn what_happens_to_other_files_is_told_above_the_change() {
    let mut stage = moved(Look::dark());
    let mut request = stage.store.requests()[0].clone();
    let Ask::Approval(approval) = &mut request.ask else { panic!("an approval") };
    approval.uncompared = vec!["/etc/lamps".into()];
    stage.hear(Update::Asked(request));
    let words = host::words(&mut drawn(ready(stage)));
    let at =
        |wanted: &str| words.lines().position(|line| line == wanted).unwrap_or_else(|| panic!("{wanted}: {words}"));
    for says in [
        "docs/guide.py is moved to docs/rooms/guide.py. All of its content moves, not only these lines.",
        "docs/rooms/guide.py is there already. Allowing replaces it.",
        "It isn't known whether /etc/lamps was changed after the agent asked.",
    ] {
        assert!(at(says) < at("Changes: docs/rooms/guide.py (+1 -1)"), "{words}");
    }
}

#[test]
fn a_change_that_would_undo_another_can_only_be_allowed_knowingly() {
    let mut drawn = in_front(ready(file(Look::dark())), (760.0, 700.0), draw);
    let request = first(&drawn.state);
    let key = |what: &str| format!("{what}-{request}");
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &key("once"));
    assert_eq!(answered(&drawn), [(request.clone(), Answer::Once)]);
    // Somebody changed the file in the meantime, so the harness didn't do it.
    let ticket = *drawn.state.part.sent.keys().next().expect("an answer is on its way");
    let files = vec!["docs/guide.md".to_owned()];
    let refused = Update::Refused { ticket, why: Refusal::Outdated { why: "It was changed.".into(), files } };
    // The adapter says first that the answer didn't get through, and then why.
    drawn.update(|s, tx| {
        let failed = Update::Answering { request: request.clone(), sent: false };
        for update in [failed, refused.clone()] {
            assert_eq!(crate::shows_itself(s, &update), update == refused);
            s.hear(update.clone());
            crate::hear(s, &update, tx);
        }
    });
    show(&mut drawn);
    let words = host::words(&mut drawn);
    for wanted in [
        "docs/guide.md was changed after the agent asked, so nothing was done yet. Allowing undoes that change.",
        "The change above. It undoes what was changed in docs/guide.md since",
        "This request has changed: more is known now. Read it again.",
    ] {
        assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
    }
    assert!(drawn.find(&key("look-always")).is_none());
    // The button in the same place means something else now, so a second click has to wait.
    host::click(&mut drawn, &key("once"));
    assert_eq!(answered(&drawn).len(), 1);
    drawn.pointer_move(1.0, 1.0);
    settle(&mut drawn);
    assert_eq!(color_of(&drawn, &key("once")), Some(drawn.state.look.raised), "nothing invites to press it");
    drawn.state.part.pass(TOO_SOON);
    host::click(&mut drawn, &key("once"));
    assert_eq!(answered(&drawn)[1..], [(request.clone(), Answer::Anyway)]);
}

#[test]
fn the_agent_can_be_told_to_look_again() {
    for size in [(760.0, 700.0), (320.0, 700.0)] {
        let mut drawn = in_front(outdated(Look::dark()), size, draw);
        let again = format!("again-{}", first(&drawn.state));
        let ([x, _, w, _], _) = drawn.presented(&again).unwrap();
        assert!(x >= 0.0 && x + w <= size.0, "{x} and {w} in {}", size.0);
        host::click(&mut drawn, &again);
        let words = "docs/guide.md changed since you read it. Read it again before you change it.";
        assert_eq!(answered(&drawn), [(first(&drawn.state), Answer::RejectWith(words.into()))]);
    }
}

/// Their own change is at stake, so what they say about it goes along.
#[test]
fn what_was_written_goes_along_when_the_agent_has_to_redo_it() {
    let mut drawn = in_front(outdated(Look::dark()), (760.0, 700.0), draw);
    let request = first(&drawn.state);
    write_instead(&mut drawn, "Keep my change in line 3.");
    host::click(&mut drawn, &format!("again-{request}"));
    let words =
        "docs/guide.md changed since you read it. Read it again before you change it.\nKeep my change in line 3.";
    assert_eq!(answered(&drawn), [(request, Answer::RejectWith(words.into()))]);
}

#[test]
fn the_rest_of_a_large_change_can_be_opened() {
    let mut drawn = in_front(cut(Look::dark()), (760.0, 700.0), draw);
    let request = first(&drawn.state);
    host::click(&mut drawn, &format!("whole-docs/rooms.md-{request}"));
    let item = types::Item::Asked { request, path: "docs/rooms.md".into() };
    assert_eq!(drawn.state.done, [Done::Showed(item, host::Beside::Over)]);
}

/// The harness also names a file when it shortened only what the agent wrote, and the change itself is whole.
#[test]
fn a_change_that_is_whole_after_all_is_shown_as_whole() {
    let mut stage = file(Look::dark());
    let mut request = stage.store.requests()[0].clone();
    let Ask::Approval(approval) = &mut request.ask else { panic!("an approval") };
    approval.cut = vec!["docs/guide.md".into()];
    stage.hear(Update::Asked(request.clone()));
    let mut drawn = drawn(ready(stage));
    let words = host::words(&mut drawn);
    assert!(!words.contains("Only the first") && !words.contains("this one time"), "{words}");
    assert!(drawn.find(&format!("look-always-{}", request.id)).is_some());
}

#[test]
fn a_change_that_nobody_can_see_is_told() {
    let says = "In guide.md, only spaces, tabs or line ends change.";
    for (lines, end) in [
        ("-a\r\n+a\n", "-a⟨1 CR⟩"),
        ("-a\n+a   \n", "+a⟨3 spaces⟩"),
        ("-a\n+a \t\r\n", "+a⟨1 space, 1 tab, 1 CR⟩"),
        ("-a\n-b\n+\ta\n+\tb\n+\t\n", "+⟨1 tab⟩"),
    ] {
        let patch = format!("--- guide.md\n+++ guide.md\n@@ -1,2 +1,2 @@\n{lines}");
        let words = host::words(&mut drawn(changed_by_patch(change("guide.md", &patch), "")));
        assert!(words.contains(says) && words.lines().any(|line| line == end), "{lines:?}: {words}");
    }
    let words = host::words(&mut drawn(file(Look::dark())));
    assert!(!words.contains("only spaces") && !words.contains("is moved") && !words.contains("indentation"), "{words}");
}

/// What a card about an approval has to judge by, line by line.
fn judged_by(stage: &Window) -> Vec<String> {
    use crate::approval::{Evidence, Line};
    let Ask::Approval(approval) = &stage.store.requests()[0].ask else { panic!("an approval") };
    let words = |line: &Line| match line {
        Line::Says(says) => says.to_string(),
        Line::Note(says) => (*says).to_owned(),
        Line::Message(words) | Line::Code(words) | Line::Change(words) | Line::Small(words) | Line::Open(words) => {
            words.clone()
        }
    };
    let outdated = stage.part.outdated.get(&first(stage)).cloned().unwrap_or_default();
    let evidence = Evidence::new(approval, approval.fits(), &outdated);
    evidence.lines().flat_map(|line| words(line).lines().map(str::to_owned).collect::<Vec<_>>()).collect()
}

fn change_approval(stage: &mut Window, change: impl Fn(&mut Approval)) {
    let mut request = stage.store.requests()[0].clone();
    let Ask::Approval(approval) = &mut request.ask else { panic!("an approval") };
    change(approval);
    stage.hear(Update::Asked(request));
    poll(stage, &mut Tx::default());
}

/// An approval of a patch, as OpenCode asks for it. Each part has the path, the change that is shown and the agent's lines.
fn patched(parts: &[(&str, &str, &str)], end: &str) -> Window {
    approval_as(Look::dark(), |approval| {
        let changes = parts.iter().map(|(path, lines, _)| {
            let count = |sign: char| lines.lines().filter(|line| line.starts_with(sign)).count() as u32;
            let patch =
                Some(format!("Index: /w/{path}\n=====\n--- /w/{path}\n+++ /w/{path}\n@@ -1,9 +1,9 @@\n{lines}"));
            Change { path: (*path).into(), change: ChangeKind::Modified, added: count('+'), removed: count('-'), patch }
        });
        let written: String =
            parts.iter().map(|(path, _, lines)| format!("*** Update File: {path}\n@@\n{lines}")).collect();
        let input = json!({"patchText": format!("*** Begin Patch\n{written}{end}")});
        approval.action = "edit".into();
        let changes = changes.collect();
        approval.step = Some(Box::new(Step { tool: "patch".into(), input, changes, ..Step::default() }));
    })
}

#[test]
fn indentation_that_the_harness_leaves_out_stands_there() {
    const END: &str = "*** End Patch";
    let shown = " if lamp:\n-    off()\n+    on()\n";
    let deep = "     if lamp:\n-        off()\n+        on()\n";
    let words = |parts: &[(&str, &str, &str)], end: &str| judged_by(&patched(parts, end)).join("\n");
    let left_out = words(&[("a.py", shown, deep)], END);
    let at = |wanted: &str| left_out.lines().position(|line| line == wanted).unwrap_or_else(|| panic!("{left_out}"));
    let says = at("Some of the indentation is missing here. The agent's own patch is below.");
    assert!(says < at("+    on()") && at("+    on()") < at("+        on()"), "{left_out}");
    // The same line without it, in another file or in this one, hides nothing.
    let other = ("b.py", "+    on()\n", "+    on()\n");
    let twice = format!("{deep}@@\n-    on()\n+    on()\n");
    for parts in [[("a.py", shown, deep), other], [other, ("a.py", shown, &twice)]] {
        assert!(words(&parts, END).contains("ome of the indentation is missing"), "{parts:?}");
    }
    // OpenCode takes a line that starts with `+++` for the head of a file, and leaves it as it is.
    let headlike = words(&[("a.py", " if lamp:\n+++0\n+    on()\n", "     if lamp:\n+++0\n+        on()\n")], END);
    assert!(headlike.contains("ome of the indentation is missing"), "{headlike}");
    // It leaves it only where the agent wrote it without indentation. Otherwise it is a line like any other.
    let deep = "-        i++;\n+        ++i;\n";
    let counted = words(&[("a.c", "-i++;\n+++i;\n", deep)], END);
    assert!(counted.contains("ome of the indentation is missing"), "{counted}");
    // It can have been either of the two, so it's said.
    let either = words(&[("a.c", "-i++;\n+++i;\n", &format!("{deep}+++i;\n"))], END);
    assert!(either.contains("ome of the indentation is missing"), "{either}");
    // And it proves nothing against what another line shows.
    let shown = " if lamp:\n+++i\n+    on()\n";
    let beside = words(&[("a.py", shown, "     if lamp:\n+++i\n+  ++i\n+        on()\n")], END);
    assert!(beside.contains("ome of the indentation is missing"), "{beside}");
    let flat = words(&[("a.c", "-i++;\n+++i;\n", "-i++;\n+++i;\n")], END);
    assert!(!flat.contains("indentation"), "{flat}");
    // A line that isn't in the patch at all: nobody can tell.
    let unknown = words(&[("a.py", "+    on()\n", "+off()\n")], END);
    assert!(unknown.contains("ome of the indentation may be missing"), "{unknown}");
    let whole = words(&[("a.py", shown, shown), other], END);
    assert!(!whole.contains("indentation"), "{whole}");
    // Of a very long patch only the beginning comes here. What is there can be compared, and the last part can't.
    let mut stage = patched(&[("a.py", shown, shown), ("b.py", "+    on()\n+    off()\n", "+    on()\n")], "");
    change_approval(&mut stage, |approval| approval.input_cut = true);
    let begun = judged_by(&stage).join("\n");
    assert!(
        begun.contains("ome of the indentation may be missing")
            && begun.contains("The beginning of the agent's own patch"),
        "{begun}"
    );
    // What there is of the last part proves nothing: the same line can follow without the indentation.
    let mut stage = patched(&[("a.py", "+    on()\n", "+        on()\n")], "");
    change_approval(&mut stage, |approval| approval.input_cut = true);
    let begun = judged_by(&stage).join("\n");
    assert!(begun.contains("ome of the indentation may be missing"), "{begun}");
}

/// OpenCode calls a file new also when it is there, and names one that a patch changes by its full path.
#[test]
fn a_file_that_is_there_is_not_called_new() {
    let words = |replaces: Vec<String>| {
        judged_by(&approval_as(Look::dark(), |approval| {
            let patch = "Index: /w/keep.txt\n===\n--- /w/keep.txt\n+++ /w/keep.txt\n@@ -0,0 +1,1 @@\n+new\n";
            let change = Change { change: ChangeKind::Added, removed: 0, ..change("keep.txt", patch) };
            approval.replaces = replaces.clone();
            approval.step = Some(Box::new(Step { tool: "patch".into(), changes: vec![change], ..Step::default() }));
        }))
    };
    let there = words(vec!["keep.txt".into()]);
    assert_eq!(there[..2], ["keep.txt is there already. Allowing replaces it.", "Replaces: keep.txt (+1 -0)"]);
    assert_eq!(words(Vec::new())[..2], ["New file: keep.txt (+1 -0)", "@@ -0,0 +1,1 @@"]);
}

#[test]
fn blanks_that_change_are_counted() {
    let shown = |lines: &str| {
        let patch = format!("--- a\n+++ a\n@@ -1,1 +1,1 @@\n{lines}");
        let words = judged_by(&changed_by_patch(change("a", &patch), ""));
        words.into_iter().filter(|line| line.starts_with(['+', '-']) && !line.contains(" a")).collect::<Vec<_>>()
    };
    // Beside another change, too.
    assert_eq!(shown("-\tx = 1\n-y\n+    x = 1\n+z\n"), ["-⟨1 tab⟩x = 1", "-y", "+⟨4 spaces⟩x = 1", "+z"]);
    assert_eq!(shown("-x  =1\n+x =1\n"), ["-x⟨2 spaces⟩=1", "+x =1"]);
    // Nothing is odd about indentation that goes on, or about a line that only moves.
    assert_eq!(shown("-    x\n+    y\n"), ["-    x", "+    y"]);
    assert_eq!(shown("-    x\n+y\n+    x\n"), ["-    x", "+y", "+    x"]);
}

/// Two files are there only in part, and one is whole.
#[test]
fn where_a_change_breaks_off_is_said_at_that_place() {
    let mut stage = patched(&[("a.md", "+1\n+2\n", ""), ("b.md", "+3\n", ""), ("c.md", "+4\n", "")], "");
    let mut request = stage.store.requests()[0].clone();
    let Ask::Approval(approval) = &mut request.ask else { panic!("an approval") };
    approval.cut = vec!["a.md".into(), "c.md".into(), "b.md".into()];
    let step = approval.step.as_mut().unwrap();
    (step.changes[0].added, step.changes[2].added) = (9000, 9000);
    step.input = json!({});
    stage.hear(Update::Asked(request));
    let words = judged_by(&stage).join("\n");
    let at =
        |wanted: &str| words.lines().position(|line| line == wanted).unwrap_or_else(|| panic!("{wanted}: {words}"));
    let breaks = |path: &str| at(&format!("The rest of the change to {path} isn't shown."));
    assert!(at("+2") < breaks("a.md") && breaks("a.md") < at("Changes: b.md (+1 -0)"), "{words}");
    assert!(at("+4") < breaks("c.md") && !words.contains("the change to b.md"), "{words}");
}

/// Rune shortens long lines in some places, and what doesn't wrap goes out of sight on the right.
#[test]
fn a_long_line_wraps_to_its_end() {
    for command in
        ["abcdefghi ".repeat(700), "abcdefghij".repeat(700), format!("echo new{};rm -rf docs", " ".repeat(200))]
    {
        let stage = approval_as(Look::dark(), |approval| {
            shell(approval, json!({"command": command}));
            approval.resources = vec![command.clone()];
        });
        let drawn = drawn(stage);
        let all = drawn.elements();
        let text = all.iter().find(|one| one.text.as_deref() == Some(&*command)).expect("it is there");
        let [_, _, wide, high] = text.rect;
        // A letter of this font is as wide as every other one.
        let lines = if command.starts_with("echo") { 2.0 } else { (7000.0 * 7.8 / wide).floor() };
        assert!(wide <= SIZE.0 && high >= lines * text::CODE.line_px(), "{high} high for {lines} lines");
    }
}

/// Many large files in one approval.
fn many(look: Look) -> Window {
    approval_as(look, |approval| {
        let change = |file: usize| {
            let lines: String = (0..2000).map(|line| format!("+{line} of file {file}\n")).collect();
            let (path, patch) = (format!("docs/{file}.md"), Some(lines));
            Change { path, change: ChangeKind::Added, added: 2000, removed: 0, patch }
        };
        approval.action = "edit".into();
        let changes = (0..40).map(change).collect();
        approval.step = Some(Box::new(Step { tool: "edit".into(), changes, ..Step::default() }));
    })
}

#[test]
fn of_very_much_only_what_is_near_is_drawn_and_all_can_be_scrolled_to() {
    let mut drawn = in_front(many(Look::dark()), SIZE, draw);
    let lines =
        |drawn: &mut Runtime<Window>| host::words(drawn).lines().filter(|line| line.contains(" of file ")).count();
    let request = first(&drawn.state);
    let words = host::words(&mut drawn);
    assert!(
        words.contains("New file: docs/0.md (+2000 -0)") && words.contains("More below, scroll to read it"),
        "{words}"
    );
    // 40 heads, and 40 times 2,000 lines.
    assert!(words.contains("80040 lines in all"), "{words}");
    assert!(lines(&mut drawn) < 1000, "{} of 80,000 lines are drawn", lines(&mut drawn));
    let area = format!("commands-{request}");
    let buttons = drawn.find(&format!("once-{request}"));
    let (x, y) = drawn.find(&area).unwrap();
    // Heights that aren't known are guessed, so the end moves while it comes nearer.
    for _ in 0..20 {
        drawn.wheel(x, y, -1e6);
        drawn.frame(FRAME);
    }
    let words = host::words(&mut drawn);
    assert!(words.contains("1999 of file 39") && words.contains("The end · 80040 lines in all"), "{words}");
    assert!(lines(&mut drawn) < 1000, "{} of 80,000 lines are drawn", lines(&mut drawn));
    assert_eq!(drawn.find(&format!("once-{request}")), buttons, "no button moved");
}

/// Cut into pieces, it is the same text.
#[test]
fn nothing_is_lost_between_two_pieces() {
    use crate::approval::{Evidence, Line};
    for lines in [201, 250, 251, 1000] {
        let text: String = (0..lines).map(|line| format!("+{line}\n")).collect();
        let text = format!("{text}\n\nend");
        let long = approval_as(Look::dark(), |approval| shell(approval, json!({"command": text})));
        let Ask::Approval(approval) = &long.store.requests()[0].ask else { panic!("an approval") };
        let shown = Evidence::new(approval, types::Fits::Yes, &Outdated::default());
        let pieces: Vec<&str> =
            shown.lines().filter(|line| matches!(line, Line::Code(_))).filter_map(Line::told).collect();
        assert!(pieces.len() > 4 && pieces.iter().all(|piece| piece.split('\n').count() <= 50), "{}", pieces.len());
        assert_eq!(pieces.join("\n"), text);
    }
}

/// The harness can name something that isn't a file with a change, such as the text that a tool was given.
#[test]
fn whatever_is_only_partly_there_is_named() {
    let mut drawn = drawn(approval_as(Look::dark(), |approval| approval.cut = vec!["lamp\u{202e}s".into()]));
    let words = host::words(&mut drawn);
    assert!(words.contains("Only the beginning of what is written to lamp"), "{words}");
    assert!(!words.contains('\u{202e}'), "nothing hidden: {words}");
}

/// What the agent wrote can come here without its end. That matters only when no change says the same.
#[test]
fn what_is_missing_of_the_agents_words_is_told_when_nothing_else_says_it() {
    let says = "Only the beginning of the request is shown here.";
    let mut stage = file(Look::dark());
    change_approval(&mut stage, |approval| approval.input_cut = true);
    let words = host::words(&mut drawn(stage));
    assert!(!words.contains(says) && !words.contains("this one time"), "{words}");
    let mut stage = file(Look::dark());
    change_approval(&mut stage, |approval| {
        approval.input_cut = true;
        approval.step.as_mut().unwrap().changes.clear();
    });
    let mut drawn = drawn(stage);
    let words = host::words(&mut drawn);
    let request = first(&drawn.state);
    assert!(words.contains(says) && words.lines().any(|line| line == "Allow all, also what isn't shown"), "{words}");
    assert!(drawn.find(&format!("always-{request}")).is_none());
}

/// "Always" would also allow another change that waits, whose file was changed by hand.
#[test]
fn when_always_is_refused_the_window_says_why_and_once_still_works() {
    let mut drawn = drawn(file(Look::dark()));
    let request = first(&drawn.state);
    go_to_always(&mut drawn);
    host::click(&mut drawn, &format!("always-{request}"));
    let ticket = *drawn.state.part.sent.keys().next().expect("an answer is on its way");
    let refused = Update::Refused { ticket, why: Refusal::Changed("Allow this one once.".into()) };
    drawn.update(|s, tx| {
        for update in [Update::Answering { request: request.clone(), sent: false }, refused.clone()] {
            assert!(!crate::shows_itself(s, &update));
            s.hear(update.clone());
            crate::hear(s, &update, tx);
        }
    });
    show(&mut drawn);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("back-{request}"));
    show(&mut drawn);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("once-{request}"));
    assert_eq!(answered(&drawn), [(request.clone(), Answer::Always), (request, Answer::Once)]);
}

/// The files are the same as before, but not what is in them, and the harness counts that as told.
#[test]
fn a_file_that_changes_once_more_is_told_once_more() {
    let mut drawn = in_front(outdated(Look::dark()), (760.0, 700.0), draw);
    let request = first(&drawn.state);
    let once = format!("once-{request}");
    host::click(&mut drawn, &once);
    assert_eq!(answered(&drawn), [(request, Answer::Anyway)]);
    drawn.update(|s, _| refuse(s, &["docs/guide.md"]));
    drawn.state.part.shown_for(Duration::ZERO);
    drawn.frame(FRAME);
    let words = host::words(&mut drawn);
    assert!(words.contains("docs/guide.md was changed once more, so again nothing was done."), "{words}");
    host::click(&mut drawn, &once);
    assert_eq!(answered(&drawn).len(), 1, "this click was meant for what stood there before");
    drawn.state.part.pass(TOO_SOON);
    host::click(&mut drawn, &once);
    assert_eq!(answered(&drawn).len(), 2);
}

/// The same without a frame that a test asks for: the card itself has to notice.
#[test]
fn a_second_refusal_starts_the_time_for_reading_anew() {
    let mut stage = outdated(Look::dark());
    let request = first(&stage);
    let session = LIGHTHOUSE_COORDINATOR;
    assert!(stage.part.settled_in(session));
    let ticket = Ticket(7);
    stage.part.sent.insert(ticket, Sent { request, typed: None, failed: true });
    let files = vec!["docs/guide.md".to_owned()];
    let why = Refusal::Outdated { why: "It was changed.".into(), files };
    crate::hear(&mut stage, &Update::Refused { ticket, why }, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    assert!(!stage.part.settled_in(session));
}

/// Outside of the project nobody can look, and OpenCode calls a file new also when it is there.
#[test]
fn a_file_that_may_be_there_is_not_called_new() {
    let path = "/etc/lamps";
    let told = |change_kind: ChangeKind, moves: Vec<types::Moved>| {
        judged_by(&approval_as(Look::dark(), |approval| {
            let patch = "--- /etc/lamps\n+++ /etc/lamps\n@@ -0,0 +1,1 @@\n+new\n";
            let change = Change { change: change_kind, removed: 0, ..change(path, patch) };
            approval.uncompared = vec![path.into()];
            approval.moves = moves.clone();
            approval.step = Some(Box::new(Step { tool: "patch".into(), changes: vec![change], ..Step::default() }));
        }))
        .join("\n")
    };
    let says = "It isn't known whether /etc/lamps is there already. If it is, allowing replaces it.";
    let added = told(ChangeKind::Added, Vec::new());
    assert!(added.contains(says) && added.contains("Writes: /etc/lamps") && !added.contains("New file"), "{added}");
    let moved = told(ChangeKind::Modified, vec![types::Moved { from: "lamps".into(), to: path.into() }]);
    assert!(moved.contains(says) && moved.contains("lamps is moved to /etc/lamps."), "{moved}");
    assert!(!told(ChangeKind::Modified, Vec::new()).contains(says));
}

/// The phone enlarges all of a view, so a card on a screen of 320 with letters 1.6 times as large has only 200 to stand in.
#[test]
fn nothing_runs_out_of_a_card_on_a_phone_with_large_letters() {
    let outdated_and_cut = |look| {
        let mut stage = cut(look);
        refuse(&mut stage, &["docs/rooms.md"]);
        stage
    };
    let stages: [(&str, &dyn Fn(Look) -> Window); 18] = [
        ("approval", &approval),
        ("long", &long),
        ("missing", &missing),
        ("elsewhere", &elsewhere),
        ("changed", &changed),
        ("unsure", &unsure),
        ("anew", &anew),
        ("file", &file),
        ("cut", &cut),
        ("moved", &moved),
        ("outdated", &outdated),
        ("outdated and cut", &outdated_and_cut),
        ("automation", &automation),
        ("one answer", &one_answer),
        ("several answers", &several_answers),
        ("two", &two),
        ("used up", &used_up),
        ("used up, each", &used_up_each),
    ];
    let mut out = std::collections::BTreeSet::new();
    for (name, stage) in stages {
        for (width, height) in [320.0, 375.0, 430.0].into_iter().flat_map(|wide| [(wide, 667.0), (wide, 1400.0)]) {
            for scale in [1.0, 1.6] {
                let (wide, high) = (width / scale, height / scale);
                let drawn = in_window(stage(Look::dark().for_touch()), (wide, high));
                let elements = drawn.elements();
                let of_card = |path: &str| path.contains("waits-in-");
                let edge = wide - look::space::S;
                for one in elements.iter().filter(|one| of_card(&one.path)) {
                    let [x, _, w, h] = one.rect;
                    // A text on one line can be wider than the place that it has.
                    let w = one.text_size.filter(|_| !one.truncate).map_or(w, |[text, _]| w.max(text));
                    let inner = if one.text.is_some() || one.role == "button" { look::space::M } else { 0.0 };
                    let to = if one.path.contains("request-") { edge - inner } else { wide };
                    let what = one.text.clone().or(one.label.clone()).or(one.key.clone());
                    // Whose choice it is, and which tool it is about.
                    if one.text_cut && !what.as_deref().is_some_and(|what| what.starts_with("Next")) {
                        out.insert(format!("{name} at {width}, {scale}: {what:?} is cut"));
                    }
                    if x < -0.5 || x + w > to + 0.5 {
                        out.insert(format!("{name} at {width}, {scale}: {what:?} ends at {} of {to}", x + w));
                    }
                    let around = one.path.rsplit_once('/').map(|(path, _)| path);
                    let around = elements.iter().find(|other| Some(&*other.path) == around);
                    if let Some(around) = around.filter(|around| around.role == "button") {
                        let [_, y, _, room] = around.rect;
                        if one.rect[1] < y - 0.5 || one.rect[1] + h > y + room + 0.5 {
                            out.insert(format!("{name} at {width}, {scale}: {what:?} is higher than its button"));
                        }
                    }
                }
            }
        }
    }
    assert!(out.is_empty(), "{out:#?}");
}

/// What scrolls gives way before the line that says who wants to use what.
#[test]
fn the_name_of_the_tool_is_in_sight_on_a_phone_with_large_letters() {
    let drawn = in_window(long(Look::dark().for_touch()), (375.0 / 1.6, 900.0 / 1.6));
    let all = drawn.elements();
    let tool = all.iter().find(|one| one.text.as_deref() == Some("wants to run a command")).expect("it is named");
    // The letters end above the last points of their line, which are empty.
    let empty = (tool.rect[3] - look::text::NAME.size) / 3.0;
    assert!(tool.visible[3] >= tool.rect[3] - empty, "{:?} of {:?}", tool.visible, tool.rect);
}

/// The harness names all files that aren't as they were, and not which of them changed since the last answer.
#[test]
fn no_file_is_said_to_have_changed_once_more_when_nobody_knows() {
    let mut stage = outdated(Look::dark());
    refuse(&mut stage, &["docs/guide.md", "docs/map.md"]);
    let words = judged_by(&stage).join("\n");
    assert!(words.contains("The files changed once more, so again nothing was done."), "{words}");
    for path in ["docs/guide.md", "docs/map.md"] {
        let says = format!("{path} was changed after the agent asked. Allowing undoes that change.");
        assert!(words.contains(&says) && !words.contains(&format!("{path} was changed once more")), "{words}");
    }
    // One of the two is as it was again. The other one didn't have to change for that.
    refuse(&mut stage, &["docs/map.md"]);
    let words = judged_by(&stage).join("\n");
    assert!(!words.contains("docs/map.md was changed once more"), "{words}");
}

#[test]
fn what_would_be_replaced_is_said_before_what_isnt_known_about_it() {
    let words = judged_by(&approval_as(Look::dark(), |approval| {
        approval.uncompared = vec!["/etc/lamps".into()];
        approval.replaces = vec!["/etc/lamps".into()];
    }));
    let at = |wanted: &str| words.iter().position(|line| line == wanted).unwrap_or_else(|| panic!("{words:?}"));
    let replaces = at("/etc/lamps is there already. Allowing replaces it.");
    assert!(replaces < at("It isn't known whether /etc/lamps was changed after the agent asked."), "{words:?}");
}

/// What OpenCode does to the lines of a change before it shows them: `trimDiff` in its `tool/plugin/patch.ts`.
fn trimmed(lines: &[String]) -> Vec<String> {
    let takes = |line: &String| !line.starts_with("---") && !line.starts_with("+++");
    let blanks = |line: &String| line[1..].len() - line[1..].trim_start().len();
    let words = lines.iter().filter(|line| takes(line) && !line[1..].trim().is_empty());
    let shared = words.map(blanks).min().unwrap_or(0);
    let trim = |line: &String| match takes(line) {
        true => format!("{}{}", &line[..1], line[1..].get(shared..).unwrap_or_default()),
        false => line.clone(),
    };
    lines.iter().map(trim).collect()
}

/// Whatever a change looks like: when an added line has more in front of it than the card shows, the card says so.
#[test]
fn less_indentation_than_the_agent_wrote_is_always_said() {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    // xorshift64
    let mut below = |most: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % most) as usize
    };
    let (mut left_out, mut whole) = (0, 0);
    for _ in 0..5_000 {
        let (least, last) = (below(3) * 4, below(5));
        let line = |_| {
            let sign = ["+", "+", "-", " "][below(4)];
            let depth = if below(4) == 0 { 0 } else { least + below(3) * 2 };
            let words = ["on()", "off()", "++i;", "++0", "--i;", "+ 1", "- 1", "", " "][below(9)];
            format!("{sign}{}{words}", " ".repeat(depth))
        };
        let written: Vec<String> = (0..=last).map(line).collect();
        let shown = trimmed(&written);
        let hides = written.iter().zip(&shown).any(|(written, shown)| written.starts_with('+') && written != shown);
        let text = |lines: &[String]| lines.iter().map(|line| format!("{line}\n")).collect::<String>();
        let part = ("a.c", &*text(&shown), &*text(&written));
        let words = judged_by(&patched(&[part], "*** End Patch")).join("\n");
        let says = words.contains("ome of the indentation is missing");
        assert!(says || !hides, "{written:#?}\nis shown as {shown:#?}\nand the card says\n{words}");
        left_out += usize::from(hides);
        whole += usize::from(!says);
    }
    assert!(left_out > 500 && whole > 500, "{left_out} with less, {whole} where nothing was said");
}

/// Somebody may be writing to the conversation while a thread of it waits.
#[test]
fn what_a_thread_waits_for_leaves_the_text_box_alone() {
    let mut drawn = drawn(of_a_thread(Look::dark()));
    let place = |drawn: &Runtime<Window>| drawn.presented("text-box").expect("it is there").0;
    let line = format!("thread-waits-{LIGHTHOUSE_COORDINATOR}-{THREAD}");
    assert!(card(&drawn.state, LIGHTHOUSE_COORDINATOR, FOLDER).is_none(), "nothing takes the keyboard");
    assert!(drawn.find("once-per_thread").is_none());
    assert!(host::words(&mut drawn).contains("# measure-the-wind"));
    let before = place(&drawn);
    host::click(&mut drawn, &line);
    show(&mut drawn);
    assert_eq!(place(&drawn), before, "it stays where it is");
    // The click that opened it isn't one on what stands there now.
    host::click(&mut drawn, "once-per_thread");
    assert_eq!(answered(&drawn), []);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, "once-per_thread");
    assert_eq!(answered(&drawn), [("per_thread".into(), Answer::Once)]);
    drawn.update(|s, tx| {
        s.hear(Update::Answered("per_thread".into()));
        poll(s, tx);
    });
    drawn.frame(FRAME);
    assert!(drawn.find(&line).is_none() && drawn.state.part.opened.is_empty());
}

#[test]
fn a_thread_that_waits_can_be_folded_again_and_takes_no_place_of_the_conversations_own() {
    let mut stage = approval(Look::dark());
    let own = first(&stage);
    stage.hear(Update::Session(Box::new(thread())));
    stage.hear(Update::Asked(of_thread()));
    let mut drawn = drawn(ready(stage));
    let line = format!("thread-waits-{LIGHTHOUSE_COORDINATOR}-{THREAD}");
    for open in [true, false, true] {
        host::click(&mut drawn, &line);
        show(&mut drawn);
        assert_eq!(drawn.find("once-per_thread").is_some(), open);
        assert!(drawn.find(&format!("once-{own}")).is_some());
    }
    // Each answers its own.
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, "reject-per_thread");
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("once-{own}"));
    assert_eq!(answered(&drawn), [("per_thread".into(), Answer::Reject), (own, Answer::Once)]);
}
