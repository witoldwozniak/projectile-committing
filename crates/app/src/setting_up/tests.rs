use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{Env, Runtime};
use serde_json::json;

use super::*;

/// A program in the place of the real one, in the shell's words. `$home` is a folder of its own, where it writes down what it
/// was asked. It says that Git's name is missing until it was told one.
fn program(does: &str) -> (String, PathBuf) {
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let row = |state: &str| {
        let fields = json!([{"id": "name", "label": "Name", "value": ""}]);
        json!({"tell": "rows", "rows": [{"id": "git", "group": "start", "title": "Git", "why": "It is needed.",
            "state": state, "button": "Save", "fields": fields}]})
    };
    let script = format!(
        r#"home='{}'
pwd > "$home/where"
while read -r line; do
  printf '%s\n' "$line" >> "$home/asked"
  case "$line" in
    *'"check"'*) echo '{}' ;;
    *) {does}
       echo '{}'; echo '{{"tell":"ended","id":"git"}}' ;;
  esac
done
touch "$home/ended""#,
        folder.display(),
        row("missing"),
        row("there"),
    );
    (json!(["/bin/sh", "-c", script]).to_string(), folder)
}

fn asked_of(folder: &std::path::Path) -> String {
    std::fs::read_to_string(folder.join("asked")).unwrap_or_default()
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

thread_local! {
    static STARTED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The window without a team, as `team/start.ts` opens it.
fn alone(command: String) -> Runtime<Window> {
    let part = Part { instead: Some(command), ..Part::default() };
    let start = || STARTED.set(STARTED.get() + 1);
    let size = Small::new(SIZE, None, 1.0);
    let state = Window {
        look: Look::dark(),
        pages: look::Pages::default(),
        size,
        part,
        waker: Some(std::sync::Arc::new(|| {})),
        start,
        lines: None,
    };
    let mut drawn = window().with_state(state).headless_runtime(SIZE, Env::new(true, 1.0));
    drawn.update(|s, _| setup::check(s));
    drawn.frame(0.1);
    drawn
}

fn shows(drawn: &mut Runtime<Window>, words: &str) {
    until(words, || {
        drawn.update(|s, _| _ = hear(s, |s| &mut s.part));
        drawn.frame(0.1);
        host::words(drawn).contains(words)
    });
}

#[test]
fn only_this_argument_opens_the_window() {
    let args = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
    assert!(asked(&args(&["--setup"])));
    assert!(!asked(&[]) && !asked(&args(&["--new"])) && !asked(&args(&["--setup", "/work"])));
}

#[test]
fn what_is_missing_is_set_up_and_then_the_team_starts() {
    let (command, folder) = program("");
    let mut drawn = alone(command);
    shows(&mut drawn, "Missing");
    host::click(&mut drawn, "setup-start");
    assert_eq!(STARTED.get(), 0);
    host::click(&mut drawn, "setup-do-git");
    shows(&mut drawn, "Done");
    assert!(asked_of(&folder).contains(r#"{"ask":"do","id":"git","given":{"name":""}}"#));
    host::click(&mut drawn, "setup-start");
    assert_eq!(STARTED.get(), 1);
    // Not in the folder of a project, whose settings for Bun would count there.
    assert_eq!(std::fs::read_to_string(folder.join("where")).unwrap(), "/\n");
}

/// Closing the window never cuts a step off: it could be in the middle of an installation.
#[test]
fn a_step_goes_on_when_the_window_is_closed() {
    let (command, folder) = program(r#"touch "$home/began"; sleep 0.5; touch "$home/through""#);
    let mut drawn = alone(command);
    shows(&mut drawn, "Missing");
    host::click(&mut drawn, "setup-do-git");
    until("it began", || folder.join("began").exists());
    drop(drawn);
    assert!(!folder.join("through").exists());
    until("the step is through", || folder.join("through").exists());
    until("the program ends by itself", || folder.join("ended").exists());
}

/// It writes more than a pipe holds, and nobody reads it in the window any more.
#[test]
fn a_step_that_writes_much_goes_on_when_the_window_is_closed() {
    let many = r#"touch "$home/began"; until [ -e "$home/closed" ]; do sleep 0.01; done
       i=0; while [ $i -lt 20000 ]; do echo '{"tell":"wrote","id":"git","line":"Installing: lamp"}'; i=$((i+1)); done
       touch "$home/through""#;
    let (command, folder) = program(many);
    let mut drawn = alone(command);
    shows(&mut drawn, "Missing");
    host::click(&mut drawn, "setup-do-git");
    until("it began", || folder.join("began").exists());
    drop(drawn);
    std::fs::write(folder.join("closed"), "").unwrap();
    until("the step is through", || folder.join("through").exists());
    until("the program ends by itself", || folder.join("ended").exists());
}

#[test]
fn a_program_that_ends_is_said_and_started_again() {
    let (command, _) = program("exit 3");
    let mut drawn = alone(command);
    shows(&mut drawn, "Missing");
    host::click(&mut drawn, "setup-do-git");
    shows(&mut drawn, "has ended (exit status: 3)");
    host::click(&mut drawn, "setup-check");
    until("it says how things are", || {
        drawn.update(|s, _| _ = hear(s, |s| &mut s.part));
        drawn.frame(0.1);
        !host::words(&mut drawn).contains("has ended")
    });
    let mut none = alone(json!(["/nowhere/bun"]).to_string());
    shows(&mut none, "couldn't start (/nowhere/bun)");
}

/// What was typed could stand in a line that isn't understood.
#[test]
fn a_line_that_is_not_understood_is_never_repeated() {
    let (command, _) = program("echo 'my secret {'");
    let mut drawn = alone(command);
    shows(&mut drawn, "Missing");
    host::click(&mut drawn, "setup-do-git");
    shows(&mut drawn, "a line that isn't known");
    assert!(!host::words(&mut drawn).contains("secret"));
}

#[test]
fn the_page_of_the_window_has_the_program_only_while_it_is_open() {
    let (command, folder) = program("");
    let mut app = crate::app::tests::app();
    app.attach(std::sync::Arc::new(|| {}));
    app.setting_up.instead = Some(command);
    let tx = &mut Tx::default();
    app.go(Place::SetUp, tx);
    assert_eq!((app.page, app.place()), (Page::SetUp, Place::SetUp));
    until("it was asked", || asked_of(&folder).lines().count() == 1);
    // Back from a terminal, where they may have installed something.
    app.looks(false);
    app.looks(true);
    until("it looks again", || asked_of(&folder).lines().count() == 2);
    app.poll(0.0, tx);
    app.go(Place::Home, tx);
    app.poll(0.1, tx);
    until("nobody needs it any more", || folder.join("ended").exists());
    app.looks(true);
    assert_eq!(asked_of(&folder).lines().count(), 2);
}

#[test]
fn a_window_without_a_team_says_why_it_cannot_look() {
    let mut app = crate::app::tests::app();
    app.attach(std::sync::Arc::new(|| {}));
    app.go(Place::SetUp, &mut Tx::default());
    assert!(app.setting_up.program.is_none());
    let mut drawn = host::draw(app, (900.0, 700.0), crate::view::view);
    assert!(host::words(&mut drawn).contains("Open the app from its icon"));
}

#[test]
fn the_program_hears_where_the_server_is_over_its_input_alone() {
    let (command, folder) = program("tr '\\0' '\\n' < /proc/$$/cmdline > \"$home/called\"; env > \"$home/env\"");
    let mut drawn = alone(command.clone());
    until("the first question", || asked_of(&folder).contains("check"));
    assert!(!asked_of(&folder).contains("server"), "there is no team yet");
    drawn.update(|s, _| {
        s.part.program = None;
        let server = Ask::Server { url: "http://127.0.0.1:1".into(), password: Typed("lampoil".into()) };
        assert!(!format!("{server:?}").contains("lampoil"));
        let step = Ask::Do { id: "git".into(), given: Default::default(), shown: None };
        ask(s, |s| &mut s.part, s.waker.clone(), Some(server.clone()), &Ask::Check);
        ask(s, |s| &mut s.part, s.waker.clone(), Some(server), &step);
    });
    until("the step", || folder.join("env").exists() && asked_of(&folder).contains(r#""do""#));
    let asked = asked_of(&folder);
    // After what the window before asked.
    let lines: Vec<_> = asked.lines().skip_while(|line| !line.contains("server")).collect();
    assert_eq!(lines.len(), 3, "it is said once: {asked}");
    assert!(lines[0].contains(r#""server""#) && lines[0].contains("lampoil") && lines[1].contains("check"), "{asked}");
    for file in ["called", "env"] {
        assert!(!std::fs::read_to_string(folder.join(file)).unwrap().contains("lampoil"), "{file}");
    }
}

#[test]
fn a_row_opens_the_page_that_it_names() {
    let mut app = crate::app::tests::app();
    for (page, opens) in [(setup::Page::Accounts, Page::Accounts), (setup::Page::Tools, Page::Setup)] {
        app.open_page(page, &mut Tx::default());
        assert_eq!(app.page, opens);
    }
}
