use host::{click, words};
use rune::{AppSpec, CloseResponse, Env, Runtime};
use serde_json::{Value, json};
use types::agents::Running;

use super::*;
use crate::app::tests::app;

fn example(name: &str) -> Value {
    let all: Value = serde_json::from_str(include_str!("../../../../format/update.json")).unwrap();
    all["tells"][name].clone()
}

fn tell(s: &mut App, name: &str) {
    updates::hear(s, serde_json::from_value(example(name)).unwrap());
}

fn draw(app: App) -> Runtime<App> {
    let size = (900.0, 900.0);
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        ..AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
    };
    let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(true, 1.0));
    drawn.frame(0.0);
    drawn
}

/// The server says what runs in terminals, as it does right after the question.
fn answered(s: &mut App, programs: Vec<Running>) {
    let Some(closing::Leaves::Asked(ticket, _)) = &s.leaves else { panic!("nothing was asked") };
    let update = types::Update::Running { ticket: *ticket, programs };
    closing::hear(s, &update);
}

#[test]
fn the_card_on_home_restarts_at_once_when_nothing_is_at_work() {
    let mut app = app();
    app.page = Page::Start;
    tell(&mut app, "waits");
    let mut drawn = draw(app);
    assert!(words(&mut drawn).contains("The new version is ready"));
    click(&mut drawn, "update-restart");
    let s = &mut drawn.state;
    assert!(s.restarting);
    answered(s, Vec::new());
    closing::poll(s, &mut Tx::default());
    assert!(s.closing.is_some() && closing::layer(s).is_none(), "it closes without a question");
}

#[test]
fn a_restart_asks_before_it_cuts_off_an_agent_or_a_terminal() {
    for terminal in [false, true] {
        let mut app = app();
        app.page = Page::Start;
        tell(&mut app, "waits");
        if !terminal {
            app.store.apply(types::Update::Works { session: "ses_one".into(), works: true });
        }
        let runs = Running { session: "ses_one".into(), terminal: "Terminal 1".into(), program: Some("make".into()) };
        let mut drawn = draw(app);
        for (button, goes) in [("closing-stay", false), ("closing-anyway", true)] {
            click(&mut drawn, "update-restart");
            drawn.update(|s, tx| {
                answered(s, terminal.then(|| runs.clone()).into_iter().collect());
                closing::poll(s, tx);
            });
            drawn.frame(0.1);
            let said = words(&mut drawn);
            assert!(said.contains(if terminal { "make, Terminal 1 in #" } else { "An agent, in #" }), "{said}");
            assert!(said.contains("Restart anyway") && drawn.state.closing.is_none(), "{said}");
            closing::is_read(&drawn.state);
            click(&mut drawn, button);
            assert_eq!((drawn.state.restarting, drawn.state.closing.is_some()), (goes, goes));
            drawn.frame(0.2);
        }
    }
}

#[test]
fn closing_the_window_is_no_answer_to_whether_it_may_restart() {
    let mut app = app();
    app.store.apply(types::Update::Works { session: "ses_one".into(), works: true });
    let tx = &mut Tx::default();
    closing::restarts(&mut app, tx);
    answered(&mut app, Vec::new());
    closing::poll(&mut app, tx);
    assert_eq!(closing::asked(&mut app, tx), CloseResponse::Defer);
    assert!(app.restarting && closing::layer(&app).is_some(), "the question stands");
}

#[test]
fn closing_the_window_asks_before_it_stops_a_build() {
    let mut app = app();
    app.page = Page::Start;
    app.updating.instead = Some(r#"["sh", "-c", "cat > /dev/null"]"#.into());
    tell(&mut app, "newer");
    let mut drawn = draw(app);
    click(&mut drawn, "update-build");
    assert!(builds(&drawn.state));
    let mut answer = CloseResponse::Close;
    drawn.update(|s, tx| answer = closing::asked(s, tx));
    assert_eq!(answer, CloseResponse::Defer);
    drawn.frame(0.1);
    assert!(words(&mut drawn).contains("A new version of the app is being built"));
    closing::is_read(&drawn.state);
    click(&mut drawn, "closing-stay");
    assert!(drawn.state.leaves.is_none());
    // Once it is answered, it is asked again.
    drawn.update(|s, tx| answer = closing::asked(s, tx));
    assert_eq!(answer, CloseResponse::Defer);
    drawn.frame(0.2);
    closing::is_read(&drawn.state);
    click(&mut drawn, "closing-anyway");
    assert!(drawn.state.leaves.is_none(), "nothing else is asked where no team ends");
}

#[test]
fn after_a_restart_the_window_is_where_it_was() {
    let mut app = app();
    let here = app.here().to_owned();
    poll(&mut app, &mut Tx::default());
    // The button stands there, and not in the conversation.
    app.page = Page::Start;
    app.display.window.set(Some([1000.0, 500.0]));
    app.display.larger.set(1.5);
    updates::UpdatesHost::updates_mut(&mut app).put_away(77);
    app.restarting = true;
    quit(&mut app);
    // The next window reads the same file.
    app.updating = Part::default();
    app.page = Page::Start;
    assert_eq!(begin(&mut app), Some((1500.0, 750.0)));
    assert_eq!(app.updating.state.later(), 77);
    assert!(goes_back(&mut app, &mut Tx::default()));
    assert_eq!((app.page, app.here()), (Page::Talk, here.as_str()));
    // Only one window comes back there.
    app.updating = Part::default();
    assert_eq!(begin(&mut app), None);
    assert!(app.updating.back.is_none());
}

#[test]
fn the_window_waits_for_the_conversation_but_not_for_a_user_who_went_elsewhere() {
    let mut app = app();
    app.page = Page::Start;
    let back = Back { at: now_ms(), session: Some("ses_later".into()), size: None, maximized: false };
    app.updating.back = Some(back.clone());
    assert!(!goes_back(&mut app, &mut Tx::default()) && app.updating.back.is_some());
    app.page = Page::Accounts;
    assert!(!goes_back(&mut app, &mut Tx::default()) && app.updating.back.is_none());
    // One from long ago counts for nothing.
    app.keep(KEPT, json!({ BACK: serde_json::to_value(Back { at: now_ms() - SOON, ..back }).unwrap() }));
    assert_eq!(begin(&mut app), None);
    assert!(app.updating.back.is_none());
}

#[test]
fn the_program_is_asked_once_a_day_and_let_go_after_its_answer() {
    let mut app = app();
    let mut newer = example("newer");
    newer["looked"] = json!(now_ms() - 2 * updates::EVERY);
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let asked = folder.join("asked");
    let does = format!("while read -r line; do echo \"$line\" >> {}; echo '{newer}'; done", asked.display());
    app.updating.instead = Some(json!(["sh", "-c", does]).to_string());
    let lines = || std::fs::read_to_string(&asked).unwrap_or_default();
    let polls = |app: &mut App, wanted: usize| {
        let since = Instant::now();
        while lines().lines().count() < wanted || app.updating.program.is_some() {
            assert!(since.elapsed() < Duration::from_secs(20), "{}", lines());
            poll(app, &mut Tx::default());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    app.focused = false;
    polls(&mut app, 1);
    assert_eq!(lines(), "{\"ask\":\"stands\"}\n", "nobody looks while the user is away");
    app.focused = true;
    polls(&mut app, 2);
    poll(&mut app, &mut Tx::default());
    assert_eq!(lines(), "{\"ask\":\"stands\"}\n{\"ask\":\"look\"}\n", "and not again at once");
    assert!(app.updating.program.is_none());
}

#[test]
fn a_version_that_became_ready_elsewhere_shows_when_the_user_comes_home() {
    let mut app = app();
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let (asked, ready) = (folder.join("asked"), folder.join("ready"));
    // The program says what stands at the moment when it is asked, as `team/update/run.ts` does.
    let (newer, waits) = (example("newer"), example("waits"));
    let does = format!(
        "while read -r line; do echo \"$line\" >> {}; if [ -e {} ]; then echo '{waits}'; else echo '{newer}'; fi; done",
        asked.display(),
        ready.display()
    );
    app.updating.instead = Some(json!(["sh", "-c", does]).to_string());
    // It looked a moment ago, so it asks nobody outside by itself.
    app.focused = false;
    app.page = Page::Start;
    let lines = || std::fs::read_to_string(&asked).unwrap_or_default();
    let polls = |app: &mut App, wanted: usize| {
        let since = Instant::now();
        while lines().lines().count() < wanted || app.updating.program.is_some() {
            assert!(since.elapsed() < Duration::from_secs(20), "{}", lines());
            poll(app, &mut Tx::default());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    polls(&mut app, 1);
    assert!(app.updating.state.waits().is_none());
    // Another window of the team builds it, while the user is in a conversation here and then in the settings.
    app.page = Page::Talk;
    poll(&mut app, &mut Tx::default());
    std::fs::write(&ready, "").unwrap();
    for place in [None, Some(Place::Settings), Some(Place::Usage)] {
        if let Some(place) = place {
            app.go(place, &mut Tx::default());
        }
        // Long enough for a program that was asked to write it down.
        for _ in 0..20 {
            poll(&mut app, &mut Tx::default());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(lines(), "{\"ask\":\"stands\"}\n", "nothing is asked while the user is elsewhere");
    }
    app.go(Place::Home, &mut Tx::default());
    polls(&mut app, 2);
    assert_eq!(lines(), "{\"ask\":\"stands\"}\n{\"ask\":\"stands\"}\n");
    assert!(app.updating.state.waits().is_some(), "the version that waits is known");
    // Staying there asks nothing more.
    for _ in 0..20 {
        poll(&mut app, &mut Tx::default());
    }
    assert_eq!(lines().lines().count(), 2);
    assert!(words(&mut draw(app)).contains("The new version is ready"));
}

#[test]
fn a_window_that_stayed_on_home_reads_what_stands_when_it_gets_the_focus() {
    let mut app = app();
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let (asked, ready) = (folder.join("asked"), folder.join("ready"));
    // It looked a moment ago, so a look by itself isn't due.
    let (mut newer, mut waits) = (example("newer"), example("waits"));
    (newer["looked"], waits["looked"]) = (json!(now_ms()), json!(now_ms()));
    let does = format!(
        "while read -r line; do echo \"$line\" >> {}; if [ -e {} ]; then echo '{waits}'; else echo '{newer}'; fi; done",
        asked.display(),
        ready.display()
    );
    app.updating.instead = Some(json!(["sh", "-c", does]).to_string());
    app.page = Page::Start;
    app.focused = true;
    let lines = || std::fs::read_to_string(&asked).unwrap_or_default().lines().count();
    let polls = |app: &mut App, wanted: usize| {
        let since = Instant::now();
        while lines() < wanted || app.updating.program.is_some() {
            assert!(since.elapsed() < Duration::from_secs(20), "{}", lines());
            poll(app, &mut Tx::default());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    polls(&mut app, 1);
    // The user goes to another window of the team, which builds the version, and comes back. Home was open here all the time.
    app.focused = false;
    std::fs::write(&ready, "").unwrap();
    for _ in 0..20 {
        poll(&mut app, &mut Tx::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!((lines(), app.updating.state.waits()), (1, None), "nothing is asked while the user is away");
    app.focused = true;
    polls(&mut app, 2);
    assert!(app.updating.state.waits().is_some());
    for _ in 0..20 {
        poll(&mut app, &mut Tx::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(lines(), 2, "and not again while it stays there");
    // In a conversation the focus asks nothing: the card isn't there.
    app.page = Page::Talk;
    for focused in [false, true] {
        app.focused = focused;
        poll(&mut app, &mut Tx::default());
    }
    assert_eq!(lines(), 2);
}

#[test]
fn a_look_that_is_due_with_the_question_what_stands_keeps_its_answer() {
    let mut app = app();
    // Known from before, and the last look is long ago: a look is due at once.
    let mut newer = example("newer");
    newer["looked"] = json!(now_ms() - 2 * updates::EVERY);
    updates::hear(&mut app, serde_json::from_value(newer.clone()).unwrap());
    let folder = crate::kept::tests::nowhere();
    std::fs::create_dir_all(&folder).unwrap();
    let asked = folder.join("asked");
    // What stands is said at once, and GitHub takes a moment. Only the look finds the version that waits.
    let mut waits = example("waits");
    waits["looked"] = json!(now_ms());
    let does = format!(
        "while read -r line; do echo \"$line\" >> {}; case \"$line\" in *look*) sleep 0.2; echo '{waits}';; *) echo '{newer}';; esac; done",
        asked.display()
    );
    app.updating.instead = Some(json!(["sh", "-c", does]).to_string());
    app.page = Page::Start;
    app.focused = true;
    let lines = || std::fs::read_to_string(&asked).unwrap_or_default();
    let since = Instant::now();
    while lines().lines().count() < 2 || app.updating.program.is_some() {
        assert!(since.elapsed() < Duration::from_secs(20), "{}", lines());
        poll(&mut app, &mut Tx::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(lines(), "{\"ask\":\"stands\"}\n{\"ask\":\"look\"}\n");
    assert!(app.updating.state.waits().is_some(), "the answer to the look was heard");
    assert!(!app.updating.state.is_busy());
}
