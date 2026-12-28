use super::*;
use host::Done;
use look::size;
use rune::{Key, Runtime};
use serde_json::json;

const FRAME: f64 = 1.0 / 60.0;
const SIZE: (f32, f32) = (760.0, 700.0);

/// On screen for long enough to be read.
fn drawn(mut stage: Window) -> Runtime<Window> {
    stage.part.grow_old();
    let mut drawn = host::draw(stage, SIZE, draw);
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
    let mut stage = approval(Look::dark());
    let request = stage.store.requests()[0].id.clone();
    assert!(stage.part.shows(Some(request.clone())));
    assert!(!stage.part.shows(Some(request.clone())), "it stood there already");
    let mut drawn = host::draw(stage, (760.0, 280.0), draw);
    host::click(&mut drawn, &format!("once-{request}"));
    assert_eq!(drawn.state.done, []);
    drawn.state.part.grow_old();
    host::click(&mut drawn, &format!("once-{request}"));
    assert_eq!(drawn.state.done, [Done::Sent(Command::Answer { request, answer: Answer::Once })]);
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
    let wanted = ["ls docs", FOLDER, "this one time", "ls *", "For every agent in the project Lighthouse, from now on"];
    // The recording's project has its folder's name.
    for wanted in wanted {
        assert!(words.to_lowercase().contains(&wanted.to_lowercase()), "{wanted} isn't in:\n{words}");
    }
    let request = first(&drawn.state);
    host::click(&mut drawn, &format!("always-{request}"));
    assert_eq!(answered(&drawn), [(request, Answer::Always)]);
}

#[test]
fn what_is_always_allowed_is_not_offered_when_nobody_knows_what_it_covers() {
    let mut drawn = drawn(unknown(Look::dark()));
    let request = first(&drawn.state);
    assert!(drawn.find(&format!("always-{request}")).is_none());
    assert!(host::words(&mut drawn).contains("it isn't known what it would cover"));
    host::click(&mut drawn, &format!("reject-{request}"));
    assert_eq!(answered(&drawn), [(request, Answer::Reject)]);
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
    stage.part.grow_old();
    let once = format!("once-{}", first(&stage));
    let mut drawn = host::draw(stage, (320.0, 700.0), draw);
    assert!(host::words(&mut drawn).contains(&"the_harbor_server_".repeat(6)));
    let (x, y) = drawn.find(&once).unwrap();
    assert!(x < 320.0 && y < 700.0, "{x}, {y}");
}

#[test]
fn a_low_window_keeps_the_buttons_on_screen() {
    for make in [long, question, used_up] {
        let mut stage = make(Look::dark());
        stage.part.grow_old();
        let request = stage.store.requests().first().map(|request| request.id.clone());
        let key = request.map_or_else(
            || format!("go-on-{LIMIT}"),
            |id| match stage.store.requests()[0].ask {
                Ask::Approval(_) => format!("once-{id}"),
                Ask::Questions(_) => format!("dismiss-{id}"),
            },
        );
        let mut drawn = host::draw(stage, (760.0, 330.0), draw);
        drawn.frame(FRAME);
        let (_, y) = drawn.find(&key).unwrap();
        assert!(y + size::ROW / 2.0 <= 330.0, "{key} is at {y}");
        assert!(host::words(&mut drawn).contains("More below"));
    }
}

#[test]
fn no_button_stands_there_without_a_line_of_its_command() {
    for height in [200.0, 260.0, 300.0, 340.0] {
        for make in [approval, long] {
            let mut stage = make(Look::dark());
            stage.part.grow_old();
            let request = first(&stage);
            let mut drawn = host::draw(stage, (320.0, height), draw);
            drawn.frame(FRAME);
            let ([_, y, _, high], _) = drawn.presented(&format!("commands-{request}")).unwrap();
            assert!(y >= 0.0 && high >= 27.0, "{high} of the command in a window of {height}");
        }
    }
}

#[test]
fn a_request_is_answered_once_until_the_answer_fails() {
    let mut stage = approval(Look::dark());
    stage.part.grow_old();
    let request = first(&stage);
    let answer = |stage: &mut Window| give(stage, LIGHTHOUSE_COORDINATOR, &request, Answer::Once);
    let on_its_way = |sent| Update::Answering { request: request.clone(), sent };
    answer(&mut stage);
    stage.hear(on_its_way(true));
    answer(&mut stage);
    assert_eq!(stage.done.len(), 1);
    stage.hear(on_its_way(false));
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
    assert_eq!(drawn.find("once-per_thread"), Some((x, y)), "it is in the same place");
    click(&mut drawn);
    assert_eq!(answered(&drawn), [(request.clone(), Answer::Once)]);
    drawn.state.part.grow_old();
    click(&mut drawn);
    assert_eq!(answered(&drawn), [(request, Answer::Once), ("per_thread".into(), Answer::Once)]);
}

#[test]
fn a_thread_and_its_conversation_change_by_themselves() {
    let mut stage = two(Look::dark());
    stage.part.grow_old();
    let request = first(&stage);
    stage.hear(Update::Answered(request));
    poll(&mut stage, &mut Tx::default());
    assert!(!stage.part.settled_in(LIGHTHOUSE_COORDINATOR), "the thread's request just came to the front here");
    assert!(stage.part.settled_in(THREAD), "and stood there in the thread all the time");
}

#[test]
fn another_request_that_joins_moves_no_button() {
    let mut drawn = drawn(approval(Look::dark()));
    let request = first(&drawn.state);
    let places = |drawn: &mut Runtime<Window>| {
        ["reject", "always", "once"].map(|key| drawn.find(&format!("{key}-{request}")).unwrap())
    };
    let before = places(&mut drawn);
    drawn.update(|s, tx| {
        s.hear(Update::Session(Box::new(thread())));
        s.hear(Update::Asked(of_thread()));
        poll(s, tx);
    });
    for _ in 0..30 {
        drawn.frame(FRAME);
        assert_eq!(places(&mut drawn), before);
    }
    assert!(host::words(&mut drawn).contains("1 more"));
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
    for wanted in ["Claude Max: the limit “5 hours” is used up", "It renews", "3 threads stopped", "Costs money"] {
        assert!(words.contains(wanted), "{wanted} isn't in:\n{words}");
    }
    assert!(!words.contains("Go on now with Large\nGo on now with Large"));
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
fn each_thread_can_go_on_in_its_own_way() {
    let mut drawn = drawn(used_up_each(Look::dark()));
    let words = host::words(&mut drawn);
    assert!(words.contains("1 thread waits for the limit, 2 threads go on now. 1 thread costs money"), "{words}");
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
    for id in ["ses_maps", "ses_lamps", "ses_stairs"] {
        let mut session = stage.store.session(id).unwrap().clone();
        let Some(types::Halted { why: types::Halt::UsedUp(used_up), .. }) = &mut session.halted else { panic!() };
        used_up.renews = None;
        stage.hear(Update::Session(Box::new(session)));
    }
    let mut drawn = drawn(ready(stage));
    assert!(host::words(&mut drawn).contains("Choose how they go on"));
    host::click(&mut drawn, &format!("go-on-{LIMIT}"));
    assert_eq!(went_on(&drawn), []);
}

#[test]
fn a_banked_reset_is_mentioned() {
    let mut stage = used_up(Look::dark());
    let until = stage.now + 1_000_000_000;
    stage.settings.resets.insert("claude".into(), vec![types::BankedReset { until }]);
    assert!(host::words(&mut drawn(stage)).contains("You have a banked reset"));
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
        stage.part.grow_old();
        let mut drawn = host::draw(stage, (760.0, 300.0), draw_quiet);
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
        drawn.state.part.grow_old();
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
    stage.part.grow_old();
    let request = first(&stage);
    let mut drawn = host::draw(stage, SIZE, draw);
    drawn.update(|_, tx| tx.focus(format!("request-{request}"), false));
    drawn.frame(FRAME);
    for key in [Key::Text(" ".into()), Key::Text("a".into()), Key::Enter] {
        drawn.key(press(key));
        drawn.frame(FRAME);
    }
    assert_eq!(answered(&drawn), []);
}
