use std::path::Path;
use std::time::{Duration, Instant};

use opencode::testing::{Asked, approval, session};
use rune::{AppSpec, Env, Key, Runtime};
use serde_json::json;
use types::ModelChoice;
use types::agents::PermissionMode;

use super::*;
use crate::kept::Kept;
use crate::launch::{Conversation, Launch};

const HERE: &str = "ses_here";
const THERE: &str = "ses_there";

/// A program in the place of the real one. It writes down what it is asked, opens the microphone when it has to listen, and
/// ends when it is asked to be quiet. `more` is what else it does, in the shell's words, with `$line` as what it was asked.
fn program(more: &str) -> PathBuf {
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("voice");
    let there = json!({"installed": true, "missing": 0, "licenses": []});
    let voice = json!({"id": "phonon", "name": "Phonon", "language": "en", "files": there, "chosen": true,
        "graphics": false, "added": false, "measured": null, "keeps_up": null});
    let choices = json!({"voices": {}, "language": null, "patience": "normal", "hold": true});
    let setup = json!({"tell": "setup", "choices": choices, "listening": there, "voices": [voice]});
    let script = format!(
        r#"#!/bin/sh
echo '{setup}'
while read -r line; do
  printf '%s\n' "$line" >> "$0.asked"
  case "$line" in
    *'"listen"'*) echo '{{"tell":"microphone","open":true}}'; echo '{{"tell":"state","state":"listening"}}' ;;
    *'"stop"'*) echo '{{"tell":"state","state":"off"}}'; echo '{{"tell":"microphone","open":false}}' ;;
    {more}
  esac
done
"#
    );
    // Another program writes the file that is run. While this one had it open for writing, a test beside this one that
    // starts something would hand that on, and the system runs no file that is being written.
    let source = folder.join("script");
    std::fs::write(&source, script).unwrap();
    assert!(
        std::process::Command::new("install").args(["-m", "755"]).args([&source, &file]).status().unwrap().success()
    );
    file
}

fn asked(program: &Path) -> String {
    std::fs::read_to_string(program.with_extension("asked")).unwrap_or_default()
}

/// The whole window on a conversation, beside another one, as `main` puts it together.
fn window(program: PathBuf) -> (Runtime<App>, Asked) {
    let (agents, commands) = opencode::testing::opencode();
    let mut app = App::new(Launch {
        agents,
        tracker: Box::new(::tracker::Nowhere::default()),
        directory: "/work".into(),
        conversation: Conversation::Open(HERE.into()),
        start: false,
        kept: Kept::read(crate::kept::tests::nowhere()).unwrap(),
    });
    app.attach(std::sync::Arc::new(|| {}));
    app.voice.instead = Some(program);
    [HERE, THERE].into_iter().for_each(|id| app.agents.hear_info(session(id, None, "/work", 1)));
    let size = (1200.0, 800.0);
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        on_key: Some(App::key),
        ..AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
    };
    let mut drawn = spec.with_state(app).on_key_up_capture(key_up).headless_runtime(size, Env::new(true, 1.0));
    drawn.window_focus(true);
    drawn.state.focused = true;
    frame(&mut drawn);
    (drawn, commands)
}

fn frame(drawn: &mut Runtime<App>) {
    for _ in 0..3 {
        let now = drawn.state.clock + 0.1;
        drawn.update(|s, tx| {
            s.poll(now, tx);
        });
        drawn.frame(0.1);
    }
}

/// The program is another one, so what it does takes a moment.
fn until(drawn: &mut Runtime<App>, what: &str, is: impl Fn(&Runtime<App>) -> bool) {
    let start = Instant::now();
    while !is(drawn) {
        assert!(start.elapsed() < Duration::from_secs(20), "never: {what}. It says: {:?}", drawn.state.problem);
        std::thread::sleep(Duration::from_millis(5));
        frame(drawn);
    }
}

fn click(drawn: &mut Runtime<App>, key: &str) {
    host::click(drawn, key);
    frame(drawn);
}

fn press(drawn: &mut Runtime<App>, key: Key) {
    drawn.key(KeyEvent { key, mods: rune::Mods::default() });
    frame(drawn);
}

fn talk(drawn: &mut Runtime<App>) {
    click(drawn, &format!("talk-{HERE}"));
    until(drawn, "the microphone is on", |drawn| drawn.state.voice.state.microphone_is_on());
}

#[test]
fn without_the_program_the_window_says_what_is_missing_and_works_as_before() {
    let (mut drawn, _) = window(PathBuf::new());
    drawn.state.voice.instead = None;
    press(&mut drawn, Key::Text("Hel".into()));
    click(&mut drawn, &format!("talk-{HERE}"));
    let problem = drawn.state.problem.clone().expect("it is said");
    assert!(problem.contains(PROGRAM) && problem.contains("Everything else works"), "{problem}");
    // What is said to nobody doesn't look for the program again and again.
    drawn.state.problem = None;
    drawn.state.ask_voice(Ask::Idle);
    assert_eq!(drawn.state.problem, None);
    click(&mut drawn, &format!("voice-off-{HERE}"));
    press(&mut drawn, Key::Text("lo".into()));
    assert_eq!(drawn.state.writing().edit.text, "Hello");
}

#[test]
fn what_is_said_goes_out_with_what_was_picked_and_the_text_box_comes_back_with_its_words() {
    let program = program("");
    let (mut drawn, commands) = window(program.clone());
    press(&mut drawn, Key::Text("Half a word".into()));
    assert_eq!(asked(&program), "", "it isn't started before it is needed");
    let model = ModelChoice { provider: "standin".into(), id: "other".into(), effort: None };
    let mode = PermissionMode::AskFirst;
    drawn.state.writing_mut().pick =
        text_box::Picked { model: Some(model.clone()), permissions: Some(mode), agent: None };
    talk(&mut drawn);
    assert!(drawn.find("prompt").is_none() && drawn.find(&format!("voice-{HERE}")).is_some());
    commands.take(&drawn.state.agents);
    let to = asked(&program).lines().find_map(|line| {
        let line: serde_json::Value = serde_json::from_str(line).unwrap();
        line["to"].as_str().map(str::to_owned)
    });
    let prompt = drawn.state.message(HERE, "Run the tests.".into());
    assert_eq!((prompt.model, prompt.permissions), (Some(model), Some(mode)));
    let tell = Tell::Turn { to: to.unwrap(), text: "Run the tests.".into(), heard: None, check: false, follows: false };
    drawn.update(move |s, tx| voice_view::hear_voice(s, tell.clone(), tx));
    frame(&mut drawn);
    let sent = commands.take(&drawn.state.agents);
    assert!(sent.contains(&format!("send {HERE}")), "{sent:?}, {:?}", drawn.state.problem);
    // The agent works now, and what was picked can only count from its next turn. What is said still goes out at once.
    let prompt = drawn.state.message(HERE, "And again.".into());
    assert_eq!((prompt.model, prompt.permissions), (None, None));
    click(&mut drawn, &format!("voice-off-{HERE}"));
    until(&mut drawn, "it is off", |drawn| !drawn.state.voice.state.microphone_is_on());
    press(&mut drawn, Key::Text(".".into()));
    assert_eq!(drawn.state.writing().edit.text, "Half a word.");
}

#[test]
fn only_one_of_voice_and_dictation_listens() {
    let (mut drawn, _) = window(program(""));
    press(&mut drawn, Key::Text("Before".into()));
    click(&mut drawn, &format!("dictate-{HERE}"));
    drawn.update(|s, _| {
        // Without Hex it may have ended already.
        if !dictation::goes_on(s) {
            dictation::toggle(s, HERE);
        }
        assert!(dictation::goes_on(s));
        s.ask_voice(Ask::Listen { to: format!("1 {HERE}"), pressed: true });
        assert!(!dictation::goes_on(s), "voice took the microphone");
    });
    talk(&mut drawn);
    drawn.update(|s, tx| s.open(THERE, tx));
    frame(&mut drawn);
    click(&mut drawn, &format!("dictate-{THERE}"));
    assert!(!dictation::goes_on(&drawn.state), "voice has the microphone");
    let words = host::words(&mut drawn);
    assert!(words.contains("Voice is on in") && words.contains("to dictate"), "{words}");
}

#[test]
fn the_microphone_shows_wherever_the_bar_is_not() {
    let (mut drawn, _) = window(program(""));
    talk(&mut drawn);
    assert!(drawn.find("voice-sign").is_none(), "the bar says it");
    drawn.update(|s, tx| s.open(THERE, tx));
    frame(&mut drawn);
    assert!(drawn.find("voice-sign").is_some());
    for page in [Page::Start, Page::Setup] {
        drawn.state.page = page;
        frame(&mut drawn);
        assert!(drawn.find("voice-sign").is_some(), "{page:?}");
    }
    click(&mut drawn, "voice-sign-off");
    until(&mut drawn, "it is off", |drawn| !drawn.state.voice.state.microphone_is_on());
    assert!(drawn.find("voice-line").is_none());
}

#[test]
fn a_held_key_is_let_go_when_the_window_loses_the_focus() {
    let program = program("");
    let (mut drawn, _) = window(program.clone());
    talk(&mut drawn);
    let held = |down: bool| {
        let program = program.clone();
        move |_: &Runtime<App>| {
            let last = asked(&program).lines().rfind(|line| line.contains("hold")).map(str::to_owned);
            last.is_some_and(|line| line.contains(&format!("\"down\":{down}")))
        }
    };
    let f9 = || KeyEvent { key: voice_view::HOLD, mods: rune::Mods::default() };
    // Also from another page.
    drawn.state.page = Page::Start;
    press(&mut drawn, voice_view::HOLD);
    until(&mut drawn, "it is held", held(true));
    drawn.key_up(f9());
    until(&mut drawn, "it was let go", held(false));
    press(&mut drawn, voice_view::HOLD);
    until(&mut drawn, "it is held again", held(true));
    drawn.update(|s, _| s.looks(false));
    until(&mut drawn, "it counts as let go", held(false));
}

#[test]
fn what_waits_stands_above_the_bar_and_the_microphone_can_still_be_closed() {
    let (mut drawn, _) = window(program(""));
    talk(&mut drawn);
    drawn.state.agents.hear_event("permission.asked", &approval(HERE));
    frame(&mut drawn);
    let (_, card) = drawn.find(&format!("request-per_{HERE}")).expect("the card is there");
    let (_, bar) = drawn.find(&format!("voice-{HERE}")).expect("and the bar");
    assert!(card < bar);
    click(&mut drawn, &format!("voice-off-{HERE}"));
    until(&mut drawn, "it is off", |drawn| !drawn.state.voice.state.microphone_is_on());
    assert!(drawn.find("prompt").is_none(), "the request still stands in the text box's place");
    assert!(!drawn.state.writing().edit.focused);
}

#[test]
fn a_program_that_ends_by_itself_is_said_and_nothing_looks_as_if_it_listened() {
    let dies = r#"*'"quiet"'*) echo '{"tell":"problem","text":"The sound is gone."}'; exit 3 ;;"#;
    let (mut drawn, _) = window(program(dies));
    talk(&mut drawn);
    drawn.update(|s, _| s.ask_voice(Ask::Quiet));
    until(&mut drawn, "it is missed", |drawn| drawn.state.voice.program.is_none());
    let problem = drawn.state.problem.clone().unwrap();
    assert!(problem.contains("The sound is gone.") && problem.contains("exit status: 3"), "{problem}");
    assert!(!drawn.state.voice.state.microphone_is_on());
    // The next try starts it again.
    click(&mut drawn, &format!("voice-off-{HERE}"));
    talk(&mut drawn);
}

#[test]
fn the_settings_page_has_the_voices() {
    let (mut drawn, _) = window(program(""));
    drawn.update(|s, tx| s.go(host::Place::Settings, tx));
    frame(&mut drawn);
    drawn.update(|s, _| s.ask_voice(Ask::Stop));
    assert!(drawn.state.voice.program.is_none(), "looking at the page starts nothing");
    assert!(host::words(&mut drawn).contains("Show the voices"));
}
