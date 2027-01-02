use super::*;
use host::keys;
use host::{Done, Insert, click, words};
use rune::Runtime;
use types::agents::DisplayRefusal;
use types::{FileLinks, WebLinks};

const LONE: (f32, f32) = (740.0, 860.0);

fn drawn(stage: Window, size: (f32, f32)) -> Runtime<Window> {
    let mut drawn = host::draw(stage, size, draw);
    drawn.frame(1.0 / 60.0);
    drawn
}

/// The names of the plugin's methods that were called, with what they got.
fn asked(stage: &Window) -> Vec<(String, serde_json::Value)> {
    let calls = stage.done.iter().filter_map(|done| match done {
        Done::Sent(Command::Display { method, input, .. }) => Some((method.clone(), input.clone())),
        _ => None,
    });
    calls.collect()
}

fn id(path: &str) -> files::Id {
    ("/work/lighthouse".to_owned(), path.to_owned())
}

#[test]
fn each_kind_of_thing_is_drawn() {
    let thread = thread(&guide(Look::dark()));
    for (item, says) in [
        (a("docs/guide.md"), "Stand close to the window, and the harbor comes into view."),
        (a("docs/rooms.csv"), "oak, with a bell"),
        (Item::Folder { path: String::new() }, "Cargo.toml"),
        (changes(), "src/lamp.rs"),
        (thread.clone(), "will be here"),
    ] {
        let words = words(&mut drawn(one(Look::dark(), item.clone()), LONE));
        assert!(words.contains(says), "{item:?} says: {words}");
    }
    let mut code = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
    assert!(words(&mut code).contains("const TURN"));
}

#[test]
fn what_is_not_there_is_said() {
    let mut drawn = drawn(one(Look::dark(), a("gone.md")), LONE);
    assert!(words(&mut drawn).contains("There is no file gone.md."));
}

/// The keyboard is in a file when it is deleted.
#[test]
fn an_open_file_stays_when_it_is_deleted() {
    let mut drawn = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
    let why = Refusal::NoFile { why: "There is no file src/lamp.rs.".into(), path: "src/lamp.rs".into() };
    drawn.update(|s, _| s.part.files.unread(&id("src/lamp.rs"), &why));
    drawn.frame(1.0 / 60.0);
    let says = words(&mut drawn);
    assert!(says.contains("This file was deleted. This is what was in it.") && says.contains("const TURN"), "{says}");
    click(&mut drawn, "file-discard");
    assert!(words(&mut drawn).contains("There is no file src/lamp.rs."));
}

/// "+" lists only the files of the project that is open.
#[test]
fn files_of_another_project_are_named_with_it() {
    let stage = one(Look::dark(), a("src/lamp.rs"));
    let id = |directory: &str, path: &str| (directory.to_owned(), path.to_owned());
    let here = id("/work/lighthouse", "docs/a.md");
    assert_eq!(
        undecided(&stage, std::slice::from_ref(&here)),
        "What you typed last time isn't saved yet. Decide under \"+\": docs/a.md"
    );
    assert_eq!(
        undecided(&stage, &[here, id("/work/harbor", "b.md")]),
        "What you typed last time isn't saved yet. Decide under \"+\" of their project: docs/a.md, b.md in the project harbor"
    );
}

#[test]
fn another_part_draws_and_saves_its_files_and_agents_wait() {
    let mut stage = one(Look::dark(), a("a.tide"));
    let arrives = |stage: &mut Window, content: &[u8]| {
        let file = Attachment { data: Some(kind::base64(content)), ..Attachment::default() };
        stage.part.files.arrived(&id("a.tide"), &file, "1", true, std::sync::Arc::new(|| {}));
    };
    arrives(&mut stage, b"low");
    let mut both = drawn(stage, LONE);
    assert!(both.find("file-0-a.tide-source").is_none(), "only the other part changes it");
    let typing = |s: &Window| {
        let calls = asked(s).into_iter().filter(|(method, _)| method == "typing");
        calls.map(|(_, input)| input["until"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    let start = both.state.now;
    // A letter every second: agents wait from the first until three minutes after the last, and nothing is saved here.
    for _ in 0..150 {
        click(&mut both, "higher");
        both.update(|s, tx| {
            poll(s, tx);
            s.now += 1_000;
        });
        assert!(typing(&both.state).last().unwrap() >= &(both.state.now - 1_000 + QUIET));
    }
    assert_eq!(typing(&both.state).len(), 3, "not with every letter, since {start}");
    // A server that started again has forgotten it, so the next letter says it again.
    both.update(|s, tx| hear(s, &Update::Connected, tx));
    click(&mut both, "higher");
    assert_eq!(typing(&both.state).len(), 4);
    assert!(!both.state.done.iter().any(|done| matches!(done, Done::Sent(Command::Write { .. }))));

    let mut stage = one(Look::dark(), a("a.tide"));
    arrives(&mut stage, &[0, 159, 146]);
    assert!(words(&mut drawn(stage, LONE)).contains("The tide has 3 bytes"));
}

#[test]
fn an_editor_does_everything_with_its_file() {
    let mut stage = one(Look::dark(), a("docs/a.reef"));
    stage.done.clear();
    poll(&mut stage, &mut Tx::default());
    assert!(stage.done.contains(&Done::Said("docs/a.reef is on screen".into())));
    let asks = stage.done.iter().any(|done| matches!(done, Done::Sent(Command::Read { .. } | Command::Watch { .. })));
    assert!(!asks, "its editor reads it: {:?}", stage.done);
    // There is no such file here. The editor says so, and not the display.
    let says = words(&mut drawn(stage, LONE));
    assert!(says.contains("The reef of docs/a.reef, on a tab"), "{says}");
}

#[test]
fn an_editor_goes_to_named_lines_once_for_each_time_that_they_are_named() {
    let named = |lines| Item::File { path: "docs/a.reef".into(), lines };
    let mut stage = one(Look::dark(), named(Some((7, 9))));
    let goes = |stage: &mut Window| {
        poll(stage, &mut Tx::default());
        let goes = stage.done.iter().filter(|done| matches!(done, Done::Said(words) if words.contains(" goes to ")));
        goes.count()
    };
    // The first time, its editor hasn't read it yet.
    assert!(stage.done.contains(&Done::Said("docs/a.reef is asked for lines".into())));
    assert_eq!((goes(&mut stage), goes(&mut stage)), (1, 1));
    assert!(stage.done.contains(&Done::Said("docs/a.reef goes to 7 to 9".into())));
    for (revision, (lines, times)) in (2..).zip([(Some((7, 9)), 2), (Some((1, 1)), 3), (None, 3)]) {
        let tab = json!({"id": "0", "item": named(lines), "by": "agent", "shown": revision});
        let sides = json!([{"open": "0", "tabs": [tab]}]);
        let canvas = json!({"revision": revision, "next": 1, "front": 0, "sides": sides, "ratio": 0.5});
        let shown = Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) };
        hear(&mut stage, &shown, &mut Tx::default());
        assert_eq!((goes(&mut stage), goes(&mut stage)), (times, times), "{lines:?}");
    }
}

#[test]
fn a_split_folds_into_tabs_without_room_and_comes_back() {
    let sides = |width: f32| {
        let drawn = drawn(split(Look::dark()), (width, 700.0));
        let tabs = (0..4).filter(|at| drawn.find(&format!("tab-{at}")).is_some()).count();
        assert_eq!(tabs, 4, "all tabs are there at {width}");
        drawn.find("side-1").is_some()
    };
    let both = 2.0 * look::size::BESIDE + 1.0;
    assert!(sides(both + 1.0) && !sides(both - 1.0));
    // What was opened last is in front.
    let mut narrow = drawn(split(Look::dark()), (both - 1.0, 700.0));
    assert!(words(&mut narrow).contains("const TURN"));
    let seen = |s: &Window| super::super::seen(s).len();
    narrow.state.part.rooms.insert(format!("display-{ROOT}"), [both - 1.0, 700.0]);
    assert_eq!(seen(&narrow.state), 1);
    narrow.state.part.rooms.insert(format!("display-{ROOT}"), [both, 700.0]);
    assert_eq!(seen(&narrow.state), 2);
}

#[test]
fn what_plus_opens_goes_to_its_own_side() {
    let mut both = drawn(split(Look::dark()), (1240.0, 700.0));
    assert_eq!(both.state.part.canvases.get(ROOT).unwrap().front, 1);
    click(&mut both, "display-plus");
    assert_eq!(words(&mut both).matches("New terminal").count(), 1, "one sheet");
    assert_eq!(both.state.part.canvases.get(ROOT).unwrap().front, 0);
    assert_eq!(asked(&both.state).last().unwrap().0, "open");
    click(&mut both, "display-plus");
    assert_eq!(words(&mut both).matches("New terminal").count(), 0);
    click(&mut both, "display-plus");
    both.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
    for _ in 0..60 {
        both.frame(1.0 / 60.0);
    }
    assert_eq!(words(&mut both).matches("New terminal").count(), 0, "Escape closes it too");
}

#[test]
fn a_page_of_the_project_has_its_files_or_its_scripts() {
    let mut page = drawn(project_page(Look::dark()), LONE);
    assert!(words(&mut page).contains("its scripts don't run. A local server"), "{}", words(&mut page));
    click(&mut page, "web-serve");
    let inserted =
        |done: &Done| matches!(done, Done::Inserted(_, Insert::Text(words)) if words.contains("`docs/lamps.html`"));
    assert!(page.state.done.iter().any(inserted), "the user sees the words before the agent does");
    click(&mut page, "web-may");
    assert!(page.find("web-may").is_none() && !words(&mut page).contains("its scripts"), "{}", words(&mut page));
}

#[test]
fn a_page_of_the_project_says_that_it_is_alone() {
    let mut stage = one(Look::dark(), a("docs/page.html"));
    let file = Attachment { data: Some(kind::base64(b"<p>Hello")), ..Attachment::default() };
    stage.part.files.arrived(&id("docs/page.html"), &file, "1", false, std::sync::Arc::new(|| {}));
    let mut page = drawn(stage, LONE);
    assert!(words(&mut page).contains("This page can't reach the internet"));
    click(&mut page, "file-0-docs/page.html-source");
    assert!(!words(&mut page).contains("Files beside"), "its source is whole");
}

#[test]
fn pasting_reaches_the_terminal_and_several_lines_ask_first() {
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    poll(&mut stage, &mut Tx::default());
    let mut drawn = drawn(stage, LONE);
    // The stand-in's program can't tell a paste from keys.
    let mods = |ctrl| rune::Mods { ctrl, shift: true, ..rune::Mods::NONE };
    let (v, insert) = ((rune::Key::Command('v'), mods(true)), (rune::Key::Insert, mods(false)));
    for (words, asks, (key, mods)) in [("ls -l", false, v.clone()), ("ls", false, insert), ("ls\nrm door", true, v)] {
        click(&mut drawn, "terminal-pty_1");
        drawn.key(KeyEvent { key, mods });
        drawn.frame(1.0 / 60.0);
        let asked = drawn.take_clipboard_read_requests();
        assert_eq!(asked.len(), 1, "it asks for what was copied");
        drawn.complete_clipboard_read(asked[0].id, rune::ClipboardContent::new(words));
        drawn.frame(1.0 / 60.0);
        assert_eq!(drawn.find("terminal-paste").is_some(), asks, "{words}");
    }
    let says = words(&mut drawn);
    assert!(says.contains("Paste 2 lines?") && says.contains("rm door"), "{says}");
    click(&mut drawn, "paste-no");
    assert!(drawn.find("terminal-paste").is_none());
}

#[test]
fn a_paste_too_big_for_a_terminal_is_refused_with_a_word_not_lost() {
    // OpenCode's terminal sends a paste as one message and drops it whole over 1 MiB, and the pieces can't be split from
    // here without risking a silent loss. So a paste over the limit is refused with a word, never lost without one.
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    poll(&mut stage, &mut Tx::default());
    let mut drawn = drawn(stage, LONE);
    click(&mut drawn, "terminal-pty_1");
    drawn.key(KeyEvent {
        key: rune::Key::Command('v'),
        mods: rune::Mods { ctrl: true, shift: true, ..rune::Mods::NONE },
    });
    drawn.frame(1.0 / 60.0);
    let asked = drawn.take_clipboard_read_requests();
    assert_eq!(asked.len(), 1, "it asks for what was copied");
    // One byte over the terminal's 1 MiB limit: the whole paste would vanish on the wire.
    let big = "a".repeat((1 << 20) + 1);
    drawn.complete_clipboard_read(asked[0].id, rune::ClipboardContent::new(big.as_str()));
    drawn.frame(1.0 / 60.0);
    // No confirmation dialog, and the person is told it won't fit, with its size — nothing is pasted in silence.
    assert!(drawn.find("terminal-paste").is_none());
    assert!(
        drawn
            .state
            .done
            .iter()
            .any(|done| matches!(done, Done::Said(w) if w.contains("too large for a terminal") && w.contains("MB"))),
        "{:?}",
        drawn.state.done
    );
}

/// A click a moment after the last one. Two at once are a double click.
fn click_later(drawn: &mut Runtime<Window>, key: &str) {
    (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    click(drawn, key);
}

/// What the plugin was told about the sharing of terminals.
fn shares(stage: &Window) -> Vec<String> {
    let calls = asked(stage).into_iter().filter(|(method, _)| method == "share");
    let calls = calls.map(|(_, input)| {
        assert_eq!((&input["session"], &input["terminal"]), (&json!(ROOT), &json!("pty_1")));
        input["how"].as_str().unwrap().to_owned()
    });
    calls.collect()
}

/// The plugin answers what it was told about sharing as the `nth`: whether the terminal is shared then, or why it failed.
fn answers_share(drawn: &mut Runtime<Window>, nth: usize, answer: Result<(u64, bool), DisplayRefusal>) {
    let is_share = |done: &Done| matches!(done, Done::Sent(Command::Display { method, .. }) if method == "share");
    let at = drawn.state.done.iter().enumerate().filter(|(_, done)| is_share(done)).nth(nth).expect("it was told").0;
    let answer = answer.map(|(revision, shared)| {
        let tab = json!({"id": "0", "item": {"kind": "terminal", "name": "Terminal 1", "id": "pty_1"}, "by": "user", "shown": 1});
        let shared = if shared { json!([{"terminal": "pty_1", "wanted": 0}]) } else { json!([]) };
        json!({"revision": revision, "next": 1, "front": 0, "sides": [{"open": "0", "tabs": [tab]}], "ratio": 0.5, "shared": shared})
    });
    drawn.update(|s, tx| {
        hear(s, &Update::Display { ticket: Some(Ticket(at as u64 + 1)), session: ROOT.into(), answer }, tx);
        poll(s, tx);
    });
    drawn.frame(1.0 / 60.0);
}

/// What the window told the user.
fn said(stage: &Window) -> Vec<String> {
    stage.done.iter().filter_map(|done| if let Done::Said(words) = done { Some(words.clone()) } else { None }).collect()
}

/// A terminal on screen for a while with the window's own polling.
fn watched_terminal() -> Runtime<Window> {
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    poll(&mut stage, &mut Tx::default());
    let mut drawn = drawn(stage, LONE);
    drawn.state.clock += 1.0;
    drawn
}

/// The plugin's answer, and a frame with it.
fn says_shared(drawn: &mut Runtime<Window>, revision: u64, wanted: Option<u64>) {
    drawn.update(|s, tx| {
        hears_shared(s, revision, wanted);
        poll(s, tx);
    });
    drawn.frame(1.0 / 60.0);
}

#[test]
fn one_click_shares_a_terminal_and_the_next_one_in_the_same_place_ends_it() {
    let mut drawn = watched_terminal();
    let says = words(&mut drawn);
    assert!(says.contains("Share with the agent. It can read all of this terminal, also passwords"), "{says}");
    assert!(!says.contains("Shared with the agent"));
    let rect = |drawn: &Runtime<Window>| {
        drawn.elements().into_iter().find(|one| one.path.ends_with("terminal-share")).expect("it is drawn").rect
    };
    let before = rect(&drawn);
    click_later(&mut drawn, "terminal-share");
    assert_eq!(shares(&drawn.state), ["start"]);
    let says = words(&mut drawn);
    assert!(says.contains("Sharing\u{2026}") && says.contains("Stop sharing"), "the click counted: {says}");
    assert!(!says.contains("Shared with the agent"), "the plugin hasn't said so");
    answers_share(&mut drawn, 0, Ok((2, true)));
    let says = words(&mut drawn);
    assert!(says.contains("Shared with the agent") && says.contains("Stop sharing"), "{says}");
    assert_eq!(rect(&drawn), before, "wherever it was clicked, the next click ends it");
    drawn.state.clock += 1.0;
    click_later(&mut drawn, "terminal-share");
    assert_eq!(shares(&drawn.state), ["start", "stop"]);
    assert!(words(&mut drawn).contains("Stopping\u{2026}"), "the agent may be able to read it");
    answers_share(&mut drawn, 1, Ok((3, false)));
    assert!(words(&mut drawn).contains("Share with the agent."));
}

/// The plugin can come to the stop before the start, and then the start shares it after all.
#[test]
fn a_click_before_the_plugin_answers_takes_the_sharing_back_in_every_order() {
    let taken_back = || {
        let mut drawn = watched_terminal();
        click_later(&mut drawn, "terminal-share");
        drawn.state.clock += 1.0;
        click_later(&mut drawn, "terminal-share");
        assert_eq!(shares(&drawn.state), ["start", "stop"]);
        drawn
    };
    let is_private = |drawn: &mut Runtime<Window>| words(drawn).contains("Share with the agent.");
    // By the order of the answers, and whether the terminal is shared in each.
    for answers in [[(0, true), (1, false)], [(1, false), (0, true)], [(0, true), (1, true)], [(1, false), (0, false)]]
    {
        let mut drawn = taken_back();
        for (at, (nth, shared)) in answers.into_iter().enumerate() {
            assert!(!is_private(&mut drawn), "{answers:?}: not everything is answered");
            answers_share(&mut drawn, nth, Ok((2 + at as u64, shared)));
        }
        assert!(!is_private(&mut drawn), "{answers:?}: the start may have come last");
        assert_eq!(shares(&drawn.state), ["start", "stop", "stop"], "{answers:?}");
        answers_share(&mut drawn, 2, Ok((4, false)));
        assert!(is_private(&mut drawn), "{answers:?}");
        assert_eq!(shares(&drawn.state).len(), 3, "{answers:?}");
    }
    // An event said before the second click that it is shared. Another window may have done that.
    let mut drawn = watched_terminal();
    click_later(&mut drawn, "terminal-share");
    says_shared(&mut drawn, 2, Some(0));
    drawn.state.clock += 1.0;
    click_later(&mut drawn, "terminal-share");
    answers_share(&mut drawn, 1, Ok((3, false)));
    answers_share(&mut drawn, 0, Ok((4, true)));
    assert!(!is_private(&mut drawn));
    answers_share(&mut drawn, 2, Ok((5, false)));
    assert!(is_private(&mut drawn));
    assert_eq!(shares(&drawn.state), ["start", "stop", "stop"]);
}

#[test]
fn when_sharing_or_stopping_fails_the_user_hears_it() {
    let is_private = |drawn: &mut Runtime<Window>| words(drawn).contains("Share with the agent.");
    // The plugin says no.
    for (why, says) in [
        (DisplayRefusal::Refused("There is no such tab.".into()), "There is no such tab."),
        (DisplayRefusal::NoPlugin, "open the app from its icon"),
    ] {
        let mut drawn = watched_terminal();
        click_later(&mut drawn, "terminal-share");
        answers_share(&mut drawn, 0, Err(why));
        let said = said(&drawn.state);
        assert!(said.len() == 1 && said[0].contains("couldn't be shared") && said[0].contains(says), "{said:?}");
        // Without the plugin the whole display says so.
        let says = words(&mut drawn);
        assert!(!says.contains("Sharing") && !says.contains("Stop sharing"), "{says}");
        assert_eq!(shares(&drawn.state), ["start"]);
    }
    // Only its answer may be lost, so the terminal may be shared.
    let mut drawn = watched_terminal();
    click_later(&mut drawn, "terminal-share");
    answers_share(&mut drawn, 0, Err(DisplayRefusal::Failed("It took too long.".into())));
    assert!(said(&drawn.state).concat().contains("couldn't be shared. It took too long."));
    assert!(!is_private(&mut drawn));
    assert_eq!(shares(&drawn.state), ["start", "stop"]);
    answers_share(&mut drawn, 1, Ok((3, false)));
    assert!(is_private(&mut drawn));

    // Stopping fails. Without a word from the window it ends by itself after half a minute.
    let mut drawn = watched_terminal();
    click_later(&mut drawn, "terminal-share");
    answers_share(&mut drawn, 0, Ok((2, true)));
    drawn.state.clock += 1.0;
    click_later(&mut drawn, "terminal-share");
    answers_share(&mut drawn, 1, Err(DisplayRefusal::Failed("It took too long.".into())));
    let heard = said(&drawn.state).concat();
    assert!(heard.contains("half a minute more") && heard.contains("It took too long."), "{heard}");
    let later = |drawn: &mut Runtime<Window>, seconds: i64| {
        drawn.update(|s, tx| {
            s.now += seconds * 1_000;
            poll(s, tx);
        });
        drawn.frame(1.0 / 60.0);
    };
    later(&mut drawn, 29);
    assert!(words(&mut drawn).contains("Stopping\u{2026}"));
    assert_eq!(shares(&drawn.state), ["start", "stop"], "nobody keeps it shared");
    says_shared(&mut drawn, 3, None);
    later(&mut drawn, 2);
    assert!(is_private(&mut drawn));
}

/// The connection breaks while the plugin hasn't answered: it may have shared the terminal.
#[test]
fn a_connection_that_breaks_never_leaves_a_terminal_shared_in_secret() {
    let mut drawn = watched_terminal();
    click_later(&mut drawn, "terminal-share");
    drawn.update(|s, tx| {
        crate::share::gap(s);
        poll(s, tx);
    });
    drawn.frame(1.0 / 60.0);
    assert!(said(&drawn.state).concat().contains("couldn't be shared. The connection broke."));
    assert!(words(&mut drawn).contains("Stopping\u{2026}"));
    assert_eq!(shares(&drawn.state), ["start", "stop"]);
    answers_share(&mut drawn, 1, Ok((2, false)));
    assert!(words(&mut drawn).contains("Share with the agent."));
    assert_eq!(said(&drawn.state).len(), 1);

    // An event said before that it is shared. Then only the answer is lost, and it stays so.
    let mut drawn = watched_terminal();
    click_later(&mut drawn, "terminal-share");
    says_shared(&mut drawn, 2, Some(0));
    drawn.update(|s, tx| {
        crate::share::gap(s);
        poll(s, tx);
    });
    drawn.frame(1.0 / 60.0);
    assert!(words(&mut drawn).contains("Shared with the agent"));
    assert_eq!(shares(&drawn.state), ["start", "keep"], "the plugin hears at once that it still holds");
    assert_eq!(said(&drawn.state), [""; 0]);
}

/// The time alone ends it, and no news comes that would draw it.
#[test]
fn what_a_button_said_before_the_sharing_ended_never_shares() {
    let mut drawn = watched_terminal();
    click_later(&mut drawn, "terminal-share");
    answers_share(&mut drawn, 0, Ok((2, true)));
    drawn.state.clock += 1.0;
    click_later(&mut drawn, "terminal-share");
    answers_share(&mut drawn, 1, Err(DisplayRefusal::Failed("It took too long.".into())));
    says_shared(&mut drawn, 3, None);
    let s = &mut drawn.state;
    s.now += 29_000;
    assert!(!poll(s, &mut Tx::default()), "nothing else is drawn yet");
    s.now += 2_000;
    assert!(poll(s, &mut Tx::default()), "the window has to draw it");
    assert!(!poll(s, &mut Tx::default()), "once");
    // It isn't drawn yet, and somebody clicks on the "Stop sharing" that still stands there.
    s.clock += 9.0;
    click(&mut drawn, "terminal-share");
    assert_eq!(shares(&drawn.state), ["start", "stop"]);
}

/// It asks again and again until everything is saved.
#[test]
fn a_window_that_closes_ends_the_sharing_once() {
    let closes = |drawn: &mut Runtime<Window>| (0..5).for_each(|_| quit(&mut drawn.state, &mut Tx::default()));
    for answer in [Ok((3, false)), Err(DisplayRefusal::Failed("It took too long.".into()))] {
        let mut drawn = watched_terminal();
        click_later(&mut drawn, "terminal-share");
        answers_share(&mut drawn, 0, Ok((2, true)));
        closes(&mut drawn);
        assert_eq!(shares(&drawn.state), ["start", "stop"]);
        let fails = usize::from(answer.is_err());
        answers_share(&mut drawn, 1, answer);
        closes(&mut drawn);
        assert_eq!(shares(&drawn.state), ["start", "stop"]);
        assert_eq!(said(&drawn.state).len(), fails);
    }
    // Before the start is answered, one more is needed once it is through.
    let mut drawn = watched_terminal();
    click_later(&mut drawn, "terminal-share");
    closes(&mut drawn);
    assert_eq!(shares(&drawn.state), ["start", "stop"]);
    let answer = |drawn: &mut Runtime<Window>, nth, refused: &str| {
        // A window that closes only hears, and doesn't poll.
        let is_share = |done: &Done| matches!(done, Done::Sent(Command::Display { method, .. }) if method == "share");
        let all = drawn.state.done.iter().enumerate().filter(|(_, done)| is_share(done));
        let ticket = Some(Ticket(all.map(|(at, _)| at as u64 + 1).nth(nth).expect("it was told")));
        let answer = Err(DisplayRefusal::Refused(refused.into()));
        hear(&mut drawn.state, &Update::Display { ticket, session: ROOT.into(), answer }, &mut Tx::default());
    };
    answer(&mut drawn, 1, "no");
    closes(&mut drawn);
    assert_eq!(shares(&drawn.state), ["start", "stop"], "the start can still share it");
    answer(&mut drawn, 0, "no");
    closes(&mut drawn);
    assert_eq!(shares(&drawn.state), ["start", "stop", "stop"]);
}

/// It was meant for what stood there before.
#[test]
fn a_click_right_after_a_terminal_came_under_the_pointer_shares_nothing() {
    let counts = |drawn: &mut Runtime<Window>, how: &str| {
        drawn.state.clock += 0.3;
        click(drawn, "terminal-share");
        assert_eq!(shares(&drawn.state), [""; 0], "{how}");
        drawn.state.clock += 0.6;
        click(drawn, "terminal-share");
        assert_eq!(shares(&drawn.state), ["start"], "{how}: later it counts");
    };
    let terminal = || json!({"kind": "terminal", "name": "Terminal 1", "id": "pty_1"});
    let hears = |drawn: &mut Runtime<Window>, revision: u64, open: &str, items: &[(&str, serde_json::Value)]| {
        let tab = |(id, item): &(&str, serde_json::Value)| json!({"id": id, "item": item, "by": "agent", "shown": 1});
        let tabs: Vec<_> = items.iter().map(tab).collect();
        let sides = if tabs.is_empty() { json!([]) } else { json!([{"open": open, "tabs": tabs}]) };
        let canvas = json!({"revision": revision, "next": 9, "front": 0, "sides": sides, "ratio": 0.5});
        drawn.update(|s, tx| {
            hear(s, &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) }, tx);
            poll(s, tx);
        });
        drawn.frame(1.0 / 60.0);
    };
    let file = || json!({"kind": "file", "path": "docs/guide.md"});

    // An agent shows one on an empty display.
    let mut drawn = watched_terminal();
    hears(&mut drawn, 2, "", &[]);
    assert!(drawn.find("terminal-share").is_none());
    drawn.state.clock += 9.0;
    hears(&mut drawn, 3, "1", &[("1", terminal())]);
    counts(&mut drawn, "on an empty display");

    // It closes the file in front of one.
    let mut drawn = watched_terminal();
    hears(&mut drawn, 2, "1", &[("0", terminal()), ("1", file())]);
    assert!(drawn.find("terminal-share").is_none());
    drawn.state.clock += 9.0;
    hears(&mut drawn, 3, "0", &[("0", terminal())]);
    counts(&mut drawn, "behind a file");

    // One terminal takes the place of another, and the button stays where it is.
    let mut drawn = watched_terminal();
    let other = json!({"kind": "terminal", "name": "Terminal 2", "id": "pty_2"});
    drawn.update(|s, _| {
        let mut terminals = s.store.talk(ROOT).expect("it has one").terminals.clone();
        let other = Terminal { id: "pty_2".into(), name: "Terminal 2".into(), ..terminals[0].clone() };
        terminals.push(other);
        s.hear(Update::Terminals { session: ROOT.into(), terminals });
    });
    hears(&mut drawn, 2, "1", &[("0", terminal()), ("1", other)]);
    let before = drawn.find("terminal-share").expect("the other one has it too");
    drawn.state.clock += 9.0;
    hears(&mut drawn, 3, "0", &[("0", terminal())]);
    assert_eq!(drawn.find("terminal-share"), Some(before));
    counts(&mut drawn, "in the place of another terminal");

    // The sharing ends by itself while somebody goes to "Stop sharing".
    let mut drawn = watched_terminal();
    says_shared(&mut drawn, 2, Some(0));
    drawn.state.clock += 9.0;
    says_shared(&mut drawn, 3, None);
    counts(&mut drawn, "in the place of \"Stop sharing\"");

    // The button moves.
    let mut drawn = watched_terminal();
    drawn.state.clock += 9.0;
    drawn.set_viewport((LONE.0 - 90.0, LONE.1), 1.0);
    drawn.frame(1.0 / 60.0);
    counts(&mut drawn, "in a window that got smaller");
}

/// However fast or slowly the plugin answers in between.
#[test]
fn a_double_click_shares_once_or_stops_once() {
    for (wanted, did, other) in [(None, "start", Some(0)), (Some(0), "stop", None)] {
        for answers_after in [0, 1, 3] {
            let mut drawn = watched_terminal();
            if wanted.is_some() {
                says_shared(&mut drawn, 2, wanted);
                drawn.state.clock += 1.0;
            }
            // Somebody goes on clicking: each click begins the time anew.
            for clicks in 0..6 {
                click_later(&mut drawn, "terminal-share");
                if clicks == answers_after {
                    answers_share(&mut drawn, 0, Ok((3, other.is_some())));
                }
                drawn.state.clock += 0.3;
            }
            assert_eq!(shares(&drawn.state), [did], "answered after click {answers_after}");
            drawn.state.clock += 0.6;
            click_later(&mut drawn, "terminal-share");
            assert_eq!(shares(&drawn.state).len(), 2, "a click of its own counts");
        }
    }
    // The answer changes only what stands beside the button, so a click right after it counts.
    let mut drawn = watched_terminal();
    click_later(&mut drawn, "terminal-share");
    drawn.update(|s, tx| _ = poll(s, tx));
    drawn.state.clock += 2.0;
    says_shared(&mut drawn, 2, Some(0));
    drawn.state.clock += 0.1;
    click_later(&mut drawn, "terminal-share");
    assert_eq!(shares(&drawn.state), ["start", "stop"]);
}

#[test]
fn what_is_typed_into_a_terminal_never_shares_it_or_stops_that() {
    let typed = |drawn: &mut Runtime<Window>| {
        for key in [rune::Key::Text(" ".into()), rune::Key::Enter, rune::Key::Tab, rune::Key::Text(" ".into())] {
            let event = KeyEvent { key, mods: rune::Mods::NONE };
            drawn.key(event.clone());
            drawn.key_up(event);
            drawn.state.clock += 1.0;
            drawn.frame(1.0 / 60.0);
        }
    };
    let mut drawn = watched_terminal();
    click(&mut drawn, "terminal-pty_1");
    typed(&mut drawn);
    assert_eq!(shares(&drawn.state), [""; 0]);
    click_later(&mut drawn, "terminal-share");
    says_shared(&mut drawn, 2, Some(0));
    assert!(drawn.elements().iter().any(|one| one.focused && one.path.ends_with("terminal-pty_1")), "it stays there");
    typed(&mut drawn);
    assert_eq!(shares(&drawn.state), ["start"]);
}

#[test]
fn only_the_window_that_shared_a_terminal_keeps_it_shared() {
    // Another window did, or this one before it started again.
    let mut other = shared_terminal(Look::dark());
    let look = |s: &mut Window, seconds: i64| {
        s.now += seconds * 1_000;
        poll(s, &mut Tx::default());
    };
    look(&mut other, 60);
    assert_eq!(shares(&other), [""; 0], "it ends by itself");

    let share = || {
        let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
        poll(&mut stage, &mut Tx::default());
        let mut drawn = drawn(stage, LONE);
        drawn.state.clock += 1.0;
        click_later(&mut drawn, "terminal-share");
        drawn
    };
    let mut drawn = share();
    let s = &mut drawn.state;
    look(s, 60);
    assert_eq!(shares(s), ["start"], "nobody said yet that it is shared");
    answers_share(&mut drawn, 0, Ok((2, true)));
    let s = &mut drawn.state;
    (0..19).for_each(|_| look(s, 1));
    assert_eq!(shares(s), ["start", "keep", "keep"], "not more often than it has to");
    // Another window ended it, or the server started again.
    hears_shared(s, 3, None);
    look(s, 60);
    hears_shared(s, 4, Some(0));
    look(s, 60);
    assert_eq!(shares(s).len(), 3, "it doesn't come back by itself");

    // Its program ends.
    let mut drawn = share();
    answers_share(&mut drawn, 0, Ok((2, true)));
    let s = &mut drawn.state;
    s.hear(Update::Terminals { session: ROOT.into(), terminals: Vec::new() });
    look(s, 1);
    assert_eq!(shares(s).last().unwrap(), "stop");

    // The window closes.
    let mut drawn = share();
    quit(&mut drawn.state, &mut Tx::default());
    assert_eq!(shares(&drawn.state), ["start", "stop"]);
}

#[test]
fn the_window_uses_a_shared_terminal_when_the_agent_wants_to_read_it() {
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    poll(&mut stage, &mut Tx::default());
    let mut drawn = drawn(stage, LONE);
    let uses = |s: &mut Window, revision, wanted| {
        hears_shared(s, revision, Some(wanted));
        poll(s, &mut Tx::default());
        term::used(s, "pty_1")
    };
    assert_eq!(uses(&mut drawn.state, 2, 1), 0, "another window shares it");
    hears_shared(&mut drawn.state, 3, None);
    drawn.state.clock += 1.0;
    click_later(&mut drawn, "terminal-share");
    answers_share(&mut drawn, 0, Ok((3, true)));
    let s = &mut drawn.state;
    assert_eq!([(4, 0), (5, 1), (6, 1), (7, 2)].map(|(revision, wanted)| uses(s, revision, wanted)), [0, 1, 1, 2]);
}

#[test]
fn the_other_mouse_button_on_a_terminal_pastes_or_ends_it() {
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    poll(&mut stage, &mut Tx::default());
    let mut drawn = drawn(stage, LONE);
    let in_menu = |drawn: &mut Runtime<Window>, pick: fn(&mut Window, rune::PopupMenuRequest, &mut Tx)| {
        drawn.set_on_popup_menu(Some(pick));
        let (x, y) = drawn.find("terminal-pty_1").expect("the terminal pane is there");
        drawn.pointer_move(x, y);
        drawn.secondary_down(x, y);
        drawn.secondary_up(x, y);
        (0..5).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    };
    // The stand-in program isn't using the mouse, so the other button opens the menu. "Paste" asks for the clipboard,
    // as Ctrl+Shift+V does.
    let _ = drawn.take_clipboard_read_requests();
    in_menu(&mut drawn, |_, _, tx| tx.resolve_popup_menu(Some("paste")));
    assert_eq!(drawn.take_clipboard_read_requests().len(), 1, "Paste reads the clipboard");
    // "End it" ends the terminal, as the header button does.
    in_menu(&mut drawn, |_, _, tx| tx.resolve_popup_menu(Some("end")));
    assert!(
        drawn.state.done.iter().any(|done| matches!(done, Done::Sent(Command::EndTerminal { .. }))),
        "End it ends the terminal: {:?}",
        drawn.state.done
    );
}

#[test]
fn the_tab_menu_of_a_terminal_brings_it_to_the_front_before_it_pastes() {
    // The terminal is behind another tab. Pasting into one nobody sees could run a command unseen, so its tab's menu
    // brings it to the front first, then pastes.
    let behind = Item::Terminal { name: "Terminal 1".into(), id: None };
    let mut stage = shows(Look::dark(), &[&[(changes(), true), (behind, false)]]);
    poll(&mut stage, &mut Tx::default());
    let mut drawn = drawn(stage, LONE);
    let front = |drawn: &Runtime<Window>| drawn.state.part.canvases.get(ROOT).unwrap().sides[0].front().id.clone();
    assert_eq!(front(&drawn), "0", "the terminal's tab (1) starts behind the changes (0)");
    let _ = drawn.take_clipboard_read_requests();
    drawn.set_on_popup_menu(Some(|_, _, tx| tx.resolve_popup_menu(Some("paste"))));
    let (x, y) = drawn.find("tab-1").expect("the terminal's tab is there");
    drawn.pointer_move(x, y);
    drawn.secondary_down(x, y);
    drawn.secondary_up(x, y);
    (0..5).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert_eq!(front(&drawn), "1", "its tab came to the front");
    assert_eq!(drawn.take_clipboard_read_requests().len(), 1, "and then it pasted");
}

#[test]
fn the_terminals_are_asked_for_again_after_the_connection_was_lost() {
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    poll(&mut stage, &mut Tx::default());
    let asks = Done::Sent(Command::Terminals { session: ROOT.into() });
    stage.done.clear();
    poll(&mut stage, &mut Tx::default());
    assert!(!stage.done.contains(&asks));
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    assert!(stage.done.contains(&asks));
}

#[test]
fn the_open_tab_and_plus_stay_in_view_when_tabs_need_more_room() {
    let paths: Vec<Item> = (0..9).map(|at| a(&format!("docs/a-long-name-{at}.md"))).collect();
    let tabs: Vec<(Item, bool)> = paths.into_iter().enumerate().map(|(at, item)| (item, at == 8)).collect();
    let mut drawn = drawn(shows(Look::dark(), &[&tabs]), (480.0, 700.0));
    let inside = |drawn: &Runtime<Window>, key: &str| drawn.find(key).is_some_and(|(x, _)| x > 0.0 && x < 480.0);
    for open in ["8", "0"] {
        drawn.update(|s, tx| {
            s.part.canvases.open(ROOT, open);
            poll(s, tx);
        });
        for _ in 0..90 {
            drawn.frame(1.0 / 60.0);
        }
        assert!(inside(&drawn, &format!("tab-{open}")), "{:?}", drawn.find(&format!("tab-{open}")));
        assert!(inside(&drawn, "display-plus"));
    }
}

#[test]
fn what_can_be_opened_has_one_column_in_a_narrow_display() {
    let stage = shows(Look::dark(), &[]);
    let Item::Chat { session } = thread(&stage) else { unreachable!() };
    let thread = format!("open-chat-{session}");
    for (width, columns) in [(320.0, 1), (900.0, 2)] {
        let mut stage = shows(Look::dark(), &[]);
        stage.hear(Update::Works { session: session.clone(), works: true });
        let mut drawn = drawn(stage, (width, 1000.0));
        let elements = drawn.elements();
        let rect = |key: &str| elements.iter().find(|one| one.path.ends_with(key)).expect("it is drawn").rect;
        let tiles = look::Kind::ALL.map(|kind| rect(&format!("new-{}", kind.name())));
        let mut lefts: Vec<i32> = tiles.iter().map(|[x, ..]| *x as i32).collect();
        // All rows begin at one edge.
        let rows = ["open-changes", "open-files", "open-browser", "open-terminal", "open-duel", "trash", &thread];
        assert!(rows.iter().all(|row| rect(row)[0] as i32 == lefts[0]), "{width}");
        lefts.sort_unstable();
        lefts.dedup();
        assert_eq!(lefts.len(), columns, "{width}");
        assert!(tiles.iter().all(|[x, _, wide, _]| *x >= 0.0 && x + wide <= width), "{width}: {tiles:?}");
        click(&mut drawn, &thread);
        assert_eq!(asked(&drawn.state).last().unwrap().1["item"]["session"], session);
    }
}

/// In the middle of an empty display, whatever its size.
#[test]
fn what_can_be_opened_stands_in_the_middle_of_an_empty_display() {
    for size in [(900.0, 1100.0), (1300.0, 1400.0)] {
        let drawn = drawn(shows(Look::dark(), &[]), size);
        let lists = drawn.elements().into_iter().filter(|one| one.path.contains("/within/"));
        let all: Vec<[f32; 4]> =
            lists.map(|one| one.rect).filter(|[_, _, wide, high]| *wide > 0.0 && *high > 0.0).collect();
        let edge = |at: usize, end: bool| {
            let ends = all.iter().map(|rect| if end { rect[at] + rect[at + 2] } else { rect[at] });
            ends.reduce(if end { f32::max } else { f32::min }).unwrap()
        };
        let (left, right) = (edge(0, false), size.0 - edge(0, true));
        let (top, bottom) = (edge(1, false) - look::size::HEADING - look::size::LINE, size.1 - edge(1, true));
        assert!((left - right).abs() < 2.0 && (top - bottom).abs() < 2.0, "{left} {right}, {top} {bottom}");
    }
}

/// Each says what it does to a screen reader, and Tab gets there.
#[test]
fn all_that_can_be_opened_works_with_the_keyboard() {
    let mut drawn = drawn(busy(Look::dark()), (900.0, 1200.0));
    let mut reached = Vec::new();
    for _ in 0..40 {
        drawn.key(KeyEvent { key: rune::Key::Tab, mods: rune::Mods::NONE });
        drawn.frame(1.0 / 60.0);
        let focused = drawn.elements().into_iter().find(|one| one.focused).map(|one| one.path.to_string());
        reached.extend(focused);
    }
    let rows = ["night.md", "open-changes", "open-files", "display-address", "open-terminal"];
    let rows = rows.into_iter().chain(["open-terminal-pty_0", "open-duel", "new-Document", "new-Whiteboard", "trash"]);
    for row in rows {
        assert!(reached.iter().any(|path| path.contains(row)), "{row}: {reached:?}");
    }
    let says = words(&mut drawn);
    for name in ["Changes, 5 lines added, 1 removed", "New terminal", "Terminal lighthouse", "docs/night.md, not saved"]
    {
        assert!(says.contains(name), "{name}: {says}");
    }
}

#[test]
fn a_click_beside_the_address_is_enough_to_type_one() {
    let mut drawn = drawn(shows(Look::dark(), &[]), (900.0, 1000.0));
    click(&mut drawn, "open-browser");
    let key = |key| KeyEvent { key, mods: rune::Mods::NONE };
    drawn.key(key(rune::Key::Text("example.org".into())));
    drawn.key(key(rune::Key::Enter));
    drawn.frame(1.0 / 60.0);
    let page = asked(&drawn.state).last().unwrap().1["item"]["address"].as_str().unwrap().to_owned();
    assert_eq!(drawn.state.part.mine.0[&page].address, "https://example.org");
}

#[test]
fn only_terminals_that_run_are_offered_by_a_short_name() {
    let mut drawn = drawn(busy(Look::dark()), (900.0, 1200.0));
    let says = words(&mut drawn);
    assert!(says.contains("Terminal lighthouse") && says.contains("Terminal vim in lighthouse"), "{says}");
    assert!(!says.contains("Sign-in"), "it has ended");
    click(&mut drawn, "open-terminal-pty_0");
    assert_eq!(asked(&drawn.state).last().unwrap().1["item"]["name"], "Terminal 1", "the name by which it is found");
}

/// The harness doesn't say when a program begins or ends in one.
#[test]
fn what_runs_in_a_terminal_is_looked_at_again_while_its_name_is_on_screen() {
    let count = |s: &Window| s.done.iter().filter(|done| matches!(done, Done::Sent(Command::Terminals { .. }))).count();
    let answers = |s: &mut Window, program: Option<&str>| {
        let (folder, program) = ("/work/lighthouse".into(), program.map(str::to_owned));
        let one = Terminal { id: "pty_1".into(), name: "Terminal 1".into(), named: true, folder, program, runs: true };
        let update = Update::Terminals { session: ROOT.into(), terminals: vec![one] };
        s.hear(update.clone());
        hear(s, &update, &mut Tx::default());
    };
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    answers(&mut stage, Some("bun"));
    let mut drawn = drawn(stage, LONE);
    assert!(words(&mut drawn).contains("bun in lighthouse"), "on its tab");
    let s = &mut drawn.state;
    let before = count(s);
    let after = |s: &mut Window, seconds: f64| {
        s.clock += seconds;
        poll(s, &mut Tx::default());
        count(s) - before
    };
    assert_eq!(after(s, 1.0), 0);
    assert_eq!(after(s, 5.0), 1);
    assert_eq!(after(s, 5.0), 1, "the first has no answer yet");
    answers(s, None);
    assert_eq!(after(s, 5.0), 2);
    drawn.update(|_, _| {});
    drawn.frame(1.0 / 60.0);
    assert!(!words(&mut drawn).contains("bun in lighthouse"));
    // Without a terminal and without the list, nobody sees one.
    let mut stage = shows(Look::dark(), &[&[(a("docs/guide.md"), true)]]);
    let before = count(&stage);
    stage.clock += 60.0;
    poll(&mut stage, &mut Tx::default());
    assert_eq!(count(&stage), before);
}

/// A letter in each frame, while the server starts the terminal and the window attaches to it.
#[test]
fn whoever_opens_a_terminal_and_types_at_once_types_into_it() {
    let mut drawn = drawn(shows(Look::dark(), &[]), LONE);
    let terminal = |id: &str, name: &str| Terminal {
        id: id.into(),
        name: name.into(),
        named: true,
        runs: true,
        ..Default::default()
    };
    click(&mut drawn, "open-terminal");
    let letters = "abcdefghijklmnopqrst";
    for (at, letter) in letters.chars().enumerate() {
        drawn.update(|s, tx| {
            if at == 4 {
                let tab =
                    json!({"id": "1", "item": {"kind": "terminal", "name": "Terminal 2"}, "by": "user", "shown": 9});
                let sides = json!([{"open": "1", "tabs": [tab]}]);
                let canvas = json!({"revision": 9, "next": 2, "front": 0, "ratio": 0.5, "sides": sides});
                hear(s, &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) }, tx);
            }
            if at == 8 {
                let terminals = vec![terminal("pty_1", "Terminal 1"), terminal("pty_2", "Terminal 2")];
                s.hear(Update::Terminals { session: ROOT.into(), terminals });
            }
            poll(s, tx);
        });
        // As the window hands it on: first to what is opening, and then to what has the keyboard.
        let key = KeyEvent { key: rune::Key::Text(letter.into()), mods: rune::Mods::NONE };
        let mut taken = false;
        drawn.update(|s, tx| taken = press(s, &key, tx));
        if !taken {
            drawn.key(key);
        }
        drawn.frame(1.0 / 60.0);
    }
    assert_eq!(term::typed(&drawn.state, "pty_2"), letters);
    assert!(!is_opening(&drawn.state));
    assert!(drawn.elements().iter().any(|one| one.focused && one.path.ends_with("terminal-pty_2")));
}

/// A program can give its terminal the name of another one, at any time and before or after that in the list.
#[test]
fn a_tab_keeps_its_terminal_whatever_a_program_calls_itself() {
    let terminal = |id: &str, name: &str, named| Terminal {
        id: id.into(),
        name: name.into(),
        named,
        runs: true,
        ..Terminal::default()
    };
    let bank = |named| terminal("pty_1", "Bank", named);
    let other = |named| terminal("pty_2", "Bank", named);
    let tab = |id: Option<&str>| Item::Terminal { name: "Bank".into(), id: id.map(str::to_owned) };
    let hears = |s: &mut Window, terminals: Vec<Terminal>| {
        s.hear(Update::Terminals { session: ROOT.into(), terminals });
        poll(s, &mut Tx::default());
    };
    let means = |s: &Window, id: Option<&str>| terminals::find(s, ROOT, "Bank", id).map(|one| one.id.clone());
    // One from before, by its name only. The server hears once which one it is.
    let mut old = one(Look::dark(), tab(None));
    hears(&mut old, vec![bank(false)]);
    for terminals in [vec![other(false), bank(false)], vec![other(true), bank(false)]] {
        hears(&mut old, terminals);
        assert_eq!(means(&old, None), Ok("pty_1".into()));
    }
    let told: Vec<_> = asked(&old).into_iter().filter(|(method, _)| method == "terminal").collect();
    assert_eq!(told, [("terminal".to_owned(), json!({"session": ROOT, "tab": "0", "id": "pty_1"}))]);
    hears(&mut old, vec![other(true)]);
    assert_eq!(means(&old, None), Err(0), "it is gone, and the other one isn't it");
    // Two at the first look: nobody knows, unless only one was named so.
    let mut two = one(Look::dark(), tab(None));
    hears(&mut two, vec![other(false), bank(false)]);
    assert_eq!(means(&two, None), Err(2));
    assert!(words(&mut drawn(two, LONE)).contains("2 terminals are called Bank"));
    let mut named = one(Look::dark(), tab(None));
    hears(&mut named, vec![other(false), bank(true)]);
    assert_eq!(means(&named, None), Ok("pty_1".into()));
    // One that was just started isn't the program that says so meanwhile.
    let mut new = one(Look::dark(), tab(None));
    show(&mut new, ROOT, tab(None), Beside::Tab, &mut Tx::default());
    hears(&mut new, vec![other(false)]);
    assert_eq!(means(&new, None), Err(0));
    hears(&mut new, vec![other(false), bank(true)]);
    assert_eq!(means(&new, None), Ok("pty_1".into()));
    // With its id, the name says nothing.
    let mut known = one(Look::dark(), tab(Some("pty_1")));
    hears(&mut known, vec![other(true), terminal("pty_1", "Terminal 1", true)]);
    assert_eq!(means(&known, Some("pty_1")), Ok("pty_1".into()));
}

/// The key for the terminal goes to the one that was used last, and back to where one was.
#[test]
fn a_key_leads_to_the_terminal_and_back() {
    let terminal = |id: &str, name: &str, runs| Terminal {
        id: id.into(),
        name: name.into(),
        named: true,
        runs,
        ..Terminal::default()
    };
    let hears = |s: &mut Window, terminals: Vec<Terminal>| {
        s.hear(Update::Terminals { session: ROOT.into(), terminals });
    };
    let press = |s: &mut Window, key, path: Option<&str>| {
        s.done.clear();
        let done = shortcut(s, key, path, &mut Tx::default());
        (done, asked(s).pop())
    };
    let shows_terminal = |asked: Option<(String, Value)>, id: Option<&str>| {
        let (method, input) = asked.expect("it asks for it");
        assert_eq!((&*method, input["item"]["id"].as_str()), ("show", id));
    };
    let writes = Some("window/chat/input");
    let mut stage = shows(Look::dark(), &[&[(a("docs/guide.md"), true), (changes(), false)]]);
    hears(&mut stage, Vec::new());
    // None runs, so the first is started.
    let (done, asks) = press(&mut stage, keys::TERMINAL, writes);
    assert_eq!(done, Pressed::Done);
    shows_terminal(asks, None);
    assert!(
        matches!(stage.done.first(), Some(Done::Sent(Command::StartTerminal { name, .. })) if name == "Terminal 1")
    );
    // Two run, and a third has ended.
    let all = vec![terminal("pty_1", "One", true), terminal("pty_2", "Two", true), terminal("pty_3", "Three", false)];
    hears(&mut stage, all);
    shows_terminal(press(&mut stage, keys::TERMINAL, writes).1, Some("pty_2"));
    let path = format!("window/display-{ROOT}/side-0/anything/terminal-pty_1");
    held::poll(&mut stage, Some(&path), true, &mut Tx::default());
    shows_terminal(press(&mut stage, keys::TERMINAL, writes).1, Some("pty_1"));
    // It came to the front, and the same key leads back to the document and the message.
    let item = json!({"kind": "terminal", "name": "One", "id": "pty_1"});
    let document = stage.part.canvases.get(ROOT).unwrap().tabs().next().unwrap().id.clone();
    let tabs = json!([{"id": document, "item": a("docs/guide.md"), "by": "user", "shown": 1},
        {"id": "9", "item": item, "by": "user", "shown": 2}]);
    let sides = json!([{"open": "9", "tabs": tabs}]);
    let canvas = json!({"revision": 90, "next": 10, "front": 0, "ratio": 0.5, "sides": sides});
    hear(&mut stage, &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) }, &mut Tx::default());
    let (done, asks) = press(&mut stage, keys::TERMINAL, Some(&path));
    assert_eq!(done, Pressed::Back(writes.map(str::to_owned)));
    assert_eq!(asks.unwrap(), ("open".to_owned(), json!({"session": ROOT, "tab": document})));
    // Its tab comes back before the server knows, and closes with a key.
    assert_eq!(press(&mut stage, keys::TERMINAL, writes).1.unwrap().1["tab"], "9");
    assert_eq!(
        press(&mut stage, keys::CLOSE, None).1.unwrap(),
        ("close".to_owned(), json!({"session": ROOT, "tab": "9"}))
    );
    let new = press(&mut stage, keys::NEW_TERMINAL, Some(&path));
    shows_terminal(new.1, None);
}

/// The others open what the rows do. Where no conversation is open, they do nothing.
#[test]
fn keys_open_what_the_rows_do() {
    let mut stage = shows(Look::dark(), &[&[(a("docs/guide.md"), true)]]);
    for (key, item) in [(keys::CHANGES, changes()), (keys::FILES, Item::Folder { path: String::new() })] {
        stage.done.clear();
        assert_eq!(shortcut(&mut stage, key, None, &mut Tx::default()), Pressed::Done);
        assert_eq!(asked(&stage).pop().unwrap().1["item"], serde_json::to_value(item).unwrap());
    }
    let mut drawn = drawn(stage, LONE);
    let says = words(&mut drawn);
    assert!(!says.contains("Address of a web page"), "{says}");
    drawn.update(|s, tx| _ = shortcut(s, keys::ADDRESS, None, tx));
    (0..5).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert!(drawn.elements().iter().any(|one| one.focused && one.path.contains(offers::ADDRESS)));
    let mut home = Stage::new(State::default(), Look::dark(), &recordings::lighthouse(), Place::Home);
    home.done.clear();
    for (key, ..) in keys::ALL {
        assert_eq!(shortcut(&mut home, key, None, &mut Tx::default()), Pressed::No);
    }
    assert!(home.done.is_empty());
}

/// What was opened may never come, and then the letters go nowhere else either.
#[test]
fn a_terminal_that_does_not_open_lets_go_of_the_keyboard() {
    let key = |key| KeyEvent { key, mods: rune::Mods::NONE };
    let mut stage = shows(Look::dark(), &[]);
    let terminal = Item::Terminal { name: "Terminal 9".into(), id: None };
    show(&mut stage, ROOT, terminal.clone(), Beside::Tab, &mut Tx::default());
    assert!(press(&mut stage, &key(rune::Key::Text("l".into())), &mut Tx::default()));
    stage.clock += 9.0;
    poll(&mut stage, &mut Tx::default());
    assert!(is_opening(&stage));
    stage.clock += 2.0;
    poll(&mut stage, &mut Tx::default());
    assert!(!is_opening(&stage));
    assert!(matches!(stage.done.last(), Some(Done::Said(words)) if words.contains("what you typed for it is lost")));
    // Escape and a click elsewhere do it at once.
    show(&mut stage, ROOT, terminal.clone(), Beside::Tab, &mut Tx::default());
    // The Escape is for that, too, and stops no agent.
    assert!(press(&mut stage, &key(rune::Key::Escape), &mut Tx::default()) && !is_opening(&stage));
    // A file that no editor opens takes no keyboard.
    show(&mut stage, ROOT, a("src/lamp.rs"), Beside::Tab, &mut Tx::default());
    assert!(!is_opening(&stage));
}

/// A stage with the files of the project in front, wide enough for a file beside them.
fn with_files() -> Runtime<Window> {
    let mut stage = one(Look::dark(), Item::Folder { path: String::new() });
    stage.part.browse.looks(ROOT, "");
    let mut drawn = drawn(stage, (900.0, 600.0));
    drawn.frame(1.0 / 60.0);
    drawn
}

/// What the plugin does when the user shows something: a tab with it is in front.
fn shows_it(drawn: &mut Runtime<Window>, item: Item) {
    let revision = drawn.state.done.len() + 2;
    let tabs = [Item::Folder { path: String::new() }, item];
    let tabs = tabs.iter().enumerate();
    let tabs = tabs.map(|(at, item)| json!({"id": at.to_string(), "item": item, "by": "user", "shown": 1}));
    let side = json!({"open": "1", "tabs": tabs.collect::<Vec<_>>()});
    let canvas = json!({"revision": revision, "next": 2, "front": 0, "sides": [side], "ratio": 0.5});
    drawn.update(|s, tx| hear(s, &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) }, tx));
    for _ in 0..5 {
        drawn.update(|s, tx| _ = poll(s, tx));
        drawn.frame(1.0 / 60.0);
    }
}

fn opened(s: &Window) -> Vec<String> {
    let show = |done: &Done| match done {
        Done::Sent(Command::Display { method, input, .. }) if method == "show" => {
            input["item"]["path"].as_str().map(str::to_owned)
        }
        _ => None,
    };
    s.done.iter().filter_map(show).collect()
}

#[test]
fn whoever_opens_a_file_from_the_tree_goes_on_there_with_the_arrow_keys() {
    let key = |drawn: &mut Runtime<Window>, key| {
        drawn.key(KeyEvent { key, mods: rune::Mods::NONE });
        drawn.frame(1.0 / 60.0);
    };
    let mut drawn = with_files();
    click(&mut drawn, "Cargo.toml");
    assert_eq!(opened(&drawn.state), ["Cargo.toml"]);
    shows_it(&mut drawn, a("Cargo.toml"));
    let says = words(&mut drawn);
    assert!(says.contains("README.md") && says.contains("Find a file"), "the tree is still there: {says}");
    key(&mut drawn, rune::Key::Down);
    key(&mut drawn, rune::Key::Enter);
    assert_eq!(opened(&drawn.state), ["Cargo.toml", "README.md"]);

    // An agent's run ends, and the folder is read again.
    drawn.update(|s, tx| {
        s.part.folders.gap();
        poll(s, tx);
    });
    let list = drawn.state.done.iter().rposition(|done| matches!(done, Done::Sent(Command::List { .. }))).unwrap();
    let entry = |path: &str| types::agents::Entry { path: path.into(), folder: false };
    let entries = ["Cargo.toml", "NEW.md", "README.md", "ZZ.md"].map(entry).to_vec();
    drawn.update(|s, tx| hear(s, &Update::Listed { ticket: Ticket(list as u64 + 1), entries }, tx));
    drawn.frame(1.0 / 60.0);
    key(&mut drawn, rune::Key::Down);
    key(&mut drawn, rune::Key::Enter);
    assert_eq!(opened(&drawn.state).last().map(String::as_str), Some("ZZ.md"));
}

/// What the menu does with "src/lamp.rs", and what the window asks for then.
#[test]
fn the_menu_of_a_file_names_makes_and_throws_away() {
    let of = filing::Of {
        session: ROOT.into(),
        directory: "/work/lighthouse".into(),
        path: "src/lamp.rs".into(),
        is_folder: false,
    };
    let does = |drawn: &mut Runtime<Window>, pick: fn(&mut Window, rune::PopupMenuRequest, &mut Tx)| {
        drawn.set_on_popup_menu(Some(pick));
        drawn.update(|_, tx| filing::menu::<Window>(of.clone(), rune::PointerPress { x: 100.0, y: 100.0 }, tx));
        drawn.frame(1.0 / 60.0);
        drawn.frame(1.0 / 60.0);
        drawn.frame(1.0 / 60.0);
    };
    let types = |drawn: &mut Runtime<Window>, words: &str| {
        for key in [rune::Key::Text(words.into()), rune::Key::Enter] {
            drawn.key(KeyEvent { key, mods: rune::Mods::NONE });
            drawn.frame(1.0 / 60.0);
        }
    };
    let last = |s: &Window| {
        let sent = s.done.iter().enumerate().rev().find_map(|(at, done)| match done {
            Done::Sent(Command::Display { method, input, .. }) => {
                Some((Ticket(at as u64 + 1), method.clone(), input.clone()))
            }
            _ => None,
        });
        sent.expect("a question")
    };
    let example = |name: &str| -> Value {
        let path = format!("{}/../../format/display/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let mut drawn = with_files();
    // Only what stands before the ending is replaced.
    does(&mut drawn, |_, _, tx| tx.resolve_popup_menu(Some("rename")));
    types(&mut drawn, "light");
    let (_, method, input) = last(&drawn.state);
    assert_eq!((&*method, &input), ("rename", &json!({"session": ROOT, "path": "src/lamp.rs", "name": "light.rs"})));
    let keys = |value: &Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&input), keys(&example("rename")["request"]["body"]["input"]));

    does(&mut drawn, |_, _, tx| tx.resolve_popup_menu(Some("folder")));
    types(&mut drawn, "bulbs");
    let (_, method, input) = last(&drawn.state);
    assert_eq!((&*method, &input), ("folder", &json!({"path": "src", "name": "bulbs"})));

    does(&mut drawn, |_, _, tx| tx.resolve_popup_menu(Some("trash")));
    let (ticket, method, input) = last(&drawn.state);
    assert_eq!((&*method, &input), ("delete", &json!({"path": "src/lamp.rs"})));
    let answer = Ok(example("delete")["response"]["body"]["output"].clone());
    drawn.update(|s, tx| hear(s, &Update::Display { ticket: Some(ticket), session: ROOT.into(), answer }, tx));
    drawn.frame(1.0 / 60.0);
    assert!(words(&mut drawn).contains("src/lamp.rs went to the trash."));
    click(&mut drawn, "delete-undo");
    let (_, method, input) = last(&drawn.state);
    assert_eq!((&*method, &input), ("back", &json!({"session": ROOT, "id": "2099-12-31-0a1b2c3d4e5f"})));

    does(&mut drawn, |_, _, tx| tx.resolve_popup_menu(Some("file")));
    types(&mut drawn, "door.rs");
    let write = drawn.state.done.iter().rposition(|done| match done {
        Done::Sent(Command::Write { path, text, from, .. }) => {
            path == "src/door.rs" && text.is_empty() && from.is_none()
        }
        _ => false,
    });
    let ticket = Ticket(write.expect("a new file, and never over another one") as u64 + 1);
    let why = Refusal::Changed("It is there.".into());
    drawn.update(|s, tx| hear(s, &Update::Refused { ticket, why }, tx));
    drawn.frame(1.0 / 60.0);
    assert!(words(&mut drawn).contains("There is a \u{201c}door.rs\u{201d} already."));
}

/// A file that got another name is read once more before its tab follows.
#[test]
fn that_a_file_is_gone_is_only_said_where_it_was() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    stage.part.files.gap();
    poll(&mut stage, &mut Tx::default());
    let read = stage.done.iter().rposition(|done| matches!(done, Done::Sent(Command::Read { .. }))).unwrap();
    let ticket = Ticket(read as u64 + 1);
    let refused = |why| Update::Refused { ticket, why };
    let gone = Refusal::NoFile { why: "There is no file src/lamp.rs.".into(), path: "src/lamp.rs".into() };
    assert!(shows_itself(&stage.part, &refused(gone)));
    assert!(!shows_itself(&stage.part, &refused(Refusal::Failed("The disk is broken.".into()))));
}

/// The old name would come back with what is still to be saved.
#[test]
fn a_file_with_something_unsaved_keeps_its_name() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    files::typed(&mut stage, &id("src/lamp.rs"), "Something new");
    let mut drawn = drawn(stage, (900.0, 600.0));
    for path in ["src/lamp.rs", "src"] {
        let (session, directory) = (ROOT.to_owned(), "/work/lighthouse".to_owned());
        let of = filing::Of { session, directory, path: path.into(), is_folder: path == "src" };
        drawn.update(|s, tx| filing::asks_for(s, of, filing::Names::Rename, [100.0, 100.0], tx));
        drawn.frame(1.0 / 60.0);
        drawn.frame(1.0 / 60.0);
        for key in [rune::Key::Text("x".into()), rune::Key::Enter] {
            drawn.key(KeyEvent { key, mods: rune::Mods::NONE });
            drawn.frame(1.0 / 60.0);
        }
        assert!(asked(&drawn.state).iter().all(|(method, _)| method != "rename"), "{path}");
    }
}

#[test]
fn the_files_stand_beside_a_file_only_where_there_is_room_and_until_they_are_folded() {
    let there = |drawn: &mut Runtime<Window>| words(drawn).contains("Find a file");
    let mut drawn = with_files();
    shows_it(&mut drawn, a("README.md"));
    assert!(there(&mut drawn));
    let width = |drawn: &mut Runtime<Window>| drawn.find(&browse::key(ROOT, 0)).map(|(middle, _)| 2.0 * middle);
    let before = width(&mut drawn).expect("the column");
    drawn.pointer_down(before + 0.5, 300.0);
    drawn.frame(1.0 / 60.0);
    drawn.pointer_move(before + 80.5, 300.0);
    drawn.frame(1.0 / 60.0);
    drawn.pointer_up(before + 80.5, 300.0);
    drawn.frame(1.0 / 60.0);
    drawn.frame(1.0 / 60.0);
    let after = width(&mut drawn).expect("the column");
    assert!(before == 220.0 && (after - 300.0).abs() < 0.5, "{before} {after}");
    drawn.set_viewport((420.0, 600.0), 1.0);
    drawn.frame(1.0 / 60.0);
    drawn.frame(1.0 / 60.0);
    assert!(!there(&mut drawn), "the file needs the room");
    drawn.set_viewport((900.0, 600.0), 1.0);
    drawn.frame(1.0 / 60.0);
    drawn.frame(1.0 / 60.0);
    assert!(there(&mut drawn));
    click(&mut drawn, "files-beside-0");
    drawn.frame(1.0 / 60.0);
    assert!(!there(&mut drawn));
    click(&mut drawn, "files-beside-0");
    drawn.frame(1.0 / 60.0);
    assert!(there(&mut drawn));
    // Whoever never looked at the files has only the file.
    assert!(!there(&mut self::drawn(one(Look::dark(), a("README.md")), (900.0, 600.0))));
}

/// The tab is there already, behind a file, and the column was folded.
#[test]
fn the_key_for_the_files_leads_into_the_tree() {
    let mut drawn = with_files();
    shows_it(&mut drawn, a("README.md"));
    click(&mut drawn, "files-beside-0");
    drawn.frame(1.0 / 60.0);
    drawn.update(|s, tx| _ = shortcuts::press(s, host::keys::FILES, None, tx));
    for _ in 0..3 {
        drawn.frame(1.0 / 60.0);
    }
    for key in [rune::Key::End, rune::Key::Enter] {
        drawn.key(KeyEvent { key, mods: rune::Mods::NONE });
        drawn.frame(1.0 / 60.0);
    }
    assert_eq!(opened(&drawn.state), ["README.md"]);
    assert!(drawn.state.part.browse.is_open);
}

#[test]
fn a_file_is_found_by_its_name() {
    let mut drawn = with_files();
    click(&mut drawn, "find-file-0");
    let finds = |s: &Window| {
        let all = s.done.iter().enumerate().filter_map(|(at, done)| match done {
            Done::Sent(Command::Find { words, .. }) => Some((Ticket(at as u64 + 1), words.clone())),
            _ => None,
        });
        all.collect::<Vec<_>>()
    };
    for letter in ["l", "a"] {
        drawn.key(KeyEvent { key: rune::Key::Text(letter.into()), mods: rune::Mods::NONE });
        drawn.frame(1.0 / 60.0);
        drawn.update(|s, tx| _ = poll(s, tx));
    }
    let asked = finds(&drawn.state);
    assert_eq!(asked.iter().map(|(_, words)| &**words).collect::<Vec<_>>(), ["l", "la"]);
    let answers = |drawn: &mut Runtime<Window>, ticket, paths: &[&str]| {
        let paths = paths.iter().map(|path| (*path).to_owned()).collect();
        drawn.update(|s, tx| hear(s, &Update::Found { ticket, paths }, tx));
        drawn.frame(1.0 / 60.0);
    };
    answers(&mut drawn, asked[1].0, &["src/lamp.rs"]);
    // The answer for fewer letters comes later.
    answers(&mut drawn, asked[0].0, &["docs/old.md"]);
    let says = words(&mut drawn);
    assert!(says.contains("lamp.rs") && !says.contains("old.md") && !says.contains("README.md"), "{says}");
    drawn.key(KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE });
    drawn.frame(1.0 / 60.0);
    assert_eq!(opened(&drawn.state), ["src/lamp.rs"]);
    drawn.key(KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
    drawn.frame(1.0 / 60.0);
    assert!(words(&mut drawn).contains("README.md"), "Escape shows all files again");
    click(&mut drawn, "find-file-0");
    for key in [rune::Key::Down, rune::Key::End, rune::Key::Enter] {
        drawn.key(KeyEvent { key, mods: rune::Mods::NONE });
        drawn.frame(1.0 / 60.0);
    }
    assert_eq!(opened(&drawn.state), ["src/lamp.rs", "README.md"], "the arrow leads from the field into the tree");
}

/// The words are those of `format/display/discard.json` and `back.json`.
#[test]
fn a_file_is_taken_back_only_after_a_second_click_and_undo_brings_it_again() {
    let example = |name: &str| -> Value {
        let path = format!("{}/../../format/display/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let sent = |s: &Window, wanted: &str| {
        let all = s.done.iter().enumerate().filter_map(|(at, done)| match done {
            Done::Sent(Command::Display { method, input, .. }) if method == wanted => {
                Some((Ticket(at as u64 + 1), input.clone()))
            }
            _ => None,
        });
        all.collect::<Vec<_>>()
    };
    let answers = |drawn: &mut Runtime<Window>, ticket, answer| {
        drawn.update(|s, tx| hear(s, &Update::Display { ticket: Some(ticket), session: ROOT.into(), answer }, tx));
        drawn.frame(1.0 / 60.0);
    };
    let looks = |s: &Window| s.done.iter().filter(|done| matches!(done, Done::Sent(Command::Changes { .. }))).count();
    let mut drawn = drawn(shows(Look::dark(), &[&[(changes(), true)]]), LONE);
    click(&mut drawn, "discard-src/lamp.rs");
    drawn.frame(1.0 / 60.0);
    assert!(sent(&drawn.state, "discard").is_empty(), "it asks first");
    click(&mut drawn, "discard-no");
    drawn.frame(1.0 / 60.0);
    assert!(drawn.find("discard-yes-src/lamp.rs").is_none());

    click(&mut drawn, "discard-src/lamp.rs");
    drawn.frame(1.0 / 60.0);
    click(&mut drawn, "discard-yes-src/lamp.rs");
    let [(ticket, input)] = &sent(&drawn.state, "discard")[..] else { panic!("one question") };
    assert_eq!(*input, example("discard")["request"]["body"]["input"]);
    let before = looks(&drawn.state);
    answers(&mut drawn, *ticket, Ok(example("discard")["response"]["body"]["output"].clone()));
    assert!(words(&mut drawn).contains("src/lamp.rs is as in the last commit again."));
    drawn.update(|s, tx| _ = poll(s, tx));
    assert_eq!(looks(&drawn.state), before + 1, "the changes are read again at once");

    click(&mut drawn, "discard-undo");
    let [(ticket, input)] = &sent(&drawn.state, "back")[..] else { panic!("one question") };
    assert_eq!(*input, json!({ "session": ROOT, "id": "2099-12-31-0a1b2c3d4e5f" }));
    let why = "\"src/lamp.rs\" was changed since. What was there before is in /work/lighthouse/.projectile/trash.";
    answers(&mut drawn, *ticket, Err(types::agents::DisplayRefusal::Refused(why.into())));
    assert!(words(&mut drawn).contains("was changed since"));
}

#[test]
fn what_is_not_saved_yet_is_not_discarded() {
    let mut stage = shows(Look::dark(), &[&[(changes(), true), (a("src/lamp.rs"), false)]]);
    let id = id("src/lamp.rs");
    arrives(&mut stage, "src/lamp.rs", b"fn lamp() {}\n", "1");
    files::typed(&mut stage, &id, "Something new");
    let mut drawn = drawn(stage, LONE);
    click(&mut drawn, "discard-src/lamp.rs");
    drawn.frame(1.0 / 60.0);
    click(&mut drawn, "discard-yes-src/lamp.rs");
    drawn.frame(1.0 / 60.0);
    assert!(asked(&drawn.state).iter().all(|(method, _)| method != "discard"));
    assert!(words(&mut drawn).contains("src/lamp.rs isn't saved yet."));
}

/// Since the main branch a change can be committed, and the project's Git knows nothing of a repository inside.
#[test]
fn only_what_is_not_committed_in_the_project_itself_is_discarded() {
    let change = |path: &str, change| types::Change { path: path.into(), change, added: 0, removed: 0, patch: None };
    let bell = types::ChangeKind::Repository { changed: Some(1) };
    let all = [change("bell/", bell), change("gone.md", types::ChangeKind::Deleted)];
    for since in [Since::LastCommit, Since::MainBranch] {
        let mut stage = one(Look::dark(), Item::Changes { since });
        let id = changes::Id::Since("/work/lighthouse".into(), since);
        changes::came(&mut stage, &id, &all);
        changes::toggle(&mut stage, &id, "bell/");
        changes::came_inside(&mut stage, &id, "bell/", Ok(&[change("bell/ring.md", types::ChangeKind::Modified)]));
        let drawn = drawn(stage, LONE);
        let there = |key: &str| drawn.find(key).is_some();
        assert!(there("open-bell/ring.md") && !there("discard-bell/ring.md") && !there("discard-bell/"));
        assert_eq!((there("discard-gone.md"), there("open-gone.md")), (since == Since::LastCommit, false));
    }
}

#[test]
fn a_click_shows_what_changed_in_a_repository_inside() {
    let sent = |s: &Window, is: fn(&Command) -> bool| {
        let all = s.done.iter().enumerate().filter(|(_, done)| matches!(done, Done::Sent(command) if is(command)));
        all.map(|(at, _)| Ticket(at as u64 + 1)).collect::<Vec<_>>()
    };
    let looks = |s: &Window| sent(s, |command| matches!(command, Command::Within { path, .. } if path == "bell/"));
    let hears = |drawn: &mut Runtime<Window>, update: Update| {
        drawn.update(|s, tx| hear(s, &update, tx));
        drawn.frame(1.0 / 60.0);
        drawn.frame(1.0 / 60.0);
    };
    let change = |path: &str, change, patch: Option<&str>| {
        let patch = patch.map(str::to_owned);
        types::Change { path: path.into(), change, added: 1, removed: 0, patch }
    };
    let bell = change("bell/", types::ChangeKind::Repository { changed: Some(1) }, None);
    let all = vec![types::Change { added: 0, ..bell }, change("a.md", types::ChangeKind::Added, None)];
    let again = |drawn: &mut Runtime<Window>| {
        drawn.update(|s, tx| {
            s.clock += 60.0;
            poll(s, tx);
        });
        let ticket = *sent(&drawn.state, |command| matches!(command, Command::Changes { .. })).last().unwrap();
        hears(drawn, Update::Changes { ticket, changes: all.clone() });
    };
    let mut drawn = drawn(shows(Look::dark(), &[&[(changes(), true)]]), LONE);
    again(&mut drawn);
    let says = words(&mut drawn);
    assert!(says.contains("A repository of its own, with 1 changed file") && !says.contains("Empty file"), "{says}");
    assert!(looks(&drawn.state).is_empty(), "nobody asked for it");

    click(&mut drawn, "inside-bell/");
    let [first] = looks(&drawn.state)[..] else { panic!("one question") };
    let ring =
        |text: &str| vec![change("bell/ring.md", types::ChangeKind::Added, Some(&format!("@@ -0,0 +1 @@\n+{text}\n")))];
    hears(&mut drawn, Update::Changes { ticket: first, changes: ring("Dong") });
    let says = words(&mut drawn);
    assert!(says.contains("bell/ring.md") && says.contains("Dong"), "{says}");
    let id = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    assert_eq!(drawn.state.part.changes.counts(&id), Some((1, 0)), "only what changed in the project");

    // It stays open, and is looked at again with the project.
    again(&mut drawn);
    let [_, second] = looks(&drawn.state)[..] else { panic!("another question") };
    assert!(words(&mut drawn).contains("Dong"), "until the answer comes");
    let why = Refusal::Failed("There is no repository in bell/ any more.".into());
    hears(&mut drawn, Update::Refused { ticket: second, why });
    let says = words(&mut drawn);
    assert!(says.contains("There is no repository in bell/ any more.") && !says.contains("Dong"), "{says}");

    again(&mut drawn);
    click(&mut drawn, "inside-bell/");
    let last = *looks(&drawn.state).last().unwrap();
    hears(&mut drawn, Update::Changes { ticket: last, changes: ring("Ding") });
    assert!(!words(&mut drawn).contains("Ding"), "the user closed it before the answer");

    // Closed and opened again before the first answer: that one is too old.
    click(&mut drawn, "inside-bell/");
    let old = *looks(&drawn.state).last().unwrap();
    drawn.frame(1.0 / 60.0);
    click(&mut drawn, "inside-bell/");
    drawn.frame(1.0 / 60.0);
    click(&mut drawn, "inside-bell/");
    let new = *looks(&drawn.state).last().unwrap();
    assert_ne!(old, new);
    hears(&mut drawn, Update::Changes { ticket: new, changes: ring("Dang") });
    hears(&mut drawn, Update::Changes { ticket: old, changes: ring("Ding") });
    let says = words(&mut drawn);
    assert!(says.contains("Dang") && !says.contains("Ding"), "{says}");
}

/// Nothing but the click starts it, and the changes are asked for at once then.
#[test]
fn a_click_starts_git_where_there_is_none() {
    let sent = |s: &Window, is: fn(&Command) -> bool| {
        let found = s.done.iter().rposition(|done| matches!(done, Done::Sent(command) if is(command)));
        found.map(|at| Ticket(at as u64 + 1))
    };
    let start = |s: &Window| sent(s, |command| matches!(command, Command::StartGit { .. }));
    let look = |s: &Window| sent(s, |command| matches!(command, Command::Changes { .. })).unwrap();
    let hears = |drawn: &mut Runtime<Window>, update: Update| {
        drawn.update(|s, tx| hear(s, &update, tx));
        drawn.frame(1.0 / 60.0);
    };
    let none = |ticket| Update::Refused { ticket, why: Refusal::NoRepository("The folder has no Git.".into()) };
    let mut drawn = drawn(shows(Look::dark(), &[&[(changes(), true)]]), LONE);
    let later = |drawn: &mut Runtime<Window>| {
        drawn.update(|s, tx| {
            s.clock += 60.0;
            poll(s, tx);
        });
    };
    later(&mut drawn);
    let first = look(&drawn.state);
    hears(&mut drawn, none(first));
    assert!(words(&mut drawn).contains("This folder has no Git, so changes can't be shown"));
    assert_eq!(start(&drawn.state), None);
    let id = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    assert_eq!(drawn.state.part.changes.counts(&id), None, "no number says how much changed");

    click(&mut drawn, "start-git");
    drawn.frame(1.0 / 60.0);
    let ticket = start(&drawn.state).expect("the click");
    assert!(words(&mut drawn).contains("Starting Git…"));
    hears(&mut drawn, Update::Refused { ticket, why: Refusal::Failed("The disk is full.".into()) });
    let says = words(&mut drawn);
    assert!(says.lines().any(|line| line == "Git didn't start: The disk is full."), "{says}");

    click(&mut drawn, "start-git");
    let again = start(&drawn.state).unwrap();
    assert_ne!(again, ticket);
    later(&mut drawn);
    let before = look(&drawn.state);
    hears(&mut drawn, Update::Done(again));
    // What was asked before that is out of date.
    hears(&mut drawn, none(before));
    assert!(!words(&mut drawn).contains("has no Git"));
    drawn.update(|s, tx| _ = poll(s, tx));
    let after = look(&drawn.state);
    assert_ne!(after, before, "it looks again at once");
    hears(&mut drawn, Update::Changes { ticket: after, changes: Vec::new() });
    assert!(words(&mut drawn).contains("Nothing changed"));
}

/// Nobody tells the window what the user does in their own editor or in a terminal.
#[test]
fn what_changed_is_asked_for_again_while_it_is_on_screen_and_when_it_is_opened() {
    let count = |s: &Window| s.done.iter().filter(|done| matches!(done, Done::Sent(Command::Changes { .. }))).count();
    let after = |s: &mut Window, seconds: f64| {
        s.clock += seconds;
        poll(s, &mut Tx::default());
        count(s)
    };
    let answers = |s: &mut Window, added: u32| {
        let last = s.done.iter().rposition(|done| matches!(done, Done::Sent(Command::Changes { .. }))).unwrap();
        let change = types::Change {
            path: "note.rs".into(),
            change: types::ChangeKind::Modified,
            added,
            removed: 0,
            patch: None,
        };
        let changes = vec![change];
        hear(s, &Update::Changes { ticket: Ticket(last as u64 + 1), changes }, &mut Tx::default());
    };
    for mut stage in [shows(Look::dark(), &[]), shows(Look::dark(), &[&[(changes(), true)]])] {
        assert_eq!(count(&stage), 1);
        assert_eq!(after(&mut stage, 4.0), 1);
        assert_eq!(after(&mut stage, 2.0), 2);
        assert_eq!(after(&mut stage, 60.0), 2, "it has no answer yet");
        answers(&mut stage, 7);
        // It took a minute, so it rests for ten.
        assert_eq!(after(&mut stage, 500.0), 2);
        assert!(words(&mut drawn(stage, LONE)).contains('7'));
    }
    // The first click doesn't wait for that.
    let mut stage = shows(Look::dark(), &[]);
    show(&mut stage, ROOT, changes(), Beside::Tab, &mut Tx::default());
    assert_eq!(after(&mut stage, 0.0), 2);
    // Nobody sees them.
    let mut stage = shows(Look::dark(), &[&[(a("docs/guide.md"), true)]]);
    assert_eq!(after(&mut stage, 60.0), 0);
}

/// Nobody asked for it, so nobody hears that it didn't work.
#[test]
fn what_the_rows_say_is_asked_once_and_quietly() {
    let mut stage = shows(Look::dark(), &[]);
    let count = |s: &Window| {
        let is = |done: &&Done| matches!(done, Done::Sent(Command::Changes { .. } | Command::Terminals { .. }));
        s.done.iter().filter(is).count()
    };
    assert_eq!(count(&stage), 2);
    poll(&mut stage, &mut Tx::default());
    assert_eq!(count(&stage), 2);
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    let from = stage.done.len();
    poll(&mut stage, &mut Tx::default());
    let asked: Vec<u64> = (from as u64 + 1..=stage.done.len() as u64).collect();
    assert_eq!(count(&stage), 4);
    let refused = |ticket| Update::Refused { ticket: Ticket(ticket), why: Refusal::Failed("no Git here".into()) };
    let quiet = asked.iter().filter(|ticket| shows_itself(&stage.part, &refused(**ticket)));
    assert_eq!(quiet.count(), 2);
    // With something open and "+" closed, nobody sees the rows. The key for the terminal needs to know once which one runs.
    let mut closed = shows(Look::dark(), &[&[(a("docs/guide.md"), true)]]);
    assert_eq!(count(&closed), 1);
    closed.clock += 60.0;
    poll(&mut closed, &mut Tx::default());
    assert_eq!(count(&closed), 1);
}

#[test]
fn a_broken_connection_to_a_terminal_can_be_made_again_by_hand() {
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    poll(&mut stage, &mut Tx::default());
    term::break_off(&mut stage, "pty_1");
    let mut drawn = drawn(stage, LONE);
    assert!(words(&mut drawn).contains("The connection to it broke: Terminal disconnected"));
    drawn.state.done.clear();
    click(&mut drawn, "terminal-again");
    drawn.update(|s, tx| {
        poll(s, tx);
    });
    drawn.frame(1.0 / 60.0);
    assert!(drawn.find("terminal-again").is_none(), "it is attached to again");
    assert!(drawn.state.done.contains(&Done::Sent(Command::Terminals { session: ROOT.into() })));
}

#[test]
fn the_address_of_a_pop_up_is_not_kept() {
    let mut stage = shows(Look::dark(), &[]);
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    let kept = |stage: &Window| kept_as(stage, PART).to_string();
    let mine = Item::Web { address: "https://example.org/mine".into(), profile: Profile::User };
    show(&mut stage, ROOT, mine, Beside::Tab, &mut Tx::default());
    web::opened(&mut stage, ROOT, "https://example.org/back?code=4711".into(), Profile::User);
    // The answers aren't here yet, so nobody knows which tabs there are. That way, nothing else can be why it's gone.
    stage.part.canvases.forget(ROOT);
    assert!(kept(&stage).contains("https://example.org/mine"));
    assert!(!kept(&stage).contains("4711"), "{}", kept(&stage));
}

/// What `stage` keeps for the next window under this name.
fn kept_as(stage: &Window, part: &str) -> serde_json::Value {
    let mut kept = to_keep(stage).into_iter().filter(|(name, _)| *name == part);
    kept.next().unwrap_or_else(|| panic!("nothing is kept as {part}")).1
}

#[test]
fn a_window_that_never_had_a_connection_leaves_what_was_kept() {
    assert_eq!(to_keep(&shows(Look::dark(), &[])), []);
}

#[test]
fn what_cannot_be_read_stays_and_what_is_typed_now_is_kept_beside_it() {
    let next = |before: &[(&str, serde_json::Value)]| {
        let mut stage = one(Look::dark(), a("src/lamp.rs"));
        before.iter().for_each(|(part, kept)| stage.keep(part, kept.clone()));
        hear(&mut stage, &Update::Connected, &mut Tx::default());
        stage
    };
    let odd = json!({"unsaved": "odd"});
    let mut stage = next(&[(PART, odd.clone())]);
    let says = |stage: &Window, words: &str| {
        stage.done.iter().any(|done| matches!(done, Done::Said(said) if said.contains(words)))
    };
    assert!(says(&stage, "can't be read, so it stays"));
    files::typed(&mut stage, &id("src/lamp.rs"), "my words");
    let names = |stage: &Window| to_keep(stage).into_iter().map(|(part, _)| part).collect::<Vec<_>>();
    assert_eq!(names(&stage), [BESIDE], "the odd one isn't touched");
    let beside = kept_as(&stage, BESIDE);
    assert_eq!(beside["unsaved"][0]["text"], "my words");
    // The next window takes it in, whether the first place can be read by then or not.
    for (first, places) in [(odd.clone(), vec![BESIDE]), (json!(null), vec![PART, BESIDE])] {
        let next = next(&[(PART, first), (BESIDE, beside.clone())]);
        assert_eq!(names(&next), places);
        assert_eq!(kept_as(&next, places[0])["unsaved"].as_array().unwrap().len(), 1);
    }
    // Both places have something of the same file.
    let left = |text: &str| json!([{"directory": "/work/lighthouse", "path": "src/lamp.rs", "text": text, "base": "a\n", "version": "1"}]);
    let first = json!({"unsaved": left("a\nof the first\n"), "pages": {}});
    let both = next(&[(PART, first), (BESIDE, json!({"unsaved": left("a\nof the second\n"), "pages": {}}))]);
    let kept = kept_as(&both, PART)["unsaved"].to_string();
    assert!(kept.contains("of the first") && kept.contains("of the second"), "{kept}");
    let stage = next(&[(PART, odd.clone()), (BESIDE, odd)]);
    assert!(names(&stage).is_empty() && says(&stage, "can't be kept"));
}

#[test]
fn the_next_window_shows_pages_where_they_were_last() {
    let page = |address: &str| Item::Web { address: address.into(), profile: Profile::Agents };
    let first = "https://example.org/a";
    let mut stage = shows(Look::dark(), &[&[(page(first), true), (page("page-1"), false), (page("page-2"), false)]]);
    let opened = |address: &str, passing| Mine { session: ROOT.into(), address: address.into(), passing };
    stage.part.mine.0.insert("page-1".into(), opened("https://example.org/mine", false));
    stage.part.mine.0.insert("page-2".into(), opened("https://example.org/pop-up", true));
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    for (tab, item, to) in [
        ("0", first, "https://example.org/b?room=2#lamp"),
        ("1", "page-1", "https://example.org/mine/2"),
        ("2", "page-2", "https://example.org/pop-up/2"),
        // Where a sign-in comes back to, and what is no address of the web, isn't kept.
        ("0", first, "https://example.org/back?state=1&code=4711"),
        ("0", first, "https://example.org/back#access_token=4711"),
        ("0", first, "https://example.org/b?apiKey=4711"),
        ("0", first, "about:blank"),
    ] {
        stage.part.went(ROOT, tab, item, to);
    }
    let kept = kept_as(&stage, PART);
    assert!(!kept.to_string().contains("4711") && !kept.to_string().contains("pop-up"), "{kept}");
    let mut next = shows(Look::dark(), &[&[(page(first), true), (page("page-1"), false)]]);
    next.keep(PART, kept);
    hear(&mut next, &Update::Connected, &mut Tx::default());
    assert_eq!(next.part.stands_at(ROOT, "0", first), Some("https://example.org/b?room=2#lamp"));
    assert_eq!(next.part.stands_at(ROOT, "1", "page-1"), Some("https://example.org/mine/2"));
    // An agent puts another page on the tab, and that one counts. Back at its first address, nothing is kept.
    assert_eq!(next.part.stands_at(ROOT, "0", "https://example.org/c"), Some("https://example.org/c"));
    next.part.went(ROOT, "0", first, first);
    assert_eq!(kept_as(&next, PART)["moved"].as_array().unwrap().len(), 1);
}

/// It never came to its end, where a window keeps what is left.
#[test]
fn the_pages_of_a_window_that_was_killed_are_there_in_the_next() {
    let page = |address: &str| Item::Web { address: address.into(), profile: Profile::User };
    let tabs: &[&[(Item, bool)]] = &[&[(page("page-1"), true), (page("page-2"), false)]];
    let mut stage = shows(Look::dark(), tabs);
    let typed = json!({"unsaved": [], "comments": [], "pages": {}, "of a newer version": 1});
    stage.keep(PART, typed);
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    let opened = |address: &str, passing| Mine { session: ROOT.into(), address: address.into(), passing };
    stage.part.mine.0.insert("page-1".into(), opened("https://example.org/mine", false));
    stage.part.mine.0.insert("page-2".into(), opened("https://example.org/pop-up?code=4711", true));
    // Typed or pasted by the user, on the display of a conversation that isn't read yet.
    let long = format!("https://example.org/a?state=4711{}&room=2", "a".repeat(40));
    let user_pass = "https://example.org/a?user_pass=4711";
    let secret = ["https://example.org/a?token=4711", user_pass, "https://me:4711@example.org/", &long];
    for (name, address) in ["page-3", "page-4", "page-5", "page-6"].into_iter().zip(secret) {
        stage.part.mine.0.insert(name.into(), Mine { session: "ses_other".into(), ..opened(address, false) });
    }
    let mut stage = drawn(stage, LONE);
    stage.update(|s, tx| _ = poll(s, tx));
    stage.update(|s, _| s.part.went(ROOT, "0", "page-1", "https://example.org/mine/2"));
    stage.update(|s, tx| _ = poll(s, tx));
    let kept = stage.state.kept(PART).unwrap().clone();
    assert!(!kept.to_string().contains("4711"), "{kept}");
    assert_eq!(kept["of a newer version"], 1);
    // Without the part that lets somebody in, it is still a page to go back to.
    assert_eq!(kept["pages"]["page-5"]["address"], "https://example.org/");
    assert_eq!(kept["pages"]["page-6"]["address"], "https://example.org/a?room=2");
    let mut next = shows(Look::dark(), tabs);
    next.keep(PART, kept);
    hear(&mut next, &Update::Connected, &mut Tx::default());
    assert_eq!(next.part.stands_at(ROOT, "0", "page-1"), Some("https://example.org/mine/2"));
    // Closed, nobody finds it in the file any more.
    stage.update(|s, _| s.part.canvases = shows(Look::dark(), &[&[(page("page-2"), true)]]).part.canvases);
    stage.update(|s, tx| _ = poll(s, tx));
    let kept = stage.state.kept(PART).unwrap().to_string();
    assert!(!kept.contains("example.org/mine"), "{kept}");
}

#[test]
fn what_was_typed_in_a_deleted_file_is_found_and_decided() {
    let writes = |s: &Window| s.done.iter().filter(|done| matches!(done, Done::Sent(Command::Write { .. }))).count();
    for (button, written) in [("file-again", 1), ("file-discard", 0)] {
        let mut page = drawn(deleted(Look::dark()), LONE);
        click(&mut page, "open-left-docs/night.md");
        page.update(|s, tx| {
            s.now += 60_000;
            poll(s, tx);
        });
        let says = words(&mut page);
        assert!(says.contains("This file was deleted") && says.contains("The lamp is lit at eight"), "{says}");
        assert_eq!(writes(&page.state), 0, "not by itself");
        click(&mut page, button);
        page.update(|s, tx| {
            poll(s, tx);
        });
        assert!(!words(&mut page).contains("This file was deleted"));
        assert_eq!(writes(&page.state), written, "{button}");
        assert_eq!(words(&mut page).contains("The lamp is lit at eight"), written == 1);
    }
    // What another window left of it isn't discarded with it.
    let mut stage = deleted(Look::dark());
    let left = |text: &str| json!([{"directory": "/work/lighthouse", "path": "docs/night.md", "text": text, "base": "", "version": "1"}]);
    stage.part.files.restore(serde_json::from_value(left("theirs")).unwrap(), 0);
    let mut page = drawn(stage, LONE);
    click(&mut page, "open-left-docs/night.md");
    click(&mut page, "file-discard");
    assert_eq!(page.state.part.files.to_keep().len(), 1);
}

#[test]
fn code_that_is_longer_than_its_room_scrolls() {
    // To the lines that somebody named, by itself.
    let mut named =
        drawn(one(Look::dark(), Item::File { path: "src/lamp.rs".into(), lines: Some((23, 24)) }), (740.0, 300.0));
    for _ in 0..10 {
        named.update(|s, tx| {
            poll(s, tx);
        });
        named.frame(1.0 / 60.0);
    }
    let top = |page: &Runtime<Window>| page.state.part.files.top(&id("src/lamp.rs"));
    // And with the wheel.
    let mut wheeled = drawn(one(Look::dark(), a("src/lamp.rs")), (740.0, 300.0));
    let first = top(&wheeled);
    assert!(top(&named) < first, "{} {first}", top(&named));
    wheeled.wheel(300.0, 200.0, -120.0);
    for _ in 0..30 {
        wheeled.frame(1.0 / 60.0);
    }
    assert!(top(&wheeled) < first, "the wheel moves it");
    // And with the caret.
    let mut typed = drawn(one(Look::dark(), a("src/lamp.rs")), (740.0, 300.0));
    typed.pointer_down(300.0, 200.0);
    typed.pointer_up(300.0, 200.0);
    for _ in 0..25 {
        typed.key(KeyEvent { key: rune::Key::Down, mods: rune::Mods::NONE });
        typed.frame(1.0 / 60.0);
    }
    assert!(top(&typed) < first, "the caret stays in view");
}

#[test]
fn below_a_short_text_is_still_the_text() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    arrives(&mut stage, "src/lamp.rs", b"use lamp;", "2");
    let mut short = drawn(stage, LONE);
    short.pointer_down(300.0, 700.0);
    short.pointer_up(300.0, 700.0);
    short.frame(1.0 / 60.0);
    short.key(KeyEvent { key: rune::Key::Text("x".into()), mods: rune::Mods::NONE });
    short.frame(1.0 / 60.0);
    let text = short.state.part.files.page(&id("src/lamp.rs")).expect("it is here").0;
    assert_eq!(text, "use lamp;x");
}

#[test]
fn what_can_be_opened_scrolls_and_begins_with_what_is_not_saved() {
    let mut page = drawn(deleted(Look::dark()), (740.0, 220.0));
    let height = |page: &Runtime<Window>, key: &str| page.find(key).unwrap_or_else(|| panic!("{key} is there")).1;
    assert!((80.0..220.0).contains(&height(&page, "open-left-docs/night.md")));
    assert!(height(&page, "display-plus") < 80.0, "the tabs stay");
    let last = "trash";
    assert!(height(&page, last) > 220.0, "there is more than has room");
    for _ in 0..30 {
        page.wheel(300.0, 180.0, -120.0);
        page.frame(1.0 / 60.0);
    }
    assert!(height(&page, last) < 220.0, "{}", height(&page, last));
    // With room, it leaves some to what is shown.
    let page = drawn(deleted(Look::dark()), LONE);
    let sheet = page.elements().into_iter().find(|one| one.path.ends_with("display-sheet")).expect("it is open").rect;
    assert!(sheet[1] + sheet[3] < LONE.1 / 2.0, "{sheet:?}");
}

#[test]
fn wide_tables_scroll_sideways() {
    let row = |cell: &str| (1..=30).map(|at| format!("{cell} {at}")).collect::<Vec<_>>();
    let csv = row("Lamp").join(",") + "\n" + &row("small").join(",");
    let bars = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
    let markdown = bars(row("Lamp")) + &bars(vec!["---".into(); 30]) + &bars(row("small"));
    for (path, content) in [("docs/rooms.csv", csv), ("docs/guide.md", markdown)] {
        let mut stage = one(Look::dark(), a(path));
        arrives(&mut stage, path, content.as_bytes(), "2");
        let mut page = drawn(stage, LONE);
        let across = |page: &Runtime<Window>| {
            let hit = page.accessibility_tree();
            let nodes: HashMap<_, _> = hit.nodes.iter().map(|(id, node)| (id, node)).collect();
            let above: HashMap<_, _> =
                hit.nodes.iter().flat_map(|(id, node)| node.children().iter().map(move |child| (child, id))).collect();
            let (id, node) =
                hit.nodes.iter().find(|(_, node)| node.label().or(node.value()) == Some("small 1")).expect(path);
            let around = std::iter::successors(Some(id), |id| above.get(id).copied());
            node.bounds().unwrap().x0 + around.filter_map(|id| Some(nodes[id].transform()?.as_coeffs()[4])).sum::<f64>()
        };
        let before = across(&page);
        let at = page.find(&format!("file-0-{path}")).expect("it is drawn");
        page.wheel_xy(at.0, 140.0, -300.0, 0.0);
        (0..30).for_each(|_| _ = page.frame(1.0 / 60.0));
        assert!(across(&page) < before - 100.0, "{path}: from {before} to {}", across(&page));
    }
}

#[test]
fn long_lines_of_code_in_a_document_scroll_to_their_end() {
    let line = (1..=60).map(|at| format!("step_{at}")).collect::<Vec<_>>().join(" + ");
    let mut stage = one(Look::dark(), a("docs/guide.md"));
    arrives(&mut stage, "docs/guide.md", format!("```rust\n{line}\n```\n").as_bytes(), "2");
    let mut page = drawn(stage, LONE);
    let across = |page: &Runtime<Window>| {
        let tree = page.accessibility_tree();
        let nodes: HashMap<_, _> = tree.nodes.iter().map(|(id, node)| (id, node)).collect();
        let above: HashMap<_, _> =
            tree.nodes.iter().flat_map(|(id, node)| node.children().iter().map(move |child| (child, id))).collect();
        let (id, node) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label().or(node.value()).is_some_and(|words| words.contains("step_60")))
            .expect("it is drawn");
        let around = std::iter::successors(Some(id), |id| above.get(id).copied());
        node.bounds().unwrap().x1 + around.filter_map(|id| Some(nodes[id].transform()?.as_coeffs()[4])).sum::<f64>()
    };
    let width = f64::from(LONE.0);
    assert!(across(&page) > width, "the line is longer than the display");
    for _ in 0..60 {
        page.wheel_xy(300.0, 118.0, -200.0, 0.0);
        page.frame(1.0 / 60.0);
    }
    (0..30).for_each(|_| _ = page.frame(1.0 / 60.0));
    assert!(across(&page) < width, "its end is at {}", across(&page));
}

#[test]
fn a_narrow_page_keeps_its_reason_whole() {
    for (width, below) in [(460.0, true), (740.0, false)] {
        let page = drawn(project_page(Look::dark()), (width, 700.0));
        let (button, line) = (page.find("web-may").unwrap(), page.find("web-refused").unwrap());
        assert_eq!(button.1 > line.1 + 5.0, below, "at {width}");
    }
}

#[test]
fn addresses_are_kept_without_what_lets_somebody_in() {
    let kept = |address: &str| without_secrets(&format!("https://example.org/{address}"));
    let same = [
        "",
        "a/b.html",
        "a?page=2&sort=name#part-3",
        "#/rooms?open=7",
        "a?q=%C5%BC%C3%B3%C5%82w",
        "a?",
        "a#a-long-heading-with-more-than-thirty-two-letters",
    ];
    for address in same {
        assert_eq!(kept(address), Some(format!("https://example.org/{address}")));
    }
    let long = "x".repeat(33);
    for (address, rest) in [
        (format!("a?q={long}"), "a"),
        (format!("a?q={long}&page=2"), "a?page=2"),
        (format!("a?page=2&q={long}#top"), "a?page=2#top"),
        (format!("a?{long}#top"), "a#top"),
        (format!("a;v={long}?page=2"), "a?page=2"),
        ("a?next=https%3A%2F%2Fb.example%2F%3Fx%3D1&page=2".to_owned(), "a?page=2"),
    ] {
        assert_eq!(kept(&address), Some(format!("https://example.org/{rest}")), "{address}");
    }
    for name in [
        "ticket",
        "otp",
        "pwd",
        "auth",
        "jwt",
        "assertion",
        "PHPSESSID",
        "hash",
        "magic",
        "code",
        "id_token",
        "apiKey",
        "c%6Fde",
        "user[password]",
        "X-Amz-Signature",
        "sessionid",
        "ASP.NET_SessionId",
        "clientsecret",
        "client_secret",
        "passcode",
        "pin",
        "credentials",
        "passphrase",
        "code_verifier",
        "invite",
    ] {
        for before in ["a?", "a?page=2&", "a#", "a;", "a#/b?"] {
            assert_eq!(kept(&format!("{before}{name}=1")), None, "{before}{name}");
        }
    }
    assert_eq!(kept("a;jsessionid=1?page=2"), None);
    assert_eq!(kept("a?next=%2Fin%3Ftoken%3D1&page=2").as_deref(), Some("https://example.org/a?page=2"));
    let named = without_secrets("https://me:lamp@example.org/@keeper?page=2");
    assert_eq!(named.as_deref(), Some("https://example.org/@keeper?page=2"));
    assert_eq!(kept("a?%zz=1"), None, "it can't be read");
}

#[test]
fn undo_goes_back_to_the_file_as_it_was_opened_and_no_further() {
    let mut page = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
    let key = |page: &mut Runtime<Window>, key: rune::Key, mods| {
        page.key(KeyEvent { key, mods });
        page.frame(1.0 / 60.0);
    };
    let text =
        |page: &Runtime<Window>| page.state.part.files.page(&id("src/lamp.rs")).expect("it is here").0.to_owned();
    let undo = |page: &mut Runtime<Window>| {
        key(page, rune::Key::Text("z".into()), rune::Mods { cmd: true, ctrl: true, ..rune::Mods::NONE })
    };
    let opened = text(&page);
    page.pointer_down(300.0, 300.0);
    page.pointer_up(300.0, 300.0);
    page.frame(1.0 / 60.0);
    undo(&mut page);
    assert_eq!(text(&page), opened, "nobody changed it");
    key(&mut page, rune::Key::Text("x".into()), rune::Mods::NONE);
    assert_ne!(text(&page), opened);
    (0..3).for_each(|_| undo(&mut page));
    assert_eq!(text(&page), opened);
}

#[test]
fn what_a_request_would_change_is_shown_and_stays_after_the_answer() {
    let asked = |s: &Window| {
        let asks = s.done.iter().filter(|done| matches!(done, Done::Sent(Command::AskedChange { .. })));
        asks.count()
    };
    let mut page = drawn(asked_change(Look::dark()), LONE);
    assert!(words(&mut page).contains("lamp.rs") && words(&mut page).contains("from_secs(12)"));
    // Nothing of it is asked for again: not after a while, and not with a new connection, when nobody may know it any more.
    let once = asked(&page.state);
    page.update(|s, tx| {
        hear(s, &Update::Connected, tx);
        poll(s, tx);
    });
    assert_eq!((once, asked(&page.state)), (1, 1));
    assert!(words(&mut page).contains("No longer waits for an answer"), "no such request is known");
    // The tab closes, and it isn't kept.
    let is_here = |s: &Window| {
        s.part.changes.counts(&changes::Id::Asked("per_first_lamp".into(), "src/lamp.rs".into())).is_some()
    };
    assert!(is_here(&page.state));
    page.update(|s, tx| {
        let empty = json!({"revision": 9, "next": 10, "front": 0, "ratio": 0.5, "sides": []});
        s.part.canvases.changed(ROOT, &empty).unwrap();
        poll(s, tx);
    });
    assert!(!is_here(&page.state));
}

#[test]
fn a_change_says_that_somebody_waits_for_the_answer() {
    let mut stage = asked_change(Look::dark());
    let request = types::Request {
        id: "per_first_lamp".into(),
        session: Some(ROOT.into()),
        directory: None,
        ask: types::Ask::Approval(types::Approval::default()),
    };
    stage.store.apply(Update::Asked(request));
    assert!(words(&mut drawn(stage, LONE)).contains("Waits for your answer"));
}

#[test]
fn a_change_that_nobody_knows_any_more_says_why() {
    let item = Item::Asked { request: "per_gone".into(), path: "a.md".into() };
    let mut stage = one(Look::dark(), item);
    let ticket = stage.done.iter().position(|done| matches!(done, Done::Sent(Command::AskedChange { .. })));
    let ticket = Ticket(ticket.expect("it is asked for") as u64 + 1);
    let why = Refusal::Failed("This request was answered already.".into());
    hear(&mut stage, &Update::Refused { ticket, why }, &mut Tx::default());
    let mut page = drawn(stage, LONE);
    let says = words(&mut page);
    assert!(says.contains("can't be shown") && says.contains("was answered already"), "{says}");
}

#[test]
fn without_the_plugin_the_dialog_has_the_change_and_offers_no_tab() {
    let mut stage = asked_change(Look::dark());
    let item = Item::Asked { request: "per_first_lamp".into(), path: "src/lamp.rs".into() };
    show(&mut stage, ROOT, item, Beside::Over, &mut Tx::default());
    let offers = |stage| {
        let page = &mut drawn(stage, (1240.0, 760.0));
        assert!(words(page).contains("from_secs(12)"));
        page.find("over-move").is_some()
    };
    let mut without = asked_change(Look::dark());
    without.part.over = stage.part.over.clone();
    without.part.canvases.gap();
    read(&mut without);
    let ticket = Some(Ticket(without.done.len() as u64));
    let answer = Err(types::agents::DisplayRefusal::NoPlugin);
    hear(&mut without, &Update::Display { ticket, session: ROOT.into(), answer }, &mut Tx::default());
    assert_eq!((offers(stage), offers(without)), (true, false));
}

#[test]
fn a_change_stays_while_only_the_dialog_has_it() {
    let mut stage = asked_change(Look::dark());
    let item = Item::Asked { request: "per_first_lamp".into(), path: "src/lamp.rs".into() };
    show(&mut stage, ROOT, item, Beside::Over, &mut Tx::default());
    let empty = json!({"revision": 9, "next": 10, "front": 0, "ratio": 0.5, "sides": []});
    stage.part.canvases.changed(ROOT, &empty).unwrap();
    poll(&mut stage, &mut Tx::default());
    let waits = |s: &Window| s.part.asked.values().any(|asked| matches!(asked, Asked::Changes(changes::Id::Asked(..))));
    assert!(!waits(&stage), "the answer named itself, and nothing waits for its ticket");
    assert!(words(&mut drawn(stage, LONE)).contains("from_secs(12)"));
}

/// It is in the message, so nobody is asked for it.
#[test]
fn a_picture_of_a_message_shows_without_the_plugin_or_a_file() {
    let mut stage = attached(Look::dark(), Some(map()));
    assert!(
        !stage.done.iter().any(|done| matches!(done, Done::Sent(Command::Read { path, .. }) if path.contains("Plan")))
    );
    stage.part.canvases.gap();
    read(&mut stage);
    let ticket = Some(Ticket(stage.done.len() as u64));
    let answer = Err(types::agents::DisplayRefusal::NoPlugin);
    hear(&mut stage, &Update::Display { ticket, session: ROOT.into(), answer }, &mut Tx::default());
    let mut page = drawn(stage, (1240.0, 760.0));
    assert!(page.find("picture").is_some() && words(&mut page).contains("Plan of the harbor.svg"));
    assert!(page.find("over-move").is_none(), "there is no tab for it");
    // It is forgotten with the dialog.
    click(&mut page, "over-close");
    page.update(|s, tx| {
        poll(s, tx);
    });
    assert!(page.state.part.attached.is_empty());
}

/// The arrows and the buttons go through the pictures of one message, and leave out its other files.
#[test]
fn several_pictures_of_a_message_can_be_gone_through() {
    assert!(drawn(attached(Look::dark(), Some(map())), LONE).find("picture-next").is_none(), "there is only one");
    let mut page = drawn(several(Look::dark()), (1240.0, 760.0));
    let at = |page: &Runtime<Window>| match &page.state.part.over {
        Some((_, Item::Attached { at, .. })) => *at,
        over => panic!("{over:?}"),
    };
    let press = |page: &mut Runtime<Window>, key| {
        page.key(KeyEvent { key, mods: rune::Mods::NONE });
        page.frame(1.0 / 60.0);
    };
    use rune::Key::{Left, Right};
    for (key, wanted) in [(Left, 0), (Right, 2), (Right, 3), (Right, 3), (Left, 2)] {
        press(&mut page, key);
        assert_eq!(at(&page), wanted);
    }
    assert!(words(&mut page).contains("2 of 3") && words(&mut page).contains("The pier.svg"), "{}", words(&mut page));
    click(&mut page, "picture-next");
    assert_eq!(at(&page), 3);
    let shown = words(&mut page);
    assert!(shown.contains("The lamp.svg") && !shown.contains("/work/lighthouse/The"), "{shown}");
    click(&mut page, "picture-back");
    assert_eq!(at(&page), 2);
}

/// It is in the text box and in no message, so nobody is asked for it, and no tab can have it.
#[test]
fn a_picture_that_is_not_sent_shows_in_the_dialog_alone() {
    let mut page = drawn(drafted(Look::dark(), 0), (1240.0, 760.0));
    let asked = page.state.done.len();
    let look = |page: &mut Runtime<Window>| {
        page.update(|s, tx| _ = poll(s, tx));
        page.state.part.attached.wait();
        page.update(|s, tx| _ = poll(s, tx));
        page.frame(1.0 / 60.0);
        words(page)
    };
    let shown = look(&mut page);
    assert!(shown.contains("lamp.png") && shown.contains("1 of 3"), "{shown}");
    let ([_, _, width, height], _) = page.presented("picture").expect("it is drawn");
    assert_eq!((width, height), (192.0, 192.0), "no larger than it is");
    assert!(page.find("over-close").is_some() && page.find("over-move").is_none());
    let press = |page: &mut Runtime<Window>, key| page.key(KeyEvent { key, mods: rune::Mods::NONE });
    press(&mut page, rune::Key::Right);
    let shown = look(&mut page);
    assert!(shown.contains("Plan of the harbor.svg") && shown.contains("2 of 3"), "{shown}");
    click(&mut page, "picture-next");
    let shown = look(&mut page);
    assert!(shown.contains("pier.png") && shown.contains("can't be read"), "it only says that it is one: {shown}");
    assert_eq!(page.state.done.len(), asked, "nothing is asked for");
    press(&mut page, rune::Key::Escape);
    (0..60).for_each(|_| _ = look(&mut page));
    assert!(page.state.part.over.is_none() && page.state.part.attached.is_empty() && page.find("over").is_none());

    // Another one than the first four isn't there.
    let shown = words(&mut drawn(drafted(Look::dark(), 4), (1240.0, 760.0)));
    assert!(shown.contains("isn't in the text box any more"), "{shown}");
}

/// It is in the message, so nothing is saved and nobody is asked for it.
#[test]
fn text_of_a_message_is_read_and_not_changed_and_a_pdf_goes_to_its_view() {
    let of = |name: &str, mime: &str, data: &[u8]| {
        let mut stage = attached(Look::dark(), Some(map()));
        let files = vec![Attachment { name: name.into(), mime: mime.into(), data: Some(kind::base64(data)) }];
        let message = types::UserMessage { id: "msg_plan".into(), files, ..Default::default() };
        let message = Box::new(types::Message::User(message));
        stage.part.over = None;
        poll(&mut stage, &mut Tx::default());
        stage.store.apply(Update::Message { session: ROOT.into(), message });
        let item = Item::Attached { session: ROOT.into(), message: "msg_plan".into(), step: None, at: 0 };
        show(&mut stage, ROOT, item, Beside::Over, &mut Tx::default());
        poll(&mut stage, &mut Tx::default());
        let mut page = drawn(stage, (1240.0, 760.0));
        page.frame(1.0 / 60.0);
        page
    };
    let mut page = of("costs.json", "application/json", b"{\"lamps\": 3}");
    let shown = words(&mut page);
    assert!(shown.contains("costs.json") && shown.contains("lamps"), "{shown}");
    let done = page.state.done.len();
    let edit = |page: &Runtime<Window>| page.state.part.attached.edit().expect("it is text").clone();
    let key = page.elements().iter().filter_map(|one| one.key.clone()).find(|key| key.starts_with("item-{"));
    click(&mut page, &format!("{}/scroll", key.expect("the text is drawn").trim_end_matches("/scroll")));
    page.frame(1.0 / 60.0);
    assert!(edit(&page).focused, "it can be selected and copied");
    page.key(KeyEvent { key: rune::Key::Text("no".into()), mods: rune::Mods::NONE });
    page.frame(1.0 / 60.0);
    assert_eq!((edit(&page).text.as_str(), page.state.done.len()), ("{\"lamps\": 3}", done));
    let shown = words(&mut of("costs.json", "application/json", &[0xff, 0xfe, 0]));
    assert!(shown.contains("It says that it is text, and isn't."), "{shown}");
    assert!(!shown.contains("can't see"), "{shown}");
    let turned = "lamp\nlook \u{202e}evil\u{202c}\n";
    let shown = words(&mut of("notes.txt", "text/plain", turned.as_bytes()));
    assert!(shown.contains("Characters that you can't see are on line 2."), "{shown}");
    let mut stage = attached(Look::dark(), Some("no base64!".into()));
    assert!(!poll(&mut stage, &mut Tx::default()), "it won't get better");
    assert!(words(&mut drawn(stage, (1240.0, 760.0))).contains("didn't come along whole"));
    // Scenes don't have that view, the window does.
    assert!(words(&mut of("plan", "application/pdf", b"%PDF-1.7")).contains("can't show PDFs"));
}

/// What was asked for before that may never come.
#[test]
fn the_messages_of_an_attached_file_are_asked_for_again_after_a_new_connection_or_by_hand() {
    let mut stage = shows(Look::dark(), &[]);
    let info = types::Session { id: "ses_away".into(), directory: "/work/lighthouse".into(), ..Default::default() };
    stage.store.apply(Update::Session(Box::new(info)));
    let item = Item::Attached { session: "ses_away".into(), message: "msg_plan".into(), step: None, at: 0 };
    show(&mut stage, ROOT, item, Beside::Over, &mut Tx::default());
    let asks = |stage: &mut Window| {
        poll(stage, &mut Tx::default());
        poll(stage, &mut Tx::default());
        let opens = |done: &&Done| matches!(done, Done::Sent(Command::Open { session, .. }) if session == "ses_away");
        stage.done.iter().filter(opens).count()
    };
    assert_eq!(asks(&mut stage), 1);
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    assert_eq!(asks(&mut stage), 2);
    let mut page = drawn(stage, (1240.0, 760.0));
    assert!(page.find("attached-again").is_none(), "it is still loading");
    page.update(|s, tx| {
        s.store.apply(Update::MessagesFailed { session: "ses_away".into(), why: "The pier is closed.".into() });
        poll(s, tx);
    });
    page.frame(1.0 / 60.0);
    assert!(words(&mut page).contains("The pier is closed."));
    click(&mut page, "attached-again");
    let again = Command::Reload { session: "ses_away".into() };
    assert_eq!(page.state.done.last(), Some(&Done::Sent(again)));
}

/// It is read in the background, mostly after the view was drawn without it. Nothing else may come that draws it again.
#[test]
fn a_picture_is_drawn_again_when_it_was_read() {
    let broken = || Some(kind::base64(b"no picture"));
    let of_a_message = |data| {
        let mut stage = attached(Look::dark(), Some(map()));
        let files = vec![Attachment { name: "Plan.svg".into(), mime: "image/svg+xml".into(), data }];
        let message = types::UserMessage { id: "msg_other".into(), files, ..Default::default() };
        let message = Box::new(types::Message::User(message));
        stage.store.apply(Update::Message { session: ROOT.into(), message });
        let item = Item::Attached { session: ROOT.into(), message: "msg_other".into(), step: None, at: 0 };
        show(&mut stage, ROOT, item, Beside::Over, &mut Tx::default());
        poll(&mut stage, &mut Tx::default());
        stage
    };
    let of_the_project = || {
        let mut stage = one(Look::dark(), a("docs/map.svg"));
        poll(&mut stage, &mut Tx::default());
        let id = ("/work/lighthouse".to_owned(), "docs/map.svg".to_owned());
        let file = Attachment { data: Some(map()), ..Attachment::default() };
        stage.part.files.arrived(&id, &file, "2", false, std::sync::Arc::new(|| {}));
        stage
    };
    for (stage, reads) in [(of_a_message(Some(map())), true), (of_a_message(broken()), false), (of_the_project(), true)]
    {
        let mut page = drawn(stage, (1240.0, 760.0));
        let polled = |page: &mut Runtime<Window>| {
            let mut again = false;
            page.update(|s, tx| again = poll(s, tx));
            again
        };
        page.state.part.attached.wait();
        page.state.part.files.wait();
        assert!(polled(&mut page), "it was read since the view was made");
        assert!(!polled(&mut page), "once is enough");
        page.frame(1.0 / 60.0);
        match page.presented("picture") {
            Some(([_, _, width, height], _)) => assert!(reads && width > 100.0 && height > 100.0, "{width}x{height}"),
            None => assert!(!reads && words(&mut page).contains("can't be read")),
        }
    }
}

#[test]
fn a_picture_that_cannot_be_shown_says_why() {
    let says = |stage: Window| words(&mut drawn(stage, (1240.0, 760.0)));
    let without = says(attached(Look::dark(), None));
    assert!(without.contains("can't be shown") && without.contains("Only its name"), "{without}");
    let broken = says(attached(Look::dark(), Some(kind::base64(b"no picture"))));
    assert!(broken.contains("can't be read"), "{broken}");
    // The conversation began anew without its older messages, and later they come.
    let mut stage = attached(Look::dark(), Some(map()));
    let messages = stage.store.talk(ROOT).unwrap().messages.clone();
    stage.part.over = None;
    poll(&mut stage, &mut Tx::default());
    stage.store.apply(Update::Messages { session: ROOT.into(), messages: Vec::new(), older: true });
    let item = Item::Attached { session: ROOT.into(), message: "msg_plan".into(), step: None, at: 0 };
    show(&mut stage, ROOT, item, Beside::Over, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    let mut page = drawn(stage, (1240.0, 760.0));
    let gone = words(&mut page);
    assert!(gone.contains("isn't loaded here"), "{gone}");
    page.update(move |s, tx| {
        s.store.apply(Update::Messages { session: ROOT.into(), messages, older: false });
        assert!(poll(s, tx), "it is drawn again");
    });
    page.frame(1.0 / 60.0);
    assert!(page.find("picture").is_some());
}

#[test]
fn a_move_is_told_by_what_the_server_sends() {
    let folder = "/work/lighthouse";
    let request = types::Request {
        id: "per_first_lamp".into(),
        session: Some(ROOT.into()),
        directory: None,
        ask: types::Ask::Approval(types::Approval::default()),
    };
    for (old, says) in [("src/old.rs", true), ("src/lamp.rs", false)] {
        let mut stage = asked_change(Look::dark());
        stage.store.apply(Update::Asked(request.clone()));
        let patch = format!("Index: {folder}/{old}\n===\n--- {folder}/{old}\n+++ {folder}/{old}\n{HUNKS}");
        let (request, path) = ("per_first_lamp".into(), "src/lamp.rs".into());
        hear(&mut stage, &Update::AskedChange { request, path, patch }, &mut Tx::default());
        let words = words(&mut drawn(stage, LONE));
        assert_eq!(words.contains("src/old.rs goes away"), says, "{words}");
        assert_eq!(words.contains("The file moves") || words.contains("its heading names"), says, "{words}");
    }
}

#[test]
fn what_the_harness_found_out_stays_after_the_answer() {
    let mut stage = asked_move(Look::dark());
    let id = "per_first_lamp".to_owned();
    let answered = Update::Answered(id.clone());
    stage.store.apply(answered.clone());
    hear(&mut stage, &answered, &mut Tx::default());
    assert!(stage.store.request(&id).is_none());
    let words = words(&mut drawn(stage, LONE));
    assert!(words.contains("src/old.rs is moved to src/lamp.rs."), "{words}");
    assert!(words.contains("src/lamp.rs is there already. Allowing replaces it."), "{words}");
    assert!(words.contains("No longer waits"), "{words}");
}

#[test]
fn what_cannot_be_read_is_told_above_the_change() {
    let mut page = asked_with(&format!("{HUNKS}rm -rf docs\n"), LONE);
    assert!(words(&mut page).contains("A part of this change can't be read here"));
}

#[test]
fn a_long_path_stands_there_whole() {
    let path = format!("{}lamp.rs", "a_long_folder/".repeat(12));
    let item = Item::Asked { request: "per_1".into(), path: path.clone() };
    let mut stage = one(Look::dark(), item);
    let asked = Update::AskedChange { request: "per_1".into(), path, patch: HUNKS.into() };
    hear(&mut stage, &asked, &mut Tx::default());
    let page = drawn(stage, (480.0, 600.0));
    let (right, _, height) = edges(&page, "a_long_folder/a_long_folder/");
    assert!(right <= 480.0 && height > 30.0, "{right} {height}");
}

/// Shows the change `patch` in a display of this size.
fn asked_with(patch: &str, size: (f32, f32)) -> Runtime<Window> {
    let mut stage = asked_change(Look::dark());
    let (request, path) = ("per_first_lamp".into(), "src/lamp.rs".into());
    hear(&mut stage, &Update::AskedChange { request, path, patch: patch.into() }, &mut Tx::default());
    let mut page = drawn(stage, size);
    (0..4).for_each(|_| _ = page.frame(1.0 / 60.0));
    page
}

/// The right and the lower edge in the window of the text with `words`, and how high it is.
fn edges(page: &Runtime<Window>, words: &str) -> (f64, f64, f64) {
    let tree = page.accessibility_tree();
    let nodes: HashMap<_, _> = tree.nodes.iter().map(|(id, node)| (id, node)).collect();
    let above: HashMap<_, _> =
        tree.nodes.iter().flat_map(|(id, node)| node.children().iter().map(move |child| (child, id))).collect();
    let mut texts = tree.nodes.iter().filter(|(_, node)| node.children().is_empty());
    let shows = texts.find(|(_, node)| node.label().or(node.value()).is_some_and(|text| text.contains(words)));
    let (id, node) = shows.unwrap_or_else(|| panic!("{words} is drawn"));
    let around: Vec<_> = std::iter::successors(Some(id), |id| above.get(id).copied()).collect();
    let moved = |at: usize| around.iter().filter_map(|id| Some(nodes[id].transform()?.as_coeffs()[at])).sum::<f64>();
    let bounds = node.bounds().expect("it has a place");
    (bounds.x1 + moved(4), bounds.y1 + moved(5), bounds.y1 - bounds.y0)
}

#[test]
fn no_part_of_a_line_is_out_of_sight() {
    for width in [320.0, 480.0, 900.0] {
        // Far to the right, and behind something without a place to break the line.
        let unbroken = [("x".repeat(200), 200.0), ("/".repeat(200), 200.0), ("漢".repeat(150), 150.0)];
        for (between, letters) in unbroken.into_iter().chain([(" ".repeat(200), 0.0), ("\t".repeat(80), 0.0)]) {
            let page = asked_with(&format!("@@ -1 +1 @@\n-a\n+echo new{between};rm -rf ~/work\n"), (width, 600.0));
            let (right, _, height) = edges(&page, "rm -rf");
            assert!(right <= f64::from(width) + 1.0, "at {width}: it ends at {right}");
            // A word that is cut at the edge takes less room than its letters need.
            let rows = (letters * 7.0 / f64::from(width)).floor().max(1.0);
            assert!(height >= rows * 18.0, "at {width}: {height} high for {rows} rows of {between}");
        }
    }
}

#[test]
fn large_line_numbers_take_their_room() {
    // Whatever the length of the word, Rune draws it only where it has room for it.
    for (line, width) in [(9, 480.0), (50_000, 480.0), (5_000_000, 480.0), (5_000_000, 700.0)] {
        for letters in 30..90 {
            let mut page =
                asked_with(&format!("@@ -{line} +{line} @@\n-a\n+{}\n", "x".repeat(letters)), (width, 400.0));
            let gutter = 2.0 * 8.0 * f64::from(line.to_string().len() as u32) + 30.0;
            let (_, _, height) = edges(&page, &"x".repeat(letters));
            let fits = gutter + letters as f64 * 7.8 <= f64::from(width);
            // Ours has the sign behind the number, and breaks where it must.
            let ours = words(&mut page).lines().any(|words| words == format!("{line} +"));
            assert!(fits || height > 30.0 || ours, "{letters} letters in line {line} at {width}");
        }
    }
}

#[test]
fn a_line_that_rune_would_cut_is_whole_or_says_so() {
    let line = "let a = 1; ".repeat(800);
    let mut page = asked_with(&format!("@@ -1 +1 @@\n-a\n+{line}the end\n"), LONE);
    assert!(words(&mut page).contains("the end"));
    for _ in 0..80 {
        page.wheel(300.0, 400.0, -200.0);
        page.frame(1.0 / 60.0);
    }
    (0..40).for_each(|_| _ = page.frame(1.0 / 60.0));
    assert!(edges(&page, "the end").1 <= f64::from(LONE.1), "it can be reached");
    let mut page = asked_with(&format!("@@ -1 +1 @@\n-a\n+{}the end\n", line.repeat(4)), LONE);
    let says = words(&mut page);
    assert!(says.contains("One line is too long to be shown whole") && says.contains("more characters of this line"));
}

#[test]
fn a_very_large_change_draws_what_is_on_screen() {
    let lines: String = (1..=60_000).map(|at| format!("+const STEP_{at}: u32 = {at};\n")).collect();
    let mut stage = asked_change(Look::dark());
    let (request, path) = ("per_first_lamp".into(), "src/lamp.rs".into());
    let patch = format!("@@ -0,0 +1,60000 @@\n{lines}");
    hear(&mut stage, &Update::AskedChange { request, path, patch }, &mut Tx::default());
    let mut page = drawn(stage, LONE);
    page.wheel(300.0, 400.0, -2000.0);
    (0..10).for_each(|_| _ = page.frame(1.0 / 60.0));
    let drawn = words(&mut page).matches("const STEP_").count();
    assert!((10..1_000).contains(&drawn), "{drawn} lines");
}

/// Every view of something long gets to its end, by the wheel alone.
#[test]
fn each_kind_of_long_thing_scrolls_to_its_end() {
    let long = |line: &dyn Fn(u32) -> String| (1..=80).map(line).collect::<String>() + &line(81).replace("81", "last");
    let markdown = long(&|at| format!("Room {at}\n\n"));
    let table = "Room,Lamp\n".to_owned() + &long(&|at| format!("Room {at},small\n"));
    let changes_of = |s: &mut Window| {
        let patch = "@@ -0,0 +1,81 @@\n".to_owned() + &long(&|at| format!("+Room {at}\n"));
        let change = types::Change {
            path: "docs/harbor.md".into(),
            change: types::ChangeKind::Added,
            added: 81,
            removed: 0,
            patch: Some(patch),
        };
        s.part.changes.arrived(
            &changes::Id::Since("/work/lighthouse".into(), Since::LastCommit),
            &[change],
            &(std::sync::Arc::new(|| {}) as _),
        );
    };
    let folder_of = |s: &mut Window| {
        let entry = |at: u32| types::agents::Entry { path: format!("room-{at:02}"), folder: false };
        let entries: Vec<_> =
            (1..=80).map(entry).chain([types::agents::Entry { path: "zz-last".into(), folder: false }]).collect();
        s.part.folders.gap();
        poll(s, &mut Tx::default());
        s.part.folders.listed(&("/work/lighthouse".into(), String::new()), &entries);
    };
    type Fill<'a> = &'a dyn Fn(&mut Window);
    let cases: [(Item, Fill); 4] = [
        (a("docs/guide.md"), &|s| arrives(s, "docs/guide.md", markdown.as_bytes(), "2")),
        (a("docs/rooms.csv"), &|s| arrives(s, "docs/rooms.csv", table.as_bytes(), "2")),
        (changes(), &changes_of),
        (Item::Folder { path: String::new() }, &folder_of),
    ];
    for (item, fill) in cases {
        let mut stage = one(Look::dark(), item.clone());
        fill(&mut stage);
        let mut page = drawn(stage, (740.0, 300.0));
        // Whether the last line is whole inside the window.
        let ends = |page: &Runtime<Window>| {
            let tree = page.accessibility_tree();
            let nodes: HashMap<_, _> = tree.nodes.iter().map(|(id, node)| (id, node)).collect();
            let above: HashMap<_, _> =
                tree.nodes.iter().flat_map(|(id, node)| node.children().iter().map(move |child| (child, id))).collect();
            let mut last = tree.nodes.iter().filter(|(_, node)| {
                node.label().or(node.value()).is_some_and(|words| words.trim_end().ends_with("last"))
            });
            last.any(|(id, node)| {
                // Each says where it stands in the one around it.
                let around = std::iter::successors(Some(id), |id| above.get(id).copied());
                let down: f64 = around.filter_map(|id| Some(nodes[id].transform()?.as_coeffs()[5])).sum();
                node.bounds().is_some_and(|at| at.y0 + down > 0.0 && at.y1 + down <= 300.0)
            })
        };
        assert!(!ends(&page), "{item:?} is longer than the window");
        for _ in 0..80 {
            page.wheel(300.0, 200.0, -120.0);
            page.frame(1.0 / 60.0);
        }
        (0..60).for_each(|_| _ = page.frame(1.0 / 60.0));
        assert!(ends(&page), "{item:?} gets to its end: {}", words(&mut page));
    }
}

/// OpenCode's terminals hold back all input until they were told a size.
#[test]
fn a_terminal_is_told_its_size_when_it_opens() {
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    stage.part.terminals = Default::default();
    stage.part.rooms.insert("terminal-pty_1".into(), [1100.0, 700.0]);
    poll(&mut stage, &mut Tx::default());
    let start = std::time::Instant::now();
    while term::columns(&stage, "pty_1") <= 100 {
        assert!(start.elapsed().as_secs() < 10, "it has {} columns", term::columns(&stage, "pty_1"));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_tab_answers_while_another_still_comes() {
    for less in [false, true] {
        let mut drawn = drawn(guide(Look::dark()), LONE);
        drawn.set_system_reduced_motion(less);
        let next = json!({"id": "9", "item": a("src/lamp.rs"), "by": "agent", "shown": 2});
        let tab = |id: &str, item: Item| json!({"id": id, "item": item, "by": "agent", "shown": 1});
        let tabs = json!([tab("0", a("docs/guide.md")), tab("2", changes()), next]);
        let canvas =
            json!({"revision": 2, "next": 10, "front": 0, "ratio": 0.5, "sides": [{"open": "9", "tabs": tabs}]});
        drawn.update(|s, _| s.part.canvases.changed(ROOT, &canvas).unwrap());
        for _ in 0..4 {
            drawn.frame(1.0 / 60.0);
        }
        assert!(drawn.find("tab-9").is_some(), "it is on its way");
        click(&mut drawn, "tab-2");
        assert_eq!(drawn.state.part.canvases.get(ROOT).unwrap().sides[0].open, "2", "with less motion: {less}");
        assert_eq!(asked(&drawn.state).last().unwrap().0, "open");
        let busy = (0..600).take_while(|_| drawn.frame(1.0 / 60.0)).count();
        assert!(busy < 300, "it comes to rest");
    }
}

/// Where `link` in the guide leads with these settings.
fn follows(link: &str, web: WebLinks, file: FileLinks, other: bool) -> Window {
    let mut stage = guide(Look::dark());
    (stage.settings.web_links, stage.settings.file_links) = (web, file);
    stage.done.clear();
    follow(&mut stage, ROOT, link, Some("docs/guide.md"), other, &mut Tx::default());
    stage
}

#[test]
fn links_open_where_the_settings_say() {
    let page = "https://example.org/lamps";
    // In the built-in browser, or in the user's own. Ctrl does the other once.
    for (web, other, inside) in [
        (WebLinks::Display, false, true),
        (WebLinks::Display, true, false),
        (WebLinks::Browser, false, false),
        (WebLinks::Browser, true, true),
    ] {
        let stage = follows(page, web, FileLinks::Dialog, other);
        if inside {
            // The user clicked it, so it opens with the user's sign-ins.
            let (method, input) = &asked(&stage)[0];
            let name = input["item"]["address"].as_str().unwrap();
            assert_eq!((&**method, &input["item"]["profile"]), ("show", &json!("user")));
            assert_eq!(stage.part.mine.address(name), Some(page));
        } else {
            assert_eq!(stage.done, [Done::Followed(page.to_owned(), true)]);
        }
    }
    // Without the built-in browser, all go to the user's own.
    for (web, other) in [(WebLinks::Display, false), (WebLinks::Browser, true)] {
        let mut stage = guide(Look::dark());
        stage.settings.web_links = web;
        stage.part.web.fail();
        stage.done.clear();
        follow(&mut stage, ROOT, page, None, other, &mut Tx::default());
        assert_eq!(stage.done, [Done::Followed(page.to_owned(), true)]);
    }
    let mail = follows("mailto:keeper@example.org", WebLinks::Display, FileLinks::Dialog, false);
    assert_eq!(mail.done, [Done::Followed("mailto:keeper@example.org".to_owned(), true)]);
    // Out of a document on the display as a tab beside it, whatever the setting says.
    let rooms = Item::File { path: "docs/rooms.csv".into(), lines: Some((2, 2)) };
    for file in [FileLinks::Dialog, FileLinks::Display] {
        let tab = follows("rooms.csv:2", WebLinks::Display, file, false);
        assert_eq!(asked(&tab)[0].1["item"], serde_json::to_value(&rooms).unwrap());
        assert!(tab.part.over.is_none());
    }
    // Out of a message, or a document in the dialog, over the window, so the display stays as it is.
    for (in_file, link) in [(None, "docs/rooms.csv:2"), (Some("docs/guide.md"), "rooms.csv:2")] {
        let mut stage = guide(Look::dark());
        stage.settings.file_links = FileLinks::Dialog;
        stage.part.over = in_file.map(|path| (ROOT.to_owned(), a(path)));
        stage.done.clear();
        follow(&mut stage, ROOT, link, in_file, false, &mut Tx::default());
        assert_eq!((stage.part.over.as_ref().map(|(_, item)| item), stage.done.len()), (Some(&rooms), 0));
    }
    // Anywhere else is refused, and said.
    let out = follows("file:///etc/passwd", WebLinks::Display, FileLinks::Dialog, false);
    assert!(matches!(&out.done[..], [Done::Said(why)] if why.contains("/etc/passwd")));
}

#[test]
fn the_dialog_hands_its_file_to_the_display() {
    let mut drawn = drawn(dialog(Look::dark()), (1240.0, 760.0));
    assert!(drawn.find("over").is_some());
    click(&mut drawn, "over-move");
    assert!(drawn.state.part.over.is_none());
    let (method, input) = asked(&drawn.state).pop().unwrap();
    assert_eq!((&*method, &input["item"]["path"]), ("show", &json!("docs/rooms.csv")));

    drawn.update(|s, tx| show(s, ROOT, a("docs/rooms.csv"), Beside::Over, tx));
    drawn.frame(1.0 / 60.0);
    click(&mut drawn, "over-close");
    assert!(drawn.state.part.over.is_none());
}

/// The numbers of tabs begin anew in every conversation, and the dialog has none.
#[test]
fn a_view_of_another_part_knows_which_project_its_file_is_of() {
    let mut stage = one(Look::dark(), a("a.tide"));
    let file = Attachment { data: Some(kind::base64(b"low")), ..Attachment::default() };
    stage.part.files.arrived(&id("a.tide"), &file, "1", true, std::sync::Arc::new(|| {}));
    let mut drawn = drawn(stage, LONE);
    assert!(drawn.find("file-0-a.tide-view-/work/lighthouse").is_some());
    drawn.update(|s, tx| show(s, ROOT, a("a.tide"), Beside::Over, tx));
    drawn.frame(1.0 / 60.0);
    assert!(drawn.find("file-over-a.tide-view-/work/lighthouse").is_some());
}

/// The keyboard may still be in the text box.
#[test]
fn escape_closes_a_comment_wherever_the_keyboard_is() {
    for inside in [true, false] {
        let mut drawn = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
        drawn.update(|s, tx| comment::begin(s, ROOT, "src/lamp.rs", (6, 6), tx));
        drawn.frame(1.0 / 60.0);
        if inside {
            click(&mut drawn, "comment-words");
        } else {
            drawn.update(|_, tx| tx.blur());
        }
        drawn.frame(1.0 / 60.0);
        drawn.key(KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
        drawn.frame(1.0 / 60.0);
        assert!(drawn.state.part.comments.is_empty(), "{inside}");
    }
}

/// Nothing else says that lines can be commented on.
#[test]
fn a_plus_beside_the_line_under_the_pointer_begins_a_comment() {
    let mut drawn = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
    let layout = drawn.state.part.files.layout(&id("src/lamp.rs"));
    let [left, top, ..] = layout.text_rect().unwrap();
    let row = layout.visual_row_for_line_col(8, 0).unwrap();
    let middle = top + row.y + row.height / 2.0;
    let pointed = |drawn: &Runtime<Window>| drawn.state.part.files.pointed(&id("src/lamp.rs"));
    // Over the text, and over the numbers too, where the plus is.
    for x in [left + 40.0, left - 20.0] {
        drawn.pointer_move(x, middle);
        drawn.frame(1.0 / 60.0);
        assert_eq!(pointed(&drawn), Some(8), "at {x}");
    }
    drawn.pointer_move(left - 45.0, middle);
    drawn.frame(1.0 / 60.0);
    drawn.pointer_down(left - 45.0, middle);
    drawn.pointer_up(left - 45.0, middle);
    drawn.frame(1.0 / 60.0);
    assert_eq!(drawn.state.part.comments.of(ROOT).map(|comment| comment.lines), Some((9, 9)));
    drawn.pointer_move(left, 5.0);
    drawn.frame(1.0 / 60.0);
    assert_eq!(pointed(&drawn), None);
}

/// Words are thrown away by a click and by nothing else.
#[test]
fn escape_leaves_the_words_of_a_comment() {
    let mut drawn = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
    drawn.update(|s, tx| comment::begin(s, ROOT, "src/lamp.rs", (6, 6), tx));
    drawn.frame(1.0 / 60.0);
    click(&mut drawn, "comment-words");
    drawn.key(KeyEvent { key: rune::Key::Text("Make it 15.".into()), mods: rune::Mods::NONE });
    for _ in 0..2 {
        drawn.frame(1.0 / 60.0);
        drawn.key(KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
    }
    drawn.frame(1.0 / 60.0);
    let words =
        |drawn: &Runtime<Window>| drawn.state.part.comments.of(ROOT).map(|comment| comment.words.text.to_string());
    assert_eq!(words(&drawn).as_deref(), Some("Make it 15."));
    click(&mut drawn, "comment-leave");
    assert_eq!(words(&drawn), None);
}

/// In a file and in the changes, whoever writes sees what it is about.
#[test]
fn a_comment_stands_below_its_line() {
    let gap = |drawn: &mut Runtime<Window>, line: f32| {
        for _ in 0..30 {
            drawn.frame(1.0 / 60.0);
        }
        // The button is in the first row of the box, and this is its middle.
        drawn.find("comment-leave").expect("the box is there").1 - line
    };
    let mut file = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
    file.update(|s, tx| comment::begin(s, ROOT, "src/lamp.rs", (4, 6), tx));
    let layout = file.state.part.files.layout(&id("src/lamp.rs"));
    let line = layout.text_rect().unwrap()[1] + layout.y_for_line_col(6, 0).unwrap();
    let below = gap(&mut file, line);
    assert!((15.0..40.0).contains(&below), "{below} below line 6");

    let mut changed = drawn(one(Look::dark(), Item::Changes { since: Since::LastCommit }), LONE);
    let change = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    for old in [false, true] {
        changed.update(|s, tx| comment::begin_on(s, ROOT, "src/lamp.rs", (6, 6), old, tx));
        gap(&mut changed, 0.0);
        let under: Vec<_> = changed.state.part.changes.state(&change).annotations().iter().map(|at| at.at).collect();
        assert_eq!(
            under.iter().map(|at| (at.side == rune_kit::diff::Side::Old, at.line)).collect::<Vec<_>>(),
            [(old, 6)]
        );
    }
    // A file that isn't among the changes: the box is at the end then, and not gone.
    changed.update(|s, tx| comment::begin(s, ROOT, "docs/other.md", (3, 3), tx));
    gap(&mut changed, 0.0);
    assert!(changed.state.part.changes.state(&change).annotations().is_empty());
}

#[test]
fn comments_collect_in_the_text_box_and_nothing_is_sent() {
    let mut drawn = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
    drawn.state.done.clear();
    for (lines, words) in [((6, 6), "Make it 15."), ((20, 16), "Is this needed?")] {
        drawn.update(|s, tx| comment::begin(s, ROOT, "src/lamp.rs", lines, tx));
        drawn.frame(1.0 / 60.0);
        click(&mut drawn, "comment-words");
        drawn.key(KeyEvent { key: rune::Key::Text(words.to_owned()), mods: rune::Mods::NONE });
        click(&mut drawn, "comment-add");
    }
    let comment = |lines, text: &str| {
        Done::Inserted(ROOT.into(), Insert::Comment { path: "src/lamp.rs".into(), lines, text: text.into() })
    };
    assert_eq!(drawn.state.done, [comment((6, 6), "Make it 15."), comment((16, 20), "Is this needed?")]);
}

#[test]
fn what_the_user_types_is_written_over_the_version_it_came_from() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    let text = LAMP.replace("from_secs(12)", "from_secs(15)");
    files::typed(&mut stage, &id("src/lamp.rs"), &text);
    stage.done.clear();
    poll(&mut stage, &mut Tx::default());
    let (method, input) = &asked(&stage)[0];
    assert_eq!((&**method, input["until"].as_i64()), ("typing", Some(stage.now + QUIET)), "agents wait at once");
    stage.now += 1_000;
    stage.done.clear();
    poll(&mut stage, &mut Tx::default());
    let write = Command::Write {
        directory: "/work/lighthouse".into(),
        path: "src/lamp.rs".into(),
        text: text.clone(),
        from: Some("1".into()),
    };
    assert_eq!(stage.done, [Done::Sent(write)]);

    // An agent was faster, and changed another line.
    let ticket = Ticket(stage.done.len() as u64);
    let refused = Update::Refused { ticket, why: Refusal::Changed("Somebody changed it.".into()) };
    hear(&mut stage, &refused, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    let theirs = kind::base64(LAMP.replace("lit: bool", "on: bool").as_bytes());
    let file = Attachment { data: Some(theirs), ..Attachment::default() };
    let arrived = Update::File { ticket: Ticket(stage.done.len() as u64), file, version: "2".into() };
    hear(&mut stage, &arrived, &mut Tx::default());
    stage.now += 1_000;
    poll(&mut stage, &mut Tx::default());
    let both = text.replace("lit: bool", "on: bool");
    let last = stage.done.iter().rev().find_map(|done| match done {
        Done::Sent(Command::Write { text, from, .. }) => Some((text.clone(), from.clone())),
        _ => None,
    });
    assert_eq!(last, Some((both, Some("2".into()))));
}

#[test]
fn the_user_is_asked_about_a_line_that_both_changed() {
    let mut drawn = drawn(clash(Look::dark()), LONE);
    // Nobody knows who it was: an agent, another program, or the user themselves.
    assert!(words(&mut drawn).contains("The lines you changed also changed in the file, to this:"));
    // Not blind: the agent's lines are there. The user's are in the file.
    assert!(words(&mut drawn).contains("const TURN: Duration = Duration::from_secs(20);"));
    click(&mut drawn, "keep-both");
    let (text, _) = drawn.state.part.files.page(&id("src/lamp.rs")).unwrap();
    assert!(text.contains("from_secs(15)") && text.contains("from_secs(20)"), "{text}");
    assert!(drawn.find("file-question").is_none());
}

/// With the tree beside a file there is little room for it.
#[test]
fn a_question_about_a_file_has_room_for_its_words_and_its_answers() {
    type Asks = (fn(Look) -> Window, &'static str, &'static [&'static str]);
    let asks: [Asks; 2] = [
        (clash, "The lines you changed", &["Keep both", "Keep mine", "Take the file's"]),
        (deleted_over, "This file was deleted.", &["Make it again", "Discard"]),
    ];
    for (stage, question, answers) in asks {
        for width in [240.0, 320.0, 480.0, 740.0] {
            let drawn = drawn(stage(Look::dark()), (width, 860.0));
            let tree = drawn.accessibility_tree();
            // The words themselves stand behind the whole question, which has them as its name.
            let place = |words: &str| {
                let node = tree
                    .nodes
                    .iter()
                    .map(|(_, node)| node)
                    .rfind(|node| node.value().or(node.label()).is_some_and(|said| said.starts_with(words)));
                node.and_then(|node| node.bounds()).unwrap_or_else(|| panic!("{words} at {width}"))
            };
            let asks = place(question);
            assert!(asks.x1 - asks.x0 >= 120.0, "at {width} the words have only {asks:?}");
            for answer in answers {
                let at = place(answer);
                assert!(at.x0 >= 0.0 && at.x1 <= f64::from(width), "{answer} at {width} is outside: {at:?}");
                let apart = at.x0 >= asks.x1 || at.x1 <= asks.x0 || at.y0 >= asks.y1 || at.y1 <= asks.y0;
                assert!(apart, "{answer} at {width} covers the words: {at:?} {asks:?}");
            }
        }
    }
}

fn arrives(stage: &mut Window, path: &str, content: &[u8], version: &str) {
    let file = Attachment { data: Some(kind::base64(content)), ..Attachment::default() };
    stage.part.files.arrived(&id(path), &file, version, false, std::sync::Arc::new(|| {}));
}

#[test]
fn a_display_that_is_not_loaded_says_nothing_about_its_files() {
    let mut stage = split(Look::dark());
    let files = |paths: &[&str]| vec![(ROOT.to_owned(), Some(paths.iter().map(|path| id(path)).collect::<Vec<_>>()))];
    assert_eq!(shown(&stage), files(&["docs/guide.md", "docs/rooms.csv", "src/lamp.rs"]));
    show(&mut stage, ROOT, a("docs/map.svg"), Beside::Over, &mut Tx::default());
    assert_eq!(shown(&stage)[0].1.as_ref().unwrap().last(), Some(&id("docs/map.svg")), "the dialog counts too");
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    assert_eq!(shown(&stage), [(ROOT.to_owned(), None)], "nobody knows what changed meanwhile");
    assert_eq!(forget(&mut stage, ROOT), []);
    assert_eq!(shown(&stage), []);
}

#[test]
fn a_link_in_a_page_of_this_app_goes_where_the_users_links_go() {
    let own = "http://127.0.0.1:4000/secret/board";
    let follows = |link: &str| {
        let mut stage = guide(Look::dark());
        stage.done.clear();
        web::own_link(&mut stage, own, link, &mut Tx::default());
        stage.done
    };
    for link in ["https://example.org/a", "mailto:keeper@example.org"] {
        assert_eq!(follows(link), [Done::Followed(link.to_owned(), false)]);
    }
    for link in ["file:///etc/passwd", "vscode://file/x", "docs/a.md", own, "HTTP://localhost:4000/secret/other"] {
        assert!(matches!(&follows(link)[..], [Done::Said(words)] if !words.contains("secret")), "{link}");
    }
}

#[test]
fn agents_stop_waiting_when_nobody_sees_the_question_any_more() {
    let mut stage = clash(Look::dark());
    poll(&mut stage, &mut Tx::default());
    let until = |stage: &Window| {
        let calls = asked(stage).into_iter().rev();
        calls.filter(|(method, _)| method == "typing").find_map(|(_, input)| input["until"].as_i64()).unwrap()
    };
    stage.now += QUIET;
    poll(&mut stage, &mut Tx::default());
    assert_eq!(until(&stage), stage.now + QUIET, "somebody sees it");
    let sides = json!([{"open": "9", "tabs": [{"id": "9", "item": changes(), "by": "user", "shown": 2}]}]);
    let canvas = json!({"revision": 9, "next": 10, "front": 0, "ratio": 0.5, "sides": sides});
    stage.part.canvases.changed(ROOT, &canvas).unwrap();
    stage.now += QUIET;
    poll(&mut stage, &mut Tx::default());
    assert_eq!(until(&stage), 0, "the file is free");
}

#[test]
fn a_window_that_closes_does_not_wait_for_the_text_to_rest() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    files::typed(&mut stage, &id("src/lamp.rs"), "my words");
    poll(&mut stage, &mut Tx::default());
    let writes = |stage: &Window| stage.done.iter().any(|done| matches!(done, Done::Sent(Command::Write { .. })));
    assert!(!writes(&stage), "it rests first");
    quit(&mut stage, &mut Tx::default());
    assert!(writes(&stage));
    assert_eq!(saving(&stage), ["src/lamp.rs"]);
}

#[test]
fn a_dialog_that_closes_over_unsaved_text_says_so() {
    let mut stage = clash(Look::dark());
    let file = a("src/lamp.rs");
    show(&mut stage, ROOT, file.clone(), Beside::Over, &mut Tx::default());
    let says = |stage: &Window| {
        stage.done.iter().any(|done| matches!(done, Done::Said(words) if words.contains("isn't saved")))
    };
    // Going on in a tab doesn't close it.
    show(&mut stage, ROOT, file.clone(), Beside::Tab, &mut Tx::default());
    assert!(!says(&stage));
    show(&mut stage, ROOT, file, Beside::Over, &mut Tx::default());
    let escape = KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE };
    assert!(key(&mut stage, &escape, &mut Tx::default()));
    assert!(says(&stage));
}

#[test]
fn changes_with_hidden_characters_say_so_and_the_words_wrap() {
    let mut stage = one(Look::dark(), changes());
    let patch = Some("@@ -1 +1 @@\n-a\n+b\u{202e}\n".to_owned());
    let change = Change { path: "src/lamp.rs".into(), change: ChangeKind::Modified, added: 1, removed: 1, patch };
    stage.part.changes.arrived(
        &changes::Id::Since("/work/lighthouse".to_owned(), Since::LastCommit),
        &[change],
        &(std::sync::Arc::new(|| {}) as _),
    );
    let mut drawn = drawn(stage, (480.0, 700.0));
    let says = words(&mut drawn);
    assert!(says.contains("Characters that you can't see are on line 1 of src/lamp.rs."), "{says}");
    let (x, y) = drawn.find("warning").unwrap();
    // Its middle is lower than that of a single line would be.
    let top = look::size::HEADING + look::size::ROW + look::space::XS;
    assert!(x < 480.0 && y > top + look::text::SMALL.line_px(), "{y}");
}

#[test]
fn a_file_with_hidden_characters_says_so() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    arrives(&mut stage, "src/lamp.rs", "let a = 1;\nlet b = \"\u{202e}\";\n".as_bytes(), "2");
    let words = words(&mut drawn(stage, LONE));
    assert!(words.contains("Characters that you can't see are on line 2."), "{words}");
}

#[test]
fn typed_text_stays_when_its_file_stops_being_text() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    files::typed(&mut stage, &id("src/lamp.rs"), "my words");
    arrives(&mut stage, "src/lamp.rs", &[0, 159, 146], "2");
    stage.now += 10_000;
    stage.done.clear();
    poll(&mut stage, &mut Tx::default());
    assert!(!stage.done.iter().any(|done| matches!(done, Done::Sent(Command::Write { .. }))), "nothing is overwritten");
    let mut drawn = drawn(stage, LONE);
    let words = words(&mut drawn);
    assert!(words.contains("my words") && words.contains("isn't text any more"), "{words}");
}

#[test]
fn a_sign_that_no_text_has_stays_out_of_a_paste_and_shuts_no_file() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    let place = id("src/lamp.rs");
    files::typed(&mut stage, &place, "żół\0w\0 and more");
    let words = |stage: &Window| stage.part.files.page(&place).unwrap().0.to_owned();
    assert_eq!(words(&stage), "żółw and more");
    // It never was there, so a paste is one step.
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    arrives(&mut stage, "src/lamp.rs", b"first", "2");
    files::typed(&mut stage, &place, "first typed");
    files::typed(&mut stage, &place, "first typed a\0b\0c");
    assert_eq!(words(&stage), "first typed abc");
    for wanted in ["first typed", "first"] {
        files::undone(&mut stage, &place);
        assert_eq!(words(&stage), wanted);
    }
    // A program has put one into the file. It opens, and what is there already stays until the user takes it out.
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    arrives(&mut stage, "src/lamp.rs", b"one\0two\n", "2");
    assert_eq!(words(&stage), "one\0two\n");
    files::typed(&mut stage, &place, "one\0two\nthr\0ee");
    assert_eq!(words(&stage), "one\0two\nthree");
    files::typed(&mut stage, &place, "onetwo\nthree");
    assert_eq!(words(&stage), "onetwo\nthree");
    files::undone(&mut stage, &place);
    assert_eq!(words(&stage), "one\0two\nthree", "taking it out can be taken back");
    for (bytes, is_text) in
        [(&b"a\0b"[..], true), (b"\0\x01", false), (b"P\0K\0\0", false), (b"\xff\xfe", false), (b"", true)]
    {
        assert_eq!(kind::text(bytes).is_some(), is_text, "{bytes:?}");
    }
}

#[test]
fn a_save_that_goes_on_failing_is_said_once_and_ends_when_there_is_room() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    files::typed(&mut stage, &id("src/lamp.rs"), "my words");
    stage.now += 2_000;
    let why = |ticket| Update::Refused { ticket, why: Refusal::Failed("There is no room.".into()) };
    let is_write = |done: &Done| matches!(done, Done::Sent(Command::Write { .. }));
    let mut writes = 0;
    let mut quiet = Vec::new();
    for _ in 0..3 {
        poll(&mut stage, &mut Tx::default());
        let write = Ticket(stage.done.iter().rposition(is_write).expect("it is saved") as u64 + 1);
        assert_eq!(stage.done.iter().filter(|done| is_write(done)).count(), writes + 1);
        writes += 1;
        quiet.push(shows_itself(&stage.part, &why(write)));
        hear(&mut stage, &why(write), &mut Tx::default());
        // It is read again, and is as it was.
        poll(&mut stage, &mut Tx::default());
        arrives(&mut stage, "src/lamp.rs", LAMP.as_bytes(), "1");
        poll(&mut stage, &mut Tx::default());
        assert_eq!(stage.done.iter().filter(|done| is_write(done)).count(), writes, "not at once again");
        assert_eq!(stage.part.files.stuck(&id("src/lamp.rs")), Some("There is no room."));
        stage.now += 15_000;
    }
    assert_eq!(quiet, [false, true, true]);
}

#[test]
fn a_tab_that_closes_with_unsaved_text_says_so_and_the_next_window_offers_it_again() {
    let mut stage = clash(Look::dark());
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    let mut drawn = drawn(stage, LONE);
    drawn.state.done.clear();
    click(&mut drawn, "close-0");
    let said = drawn.state.done.iter().find_map(|done| match done {
        Done::Said(words) => Some(words.clone()),
        _ => None,
    });
    assert!(said.is_some_and(|said| said.contains("What you typed in src/lamp.rs isn't saved")));

    // The next window reads the file. An agent's line is still another one, so the user has to decide.
    let kept = kept_as(&drawn.state, PART);
    let offers = |theirs: String| {
        let mut next = shows(Look::dark(), &[]);
        next.keep(PART, kept.clone());
        next.done.clear();
        hear(&mut next, &Update::Connected, &mut Tx::default());
        poll(&mut next, &mut Tx::default());
        let is = |done: &Done| matches!(done, Done::Sent(Command::Read { path, .. }) if path == "src/lamp.rs");
        let read = next.done.iter().position(is).expect("the file is read") as u64 + 1;
        let file = Attachment { data: Some(kind::base64(theirs.as_bytes())), ..Attachment::default() };
        hear(&mut next, &Update::File { ticket: Ticket(read), file, version: "3".into() }, &mut Tx::default());
        next.now += 1_000;
        poll(&mut next, &mut Tx::default());
        next
    };
    let next = offers(LAMP.replace("from_secs(12)", "from_secs(20)"));
    let says =
        |done: &Done| matches!(done, Done::Said(words) if words.contains("last time") && words.contains("src/lamp.rs"));
    assert!(next.done.iter().any(says), "{:?}", next.done);
    assert_eq!(kept_as(&next, PART)["unsaved"][0]["path"], "src/lamp.rs");
    // Without a change in the same line, it is saved by itself.
    let next = offers(LAMP.replace("lit: bool", "on: bool"));
    let wanted = LAMP.replace("from_secs(12)", "from_secs(15)").replace("lit: bool", "on: bool");
    let writes = |done: &Done| matches!(done, Done::Sent(Command::Write { text, .. }) if *text == wanted);
    assert!(next.done.iter().any(writes), "{:?}", next.done);
}

#[test]
fn a_page_with_the_users_sign_ins_waits_unless_the_user_opened_it() {
    let mine = Item::Web { address: "https://example.org/".into(), profile: Profile::User };
    let mut drawn = drawn(shows(Look::dark(), &[&[(mine.clone(), true)]]), LONE);
    // Whoever put it there, nothing was loaded.
    assert!(words(&mut drawn).contains("opens with your sign-ins, so it waits for you"));
    poll(&mut drawn.state, &mut Tx::default());
    assert!(drawn.find("web-allow").is_some());

    // The one that the user opens needs no second click. Nobody else learns its address.
    let mut stage = shows(Look::dark(), &[]);
    show(&mut stage, ROOT, mine.clone(), Beside::Tab, &mut Tx::default());
    let item = asked(&stage).last().unwrap().1["item"].clone();
    assert!(!item.to_string().contains("example.org"), "{item}");
    let mine: Item = serde_json::from_value(item).unwrap();
    let ticket = Some(Ticket(stage.done.len() as u64));
    let tab = json!({"id": "1", "item": mine, "by": "user", "shown": 1});
    let canvas = json!({"revision": 2, "next": 2, "front": 0, "ratio": 0.5, "sides": [{"open": "1", "tabs": [tab]}]});
    hear(&mut stage, &Update::Display { ticket, session: ROOT.into(), answer: Ok(canvas) }, &mut Tx::default());
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    let kept = kept_as(&stage, PART);
    let mut drawn = self::drawn(stage, LONE);
    assert!(drawn.find("web-allow").is_none());
    assert!(words(&mut drawn).contains("example.org"), "the user sees it");

    // The next window knows it, and waits. One that never heard of it says so.
    for (kept, says) in
        [(kept, "https://example.org/ opens with your sign-ins"), (json!(null), "opened in another window")]
    {
        let mut next = shows(Look::dark(), &[&[(mine.clone(), true)]]);
        next.keep(PART, kept);
        hear(&mut next, &Update::Connected, &mut Tx::default());
        let words = words(&mut self::drawn(next, LONE));
        assert!(words.contains(says), "{words}");
    }
}

#[test]
fn a_terminal_shows_what_its_program_printed() {
    let mut drawn = drawn(one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None }), LONE);
    let words = words(&mut drawn);
    assert!(words.contains("test result") || words.contains("running 3 tests"), "{words}");
    assert!(words.contains("żółta łódź"));
    click(&mut drawn, "terminal-end");
    assert_eq!(drawn.state.done.last(), Some(&Done::Sent(Command::EndTerminal { terminal: "pty_1".into() })));
}

#[test]
fn a_click_anywhere_in_a_terminal_gives_it_the_keyboard() {
    let insert = KeyEvent { key: rune::Key::Insert, mods: rune::Mods { shift: true, ..rune::Mods::NONE } };
    for part in 0..10 {
        let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
        poll(&mut stage, &mut Tx::default());
        let mut drawn = drawn(stage, LONE);
        let all = drawn.elements();
        let [x, y, wide, high] = all.iter().find(|one| one.key.as_deref() == Some("terminal-pty_1")).unwrap().rect;
        let at = (x + wide / 2.0, y + high * (part as f32 + 0.5) / 10.0);
        drawn.pointer_down(at.0, at.1);
        drawn.pointer_up(at.0, at.1);
        drawn.frame(1.0 / 60.0);
        drawn.key(insert.clone());
        drawn.frame(1.0 / 60.0);
        // It asks for what was copied, so the key went to it.
        assert_eq!(drawn.take_clipboard_read_requests().len(), 1, "a click at {at:?}");
    }
}

/// The harness has a conversation only after its first message.
#[test]
fn a_terminal_of_a_new_conversation_opens_at_once_and_stays() {
    let mut stage = one(Look::dark(), Item::Terminal { name: "Terminal 1".into(), id: None });
    let talk = stage.store.session(ROOT).unwrap().clone();
    let terminals = stage.store.talk(ROOT).unwrap().terminals.clone();
    let (session, directory) = (ROOT.to_owned(), talk.directory.clone());
    stage.hear(Update::Gone(ROOT.into()));
    stage.drafts.push(types::Draft {
        session,
        directory,
        words: None,
        unsent: false,
        was_in: None,
        replaces: false,
        afresh: false,
    });
    stage.hear(Update::Terminals { session: ROOT.into(), terminals });
    poll(&mut stage, &mut Tx::default());
    assert!(term::is_open(&stage, "pty_1"), "nobody ended it");
    let mut drawn = drawn(stage, LONE);
    assert!(words(&mut drawn).contains("running 3 tests"));
    click(&mut drawn, "terminal-pty_1");
    drawn.update(|s, tx| {
        s.hear(Update::Session(Box::new(talk)));
        poll(s, tx);
    });
    assert!(term::is_open(&drawn.state, "pty_1"), "it stays when the conversation begins");
    drawn.update(|s, tx| {
        s.hear(Update::Terminals { session: ROOT.into(), terminals: Vec::new() });
        poll(s, tx);
    });
    assert!(!term::is_open(&drawn.state, "pty_1"), "it was ended");
}

#[test]
fn a_new_terminal_gets_a_name_that_is_free() {
    let mut stage = shows(Look::dark(), &[]);
    let terminals = vec![Terminal { id: "pty_1".into(), name: "Terminal 1".into(), runs: true, ..Default::default() }];
    stage.hear(Update::Terminals { session: ROOT.into(), terminals });
    stage.done.clear();
    let mut drawn = drawn(stage, LONE);
    click(&mut drawn, "open-terminal");
    let started = Command::StartTerminal { session: ROOT.into(), name: "Terminal 2".into(), command: None };
    assert_eq!(drawn.state.done[0], Done::Sent(started));
}

#[test]
fn a_display_with_an_unknown_shape_is_said() {
    let mut stage = guide(Look::dark());
    let tv = json!({"revision": 1, "root": {"kind": "tv"}});
    let odd = Update::Display { ticket: None, session: ROOT.into(), answer: Ok(tv) };
    stage.done.clear();
    hear(&mut stage, &odd, &mut Tx::default());
    assert!(matches!(&stage.done[..], [Done::Said(words)] if words.starts_with("The display didn't change")));
}

/// The real browser, on this computer. The first run downloads it.
#[cfg(target_os = "linux")]
mod browser {
    use super::*;
    use std::collections::HashSet;
    use std::io::{BufRead, BufReader, Write};
    use std::time::{Duration, Instant};

    /// Says in its title what it got: the cookie it has, and what was typed into its field.
    const PAGE: &str = "<!doctype html><title>new</title><body style='margin:0'>\
        <textarea id=t style='width:100%;height:100vh;box-sizing:border-box'></textarea><script>\
        const mine = 'lamp' + location.port + '=lit';\
        const had = document.cookie.includes(mine) ? 'lit' : 'none'; document.cookie = mine + '; max-age=60';\
        const t = document.getElementById('t');\
        const say = () => { document.title = [had, document.activeElement === t ? 'on' : 'off', t.value, innerWidth].join('|') };\
        t.oninput = t.onfocus = say; onresize = say; say()</script>";

    const SLOW: u64 = 2;

    /// Sends its last words when its tab closes, and goes on working for a while.
    const OWN: &str = "<!doctype html><title>new</title><p>Board<script>\
        const had = document.cookie.includes('board') ? 'had' : 'fresh'; document.cookie = 'board=1; max-age=60';\
        const say = (words) => { document.title = had + '|' + words }; say(document.visibilityState);\
        document.onvisibilitychange = async () => { say(document.visibilityState);\
        if (document.visibilityState === 'hidden') { await fetch('/last-words'); \
        setTimeout(async () => { await fetch('/slow'); fetch('/still-there') }, 500) } }</script>";

    /// Wants to go to another server, by itself and then with the first click, and saves a file with the second.
    const MOVES: &str = "<!doctype html><title>new</title><body style='height:100vh'><script>let clicks = 0;\
        const other = 'http://127.0.0.2:' + location.port + '/other';\
        const save = Object.assign(document.createElement('a'), { download: 'board.txt', \
        href: URL.createObjectURL(new Blob(['the board'])) });\
        onclick = (event) => { if (!event.isTrusted) return; clicks += 1; document.title = 'clicked ' + clicks; \
        if (clicks == 1) location.href = other; if (clicks == 2) save.click() };\
        setTimeout(() => { location.href = other + '?alone'; setTimeout(() => { document.title = 'here' }, 500) }, 1000)\
        </script>";

    /// Goes to other apps, and is still there.
    const LEAVES: &str = "<!doctype html><title>new</title><p>Hello<script>location.href = 'vscode://file/etc/passwd';\
        setTimeout(() => { location.href = 'mailto:keeper@example.org' }, 200);\
        setTimeout(() => { document.title = 'still here' }, 600)</script>";

    /// Ways to send something out that leave the page where it is, by the names that [`serve_page`] tells. The page also
    /// tries `preconnect` and `stun`, which the browser's settings close for every page.
    const WAYS: [&str; 9] = ["fetch", "img", "frame", "script", "style", "prefetch", "beacon", "socket", "turn"];

    /// A page that tries them all, and with `leave` also those that go to another address. Its title says in the end what
    /// it could read.
    fn sends(address: &str, connects: &str, stun: &str, turn: &str, leave: bool) -> String {
        format!(
            "<!doctype html><title>new</title><body><script>(async () => {{ const got = async (what) => {{ try {{ const r = \
             await fetch(what); return r.ok ? 'reached' : 'refused' }} catch {{ return 'refused' }} }};\
             const out = (way) => '{address}' + way; const add = (tag, set) => \
             document.body.append(Object.assign(document.createElement(tag), set));\
             const all = [await got(out('fetch')), await got('file:///etc/passwd'), await got('../src/lamp.rs'), \
             await got('../.env'), document.cookie || 'none'];\
             add('img', {{ src: out('img') }}); add('iframe', {{ src: out('frame') }}); add('script', {{ src: out('script') }});\
             add('link', {{ rel: 'stylesheet', href: out('style') }}); add('link', {{ rel: 'prefetch', href: out('prefetch') }});\
             add('link', {{ rel: 'preconnect', href: '{connects}' }}); add('link', {{ rel: 'dns-prefetch', href: \
             '//leave-{leave}.made-up-name.example' }}); navigator.sendBeacon(out('beacon'));\
             try {{ new WebSocket(out('socket').replace('http', 'ws')) }} catch {{}}\
             try {{ const peer = new RTCPeerConnection({{ iceServers: [{{ urls: 'stun:{stun}' }}, \
             {{ urls: 'turn:{turn}?transport=tcp', username: 'out', credential: 'out' }}] }}); \
             peer.createDataChannel('out'); await peer.setLocalDescription(await peer.createOffer()) }} catch {{}}\
             if ({leave}) {{ add('link', {{ rel: 'modulepreload', href: out('module') }}); \
             add('video', {{ src: out('video') }}); add('object', {{ data: out('object') }}); new Worker(URL.createObjectURL(\
             new Blob([`fetch('${{out('worker')}}')`]))); try {{ const link = new WebTransport(out('transport').replace(\
             'http', 'https')); link.ready.catch(() => {{}}); link.closed.catch(() => {{}}) }} catch {{}}\
             navigator.serviceWorker?.register(out('service')).catch(() => {{}}); fetch(out('keepalive'), {{ keepalive: true, \
             mode: 'no-cors', method: 'POST', body: 'lamp' }}).catch(() => {{}}); window.open(out('popup')); const form = document.createElement('form'); \
             form.action = out('form'); document.body.append(form); form.submit(); const a = document.createElement('a');\
             a.href = out('click'); document.body.append(a); a.click();\
             location.href = 'mailto:keeper@example.org?body=lamp'; add('meta', {{ httpEquiv: 'refresh', content: '0;url=' + out('refresh') }}); location.href = out('move') }}\
             setTimeout(() => {{ document.title = all.join('|') }}, 2500) }})()</script>"
        )
    }

    /// What the test's servers got: the paths of requests, `preconnect`, `stun` and `turn`.
    struct Served {
        address: String,
        connects: String,
        stun: String,
        turn: String,
        got: std::sync::mpsc::Receiver<String>,
    }

    /// Serves [`PAGE`], and [`sends`] as `/sends`, for as long as the test runs.
    fn serve_page() -> Served {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let only = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let connects = format!("http://{}/", only.local_addr().unwrap());
        let udp = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        let stun = format!("127.0.0.1:{}", udp.local_addr().unwrap().port());
        let (tell, got) = std::sync::mpsc::channel();
        let told = tell.clone();
        std::thread::spawn(move || while only.accept().is_ok() && told.send("preconnect".to_owned()).is_ok() {});
        let told = tell.clone();
        std::thread::spawn(move || while udp.recv(&mut [0; 2048]).is_ok() && told.send("stun".to_owned()).is_ok() {});
        let relay = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let turn = relay.local_addr().unwrap().to_string();
        let told = tell.clone();
        std::thread::spawn(move || while relay.accept().is_ok() && told.send("turn".to_owned()).is_ok() {});
        let sends = sends(&address, &connects, &stun, &turn, false);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut request = BufReader::new(stream.unwrap());
                let mut lines = vec![String::new()];
                while let Ok(1..) = request.read_line(lines.last_mut().unwrap()) {
                    if lines.last().is_some_and(|line| line.trim().is_empty()) {
                        break;
                    }
                    lines.push(String::new());
                }
                // Browsers open connections ahead of time and ask for icons.
                let path = lines[0].split(' ').nth(1).unwrap_or_default().trim_start_matches('/').to_owned();
                // An answer that takes its time comes to a page that nobody sees, too. Editors wait up to 20 seconds.
                if path == "slow" {
                    std::thread::sleep(Duration::from_secs(SLOW));
                }
                let page = match &*path {
                    "sends" => &*sends,
                    "leaves" => LEAVES,
                    "goes" => "<!doctype html><title>new</title><script>location.href = 'gone'</script>",
                    "own/secret" => OWN,
                    "own/moves" => MOVES,
                    _ => PAGE,
                };
                if !path.is_empty() && path != "favicon.ico" && tell.send(path).is_err() {
                    return;
                }
                let head =
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\naccess-control-allow-origin: *\r\nconnection: close";
                let _ = write!(request.get_mut(), "{head}\r\ncontent-length: {}\r\n\r\n{page}", page.len());
            }
        });
        Served { address, connects, stun, turn, got }
    }

    /// Lets the window run, with `each` before every frame, until the page's title is what `done` wants.
    fn until(
        drawn: &mut Runtime<Window>,
        what: &str,
        done: impl Fn(&str) -> bool,
        mut each: impl FnMut(&mut Runtime<Window>),
    ) -> String {
        let start = Instant::now();
        loop {
            each(drawn);
            drawn.update(|s, tx| {
                poll(s, tx);
            });
            drawn.frame(1.0 / 60.0);
            let (title, state) = drawn.state.part.web.says();
            if done(&title) {
                return title;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "{what}: {title:?}, {state}");
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// Answers what pages of the project ask the plugin for.
    #[derive(Default)]
    struct Plugin {
        /// How much of what the window did was looked at.
        seen: usize,
        asked: HashSet<String>,
    }

    impl Plugin {
        fn answers(&mut self, page: &mut Runtime<Window>) {
            let asked = page.state.done.iter().enumerate().skip(self.seen).filter_map(|(at, done)| match done {
                Done::Sent(Command::Display { method, input, .. }) if method == "beside" => {
                    Some((Ticket(at as u64 + 1), input["path"].as_str().unwrap().to_owned()))
                }
                _ => None,
            });
            let asked: Vec<_> = asked.collect();
            self.seen = page.state.done.len();
            for (ticket, path) in asked {
                let content = match &*path {
                    "src/page.css" => Some("p { color: rgb(1, 2, 3) }"),
                    "lamp.svg" => Some("<svg xmlns='http://www.w3.org/2000/svg' width='7' height='7'/>"),
                    "docs/frame.html" => Some("<script>parent.document.title = 'ran'</script>"),
                    "docs/other.html" => {
                        Some("<title>other</title><a style='position:fixed;inset:0' href=https://example.org/>")
                    }
                    _ => None,
                };
                let content = content.map(|content| json!({"data": kind::base64(content.as_bytes())}));
                let answer = content.ok_or(types::agents::DisplayRefusal::Refused("A page doesn't get it.".into()));
                page.update(|s, tx| {
                    hear(s, &Update::Display { ticket: Some(ticket), session: ROOT.into(), answer }, tx);
                });
                if path != "favicon.ico" {
                    self.asked.insert(path);
                }
            }
        }
    }

    fn web(address: &str, profile: Profile) -> Runtime<Window> {
        let mut stage = shows(Look::dark(), &[]);
        stage.part.web.allow(ROOT, "0");
        let item = Item::Web { address: address.to_owned(), profile };
        let tab = json!({"id": "0", "item": item, "by": "user", "shown": 1});
        let canvas =
            json!({"revision": 2, "next": 2, "front": 0, "ratio": 0.5, "sides": [{"open": "0", "tabs": [tab]}]});
        stage.part.canvases.changed(ROOT, &canvas).unwrap();
        drawn(stage, LONE)
    }

    #[test]
    #[ignore = "downloads a browser of 139 MB and needs a display server: crates/display/README.md"]
    fn pages_can_be_typed_in_and_resized_and_keep_to_their_profile() {
        let served = serve_page();
        let address = &*served.address;
        let mut mine = web(address, Profile::User);
        until(&mut mine, "the page loads", |title| title.starts_with("none|"), |_| ());
        let area = mine.find("page-area").expect("the page is drawn");
        // Chromium drops the clicks that come before a page's first picture, so one click may not be enough.
        let mut clicks = 0;
        until(
            &mut mine,
            "a click arrives",
            |title| title.starts_with("none|on|"),
            |mine| {
                clicks += 1;
                if clicks % 30 == 1 {
                    mine.pointer_down(area.0, area.1);
                    mine.pointer_up(area.0, area.1);
                }
            },
        );
        for letter in ["ż", "a", "r"] {
            mine.key(KeyEvent { key: rune::Key::Text(letter.into()), mods: rune::Mods::NONE });
        }
        let title = until(&mut mine, "typing arrives", |title| title.contains("|żar|"), |_| ());
        assert!(title.ends_with("|740"), "{title}");
        mine.set_viewport((620.0, 700.0), 1.0);
        until(&mut mine, "the page gets its new width", |title| title.ends_with("|620"), |_| ());

        // The sign-ins are in a folder of this app's own, not in that of OpenCode's.
        let home = rune::dirs::AppDirs::new(web::HOME).unwrap().state().to_owned();
        assert!(browser_pane::shared_profile_dir().starts_with(&home));

        // It is kept where a page went, here by itself, and a page that starts there is there at once.
        let mut goes = web(&format!("{address}goes"), Profile::Agents);
        until(&mut goes, "it goes on", |title| title.starts_with("none|"), |_| ());
        let at = format!("{address}gone");
        let start = Instant::now();
        while goes.state.part.moved.first().is_none_or(|moved| moved.to != at) {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", goes.state.part.moved);
            until(&mut goes, "it stands there", |_| true, |_| ());
        }
        drop(goes);

        // The user's second page has the cookie, and the agents' hasn't.
        let mut again = web(address, Profile::User);
        until(&mut again, "a second page", |title| title.starts_with("lit|"), |_| ());
        let mut agents = web(address, Profile::Agents);
        until(&mut agents, "a page of the agents", |title| title.starts_with("none|"), |_| ());

        // A page of another part of the app lives on when its tab closes, until that part says so.
        for time in ["the first", "another, which gets none of the first one's cookies"] {
            let mut stage = one(Look::dark(), a("a.tide"));
            let file = Attachment { data: Some(kind::base64(b"low")), ..Attachment::default() };
            stage.part.files.arrived(&id("a.tide"), &file, "1", true, std::sync::Arc::new(|| {}));
            stage.part.own = vec![OwnPage { address: format!("{address}own/secret"), file: id("a.tide") }];
            let mut own = drawn(stage, LONE);
            until(&mut own, time, |title| title == "fresh|visible", |_| ());
            while served.got.try_recv().is_ok() {}
            own.update(|s, _| {
                let sides = json!([{"open": "9", "tabs": [{"id": "9", "item": changes(), "by": "user", "shown": 2}]}]);
                let canvas = json!({"revision": 9, "next": 10, "front": 0, "ratio": 0.5, "sides": sides});
                s.part.canvases.changed(ROOT, &canvas).unwrap();
            });
            let mut heard = Vec::new();
            until(&mut own, "it works on while hidden", |title| title == "fresh|hidden", |_| ());
            let start = Instant::now();
            while heard != ["last-words", "slow", "still-there"] {
                assert!(start.elapsed() < Duration::from_secs(40), "{heard:?}");
                own.update(|s, tx| {
                    poll(s, tx);
                });
                own.frame(1.0 / 60.0);
                heard.extend(served.got.try_iter());
                std::thread::sleep(Duration::from_millis(15));
            }
            own.update(|s, tx| {
                s.part.own.clear();
                poll(s, tx);
            });
            assert_eq!(own.state.part.web.says().0, "", "the browser has no page any more");
        }

        // It stays where it is, and what it wants to go to opens like a link of the user's.
        let mut stage = one(Look::dark(), a("a.tide"));
        let file = Attachment { data: Some(kind::base64(b"low")), ..Attachment::default() };
        stage.part.files.arrived(&id("a.tide"), &file, "1", true, std::sync::Arc::new(|| {}));
        stage.part.own = vec![OwnPage { address: format!("{address}own/moves"), file: id("a.tide") }];
        let mut own = drawn(stage, LONE);
        until(&mut own, "an editor that wants to go on by itself", |title| title == "here", |_| ());
        let press = |own: &mut Runtime<Window>| {
            let area = own.find("own-page").expect("the page is drawn");
            own.pointer_down(area.0, area.1);
            own.pointer_up(area.0, area.1);
        };
        let mut frames = 0;
        until(
            &mut own,
            "a click arrives",
            |title| title == "clicked 1",
            |own| {
                frames += 1;
                if frames % 30 == 1 {
                    press(own);
                }
            },
        );
        let other = address.replace("127.0.0.1", "127.0.0.2") + "other";
        let went = |own: &Runtime<Window>| {
            let went = own.state.done.iter().filter_map(|done| match done {
                Done::Followed(link, _) => Some(link.clone()),
                _ => None,
            });
            went.collect::<Vec<_>>()
        };
        let start = Instant::now();
        while went(&own).is_empty() {
            assert!(start.elapsed() < Duration::from_secs(20), "the link never came");
            until(&mut own, "it stays", |title| title == "clicked 1", |_| ());
        }
        assert_eq!(went(&own), [&*other]);
        // It saves files where the user says.
        let folder = std::env::temp_dir().join(format!("projectile-committing-saves-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        press(&mut own);
        let start = Instant::now();
        while own.resolve_file_dialog(Some(folder.join("mine.txt"))).is_err() {
            assert!(start.elapsed() < Duration::from_secs(20), "nobody asked where to save it");
            until(&mut own, "it saves", |title| title.starts_with("clicked"), |_| ());
        }
        while std::fs::read_to_string(folder.join("mine.txt")).ok().as_deref() != Some("the board") {
            assert!(start.elapsed() < Duration::from_secs(20), "it wasn't saved: {:?}", own.state.done);
            until(&mut own, "it saves", |title| title == "clicked 2", |_| ());
        }
        std::fs::remove_dir_all(&folder).unwrap();
        // Should another page get there all the same, there is a way back.
        own.state.part.web.go(&other);
        while own.find("web-back").is_none() {
            assert!(start.elapsed() < Duration::from_secs(40), "the other page is shown as if it were the editor");
            until(&mut own, "it goes", |_| true, |_| ());
        }
        assert!(own.find("own-page").is_none() && !words(&mut own).contains("moves"));
        click(&mut own, "web-back");
        until(&mut own, "the editor again", |title| title == "here", |_| ());
        assert!(own.find("web-back").is_none());
        drop(own);

        // When it doesn't load, that is said without its address, which has a secret in it.
        let mut stage = one(Look::dark(), a("a.tide"));
        stage.part.files.arrived(&id("a.tide"), &file, "1", true, std::sync::Arc::new(|| {}));
        stage.part.own = vec![OwnPage { address: "http://127.0.0.1:9/secret/board".into(), file: id("a.tide") }];
        let mut own = drawn(stage, LONE);
        let start = Instant::now();
        while !words(&mut own).contains("The page didn't load") {
            assert!(start.elapsed() < Duration::from_secs(20), "it is said: {}", words(&mut own));
            until(&mut own, "it tries", |_| true, |_| ());
        }
        assert!(!words(&mut own).contains("secret") && !words(&mut own).contains("127.0.0.1"));
        drop(own);

        // A page that wants to open another app stays where it is, and that is said.
        let mut leaves = web(&format!("{address}leaves"), Profile::Agents);
        until(&mut leaves, "it goes on", |title| title == "still here", |_| ());
        let says = words(&mut leaves);
        assert!(says.contains("wanted to open another app") && !says.contains("doesn't open this page"), "{says}");
        drop(leaves);

        // Mail that a page of the project wants to write could have anything in it, so nothing is opened for it.
        let mail = "<!doctype html><title>new</title><script>location.href = 'mailto:keeper@example.org?body=lamp';\
            setTimeout(() => { document.title = 'still here' }, 1500)</script>";
        let mut stage = one(Look::dark(), a("docs/page.html"));
        arrives(&mut stage, "docs/page.html", mail.as_bytes(), "2");
        let mut mails = drawn(stage, LONE);
        until(&mut mails, "it goes on", |title| title == "still here", |_| ());
        assert!(words(&mut mails).contains("wanted to open another app"), "{}", words(&mut mails));
        assert!(!mails.state.done.iter().any(|done| matches!(done, Done::Followed(..))));
        drop(mails);

        // A page of the project shows its new content.
        let mut changes = one(Look::dark(), a("docs/page.html"));
        arrives(&mut changes, "docs/page.html", b"<title>first</title><p>1", "2");
        let mut changes = drawn(changes, LONE);
        until(&mut changes, "the first", |title| title == "first", |_| ());
        for (version, wanted) in [("3", "second"), ("4", "third")] {
            changes.update(|s, _| {
                arrives(s, "docs/page.html", format!("<title>{wanted}</title><p>{version}").as_bytes(), version);
            });
            until(&mut changes, "the new content", |title| title == wanted, |_| ());
        }
        drop(changes);

        // An ordinary page gets through each way, so the servers would notice.
        let mut ordinary = web(&format!("{address}sends"), Profile::Agents);
        until(&mut ordinary, "an ordinary page sends", |title| title.starts_with("reached|"), |_| ());
        let got: HashSet<String> = served.got.try_iter().collect();
        let missing: Vec<_> = WAYS.iter().filter(|way| !got.contains(**way)).collect();
        assert!(missing.is_empty(), "the test can't tell for {missing:?}");
        drop(ordinary);
        std::thread::sleep(Duration::from_millis(500));

        // A page of the project gets files of the project from the plugin, and reaches neither the network, nor other files,
        // nor sign-ins.
        while served.got.try_recv().is_ok() {}
        let script = sends(address, &served.connects, &served.stun, &served.turn, true);
        let mut stage = one(Look::dark(), a("docs/page.html"));
        let file = Attachment { data: Some(kind::base64(script.as_bytes())), ..Attachment::default() };
        stage.part.files.arrived(&id("docs/page.html"), &file, "2", false, std::sync::Arc::new(|| {}));
        let mut alone = drawn(stage, LONE);
        let mut plugin = Plugin::default();
        let wanted = |title: &str| title == "refused|refused|refused|refused|none";
        until(&mut alone, "a page of the project", wanted, |page| plugin.answers(page));
        assert!(plugin.asked.is_empty(), "with scripts it has nothing but itself: {:?}", plugin.asked);
        // What it started last may take a moment more.
        let start = Instant::now();
        until(&mut alone, "a moment", |_| start.elapsed() > Duration::from_secs(3), |page| plugin.answers(page));
        let reached: Vec<String> = served.got.try_iter().collect();
        assert!(reached.is_empty(), "it reached the network: {reached:?}");
        let says = words(&mut alone);
        assert!(says.contains("The page wanted") && says.contains("stay without the internet"), "{says}");
        assert!(
            !alone.state.done.iter().any(|done| matches!(done, Done::Followed(..))),
            "nor through the user's programs"
        );
        drop(alone);

        // It gets its styles and pictures instead of its scripts, and leads to another page and to the web. Without scripts it
        // can't say what it got, so the test looks at the picture.
        let page = b"<!doctype html><title>page</title><link rel=stylesheet href=/src/page.css>\
            <body onload=\"document.title = 'ran'\"><img src=../lamp.svg><script>document.title = 'ran'</script>\
            <iframe srcdoc=\"<script>parent.document.title = 'ran'</script>\"></iframe>\
            <iframe src='javascript:parent.document.title = 1'></iframe><iframe src=frame.html></iframe>";
        let mut stage = one(Look::dark(), a("docs/page.html"));
        arrives(&mut stage, "docs/page.html", page, "2");
        let mut whole = drawn(stage, LONE);
        let mut plugin = Plugin::default();
        until(&mut whole, "with its scripts", |title| title == "ran", |page| plugin.answers(page));
        while whole.find("web-may").is_none() {
            until(&mut whole, "it is offered its files", |_| true, |page| plugin.answers(page));
        }
        assert!(plugin.asked.is_empty(), "{:?}", plugin.asked);
        click(&mut whole, "web-may");
        let all = ["src/page.css", "lamp.svg", "docs/frame.html"];
        let start = Instant::now();
        while !all.iter().all(|file| plugin.asked.contains(*file)) || start.elapsed() < Duration::from_secs(3) {
            assert!(start.elapsed() < Duration::from_secs(30), "its files: {:?}", plugin.asked);
            until(&mut whole, "with its files", |title| title != "ran", |page| plugin.answers(page));
        }
        assert_eq!(whole.state.part.web.says().0, "page", "no script ran, in no frame");
        assert!(words(&mut whole).contains("its scripts don't run"));

        // It wants to go on to the web, and comes back.
        arrives(
            &mut whole.state,
            "docs/page.html",
            b"<title>on</title><a style='position:fixed;inset:0' href=other.html>",
            "3",
        );
        until(&mut whole, "it has another text", |title| title == "on", |_| ());
        let mut clicks = 0;
        let mut follows = |page: &mut Runtime<Window>| {
            plugin.answers(page);
            clicks += 1;
            // The first one may come too early, as above.
            if let Some(area) = page.find("page-area").filter(|_| clicks % 30 == 0) {
                page.pointer_down(area.0, area.1);
                page.pointer_up(area.0, area.1);
            }
        };
        until(&mut whole, "another page of the project", |title| title == "other", &mut follows);
        let gone = |page: &mut Runtime<Window>| page.find("web-again").is_some();
        let start = Instant::now();
        while !gone(&mut whole) {
            assert!(start.elapsed() < Duration::from_secs(30), "it went to an address that it can't reach");
            until(&mut whole, "it goes on", |_| true, &mut follows);
        }
        click(&mut whole, "web-again");
        until(&mut whole, "the first page again", |title| title == "on", |_| ());
    }
}

// The record of what was on screen

/// A window that goes on like the real one: it looks at its state before each frame.
fn runs(stage: Window, size: (f32, f32)) -> Runtime<Window> {
    let mut drawn = host::draw(stage, size, draw);
    (0..3).for_each(|_| next(&mut drawn));
    drawn
}

fn next(drawn: &mut Runtime<Window>) {
    drawn.update(|s, tx| {
        s.clock += 1.0;
        s.now += 1000;
        poll(s, tx);
    });
    drawn.frame(1.0 / 60.0);
}

/// What was on screen last, as far as it is written down.
fn last(drawn: &Runtime<Window>) -> pointing::Shown {
    let now = drawn.state.now;
    let all = record(&drawn.state.part).between(now, now).expect("something is written down");
    all.last().expect("between begins with one").clone()
}

fn lines(shown: &pointing::Shown) -> (&str, &[pointing::Row]) {
    let of = |view: &'_ pointing::View| matches!(view.what, pointing::What::Lines { .. });
    match &shown.views.iter().find(|view| of(view)).expect("a text is there").what {
        pointing::What::Lines { path, rows, .. } => (path, rows),
        _ => unreachable!("it was looked for"),
    }
}

#[test]
fn the_lines_of_code_are_written_down_where_they_are_drawn() {
    let drawn = runs(split(Look::dark()), (1240.0, 760.0));
    let shown = last(&drawn);
    assert_eq!((shown.views.len(), &*shown.directory), (2, "/work/lighthouse"));
    assert!(matches!(&shown.views[0].what, pointing::What::File { path } if path == "docs/guide.md"));
    let (path, rows) = lines(&shown);
    assert_eq!((path, rows[0].line, rows.len()), ("src/lamp.rs", 1, 27));
    // Measured in the picture of the scene `display/split`: the sixth line has its middle at 205.
    let middle = (rows[5].top + rows[5].bottom) / 2.0;
    assert!((middle - 205.0).abs() < 2.0, "{middle}");
    assert!((rows[5].bottom - rows[5].top - 20.0).abs() < 0.5);
    let pointing::What::Lines { words, .. } = &shown.views[1].what else { panic!() };
    assert_eq!(words.lines().nth(5), Some("const TURN: Duration = Duration::from_secs(12);"));
}

#[test]
fn a_scroll_and_another_tab_are_written_down_with_the_frame_that_showed_them() {
    let mut drawn = runs(one(Look::dark(), a("src/lamp.rs")), (740.0, 300.0));
    let before = lines(&last(&drawn)).1.to_vec();
    assert!(before.len() < 27, "only what is to be seen");
    let since = drawn.state.now;
    drawn.wheel(300.0, 200.0, -190.0);
    (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    // Nobody looks at the window for a minute, and then something is drawn again.
    drawn.state.now += 60_000;
    next(&mut drawn);
    let shown = last(&drawn);
    let (_, after) = lines(&shown);
    assert!(after[0].line > before[0].line + 5, "{after:?}");
    assert!(shown.at <= since, "it counts from when it was drawn, not from when that was found out");

    drawn.update(|s, _| s.part.canvases.open(ROOT, "1"));
    // One frame draws it, the next hears where it is, and one more writes it down.
    (0..3).for_each(|_| next(&mut drawn));
    assert!(matches!(last(&drawn).views[..], [pointing::View { what: pointing::What::Changes, .. }]));
}

#[test]
fn the_same_file_in_the_dialog_leaves_the_place_of_the_one_in_the_tab() {
    let mut drawn = runs(one(Look::dark(), a("src/lamp.rs")), (740.0, 300.0));
    let scroll = |drawn: &mut Runtime<Window>, by: f32| {
        drawn.wheel(300.0, 200.0, by);
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        (0..3).for_each(|_| next(drawn));
    };
    scroll(&mut drawn, -190.0);
    let before = lines(&last(&drawn)).1.to_vec();
    drawn.update(|s, tx| show(s, ROOT, a("src/lamp.rs"), Beside::Over, tx));
    (0..5).for_each(|_| next(&mut drawn));
    scroll(&mut drawn, -57.0);
    assert_ne!(lines(&last(&drawn)).1, before, "the dialog stands elsewhere");
    drawn.state.part.over = None;
    (0..10).for_each(|_| next(&mut drawn));
    assert_eq!(lines(&last(&drawn)).1, before);
}

#[test]
fn lines_that_were_named_in_a_tab_and_in_the_dialog_are_each_gone_to_once() {
    let named = |lines| Item::File { path: "src/lamp.rs".into(), lines: Some(lines) };
    let mut drawn = runs(one(Look::dark(), named((23, 24))), (740.0, 300.0));
    let first = |drawn: &Runtime<Window>| lines(&last(drawn)).1[0].line;
    let goes = |drawn: &mut Runtime<Window>, to: (u32, u32)| {
        drawn.update(|s, tx| show(s, ROOT, named(to), Beside::Over, tx));
        (0..5).for_each(|_| next(drawn));
    };
    goes(&mut drawn, (22, 22));
    let there = first(&drawn);
    assert!(there > 5, "the dialog goes to its own lines: {there}");
    drawn.wheel(300.0, 200.0, 900.0);
    (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    (0..5).for_each(|_| next(&mut drawn));
    assert_eq!(first(&drawn), 1, "it stays where the wheel left it");
    // Another link to the same file.
    drawn.state.part.over = None;
    (0..3).for_each(|_| next(&mut drawn));
    goes(&mut drawn, (22, 22));
    assert_eq!(first(&drawn), there);
}

#[test]
fn the_same_file_in_another_conversation_has_a_place_of_its_own() {
    fn draw_here(s: &Window, _: &mut Cx<Window>) -> El {
        let here = s.here().unwrap();
        view(s, &here)
    }
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    let mut session = stage.store.session(ROOT).unwrap().clone();
    session.id = "ses_other".into();
    stage.hear(Update::Session(Box::new(session)));
    let tab = json!({"id": "0", "item": a("src/lamp.rs"), "by": "agent", "shown": 1});
    let canvas = json!({"revision": 1, "next": 1, "front": 0, "ratio": 0.5, "sides": [{"open": "0", "tabs": [tab]}]});
    let shows = Update::Display { ticket: None, session: "ses_other".into(), answer: Ok(canvas) };
    hear(&mut stage, &shows, &mut Tx::default());
    let mut drawn = host::draw(stage, (740.0, 300.0), draw_here);
    (0..3).for_each(|_| next(&mut drawn));
    let top = lines(&last(&drawn)).1.to_vec();
    drawn.wheel(300.0, 200.0, -190.0);
    (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    (0..3).for_each(|_| next(&mut drawn));
    let scrolled = lines(&last(&drawn)).1.to_vec();
    assert_ne!(scrolled, top);
    // What is written down is always what is drawn: where the text really stands is asked of the frame.
    for session in ["ses_other", ROOT] {
        drawn.state.place = Place::Session(session.into());
        (0..5).for_each(|_| next(&mut drawn));
        let written = lines(&last(&drawn)).1.to_vec();
        drawn.wheel(300.0, 200.0, -1.0);
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        (0..3).for_each(|_| next(&mut drawn));
        let moved = lines(&last(&drawn)).1.to_vec();
        assert!(moved[0].line.abs_diff(written[0].line) <= 1, "{session}: {:?} {:?}", written[0], moved[0]);
    }
}

#[test]
fn a_change_that_comes_before_the_next_frame_does_not_change_what_was_seen() {
    let mut drawn = runs(one(Look::dark(), a("src/lamp.rs")), (740.0, 300.0));
    let theirs = kind::base64(LAMP.replace("//! The lamp", "//! Something new\n//! The lamp").as_bytes());
    let file = Attachment { data: Some(theirs), ..Attachment::default() };
    let since = drawn.state.now;
    drawn.state.part.files.arrived(&id("src/lamp.rs"), &file, "2", false, std::sync::Arc::new(|| {}));
    next(&mut drawn);
    let words = |shown: &pointing::Shown| match &shown.views[0].what {
        pointing::What::Lines { words, version, .. } => (words.lines().next().unwrap().to_owned(), *version),
        _ => panic!(),
    };
    let before = last(&drawn);
    assert!(before.at <= since);
    assert_eq!(words(&before).0, "//! The lamp at the top of the lighthouse.");
    (0..3).for_each(|_| next(&mut drawn));
    let after = last(&drawn);
    assert_eq!(words(&after).0, "//! Something new");
    assert_ne!(words(&before).1, words(&after).1);
}

#[test]
fn typing_into_a_large_file_makes_the_record_no_larger_than_what_is_on_screen() {
    let mut drawn = runs(one(Look::dark(), a("src/lamp.rs")), (740.0, 300.0));
    let large = format!("{}{}", "x".repeat(5000), "\nlet tide = 1;".repeat(80_000));
    for letters in 0..20 {
        files::typed(&mut drawn.state, &id("src/lamp.rs"), &format!("{letters}{large}"));
        next(&mut drawn);
    }
    let all = record(&drawn.state.part).between(drawn.state.now - 15_000, drawn.state.now).unwrap();
    let sizes: Vec<usize> = all
        .flat_map(|shown| &shown.views)
        .map(|view| match &view.what {
            pointing::What::Lines { words, rows, .. } => words.len() + std::mem::size_of_val(&rows[..]),
            _ => 0,
        })
        .collect();
    assert!(sizes.len() > 10, "each letter is another text");
    assert!(sizes.iter().all(|size| *size < 2000), "{sizes:?}");
}

#[test]
fn a_file_in_an_editor_is_in_the_record_by_its_name() {
    let shown = last(&runs(one(Look::dark(), a("docs/a.reef")), LONE));
    assert!(
        matches!(&shown.views[..], [pointing::View { what: pointing::What::File { path }, .. }] if path == "docs/a.reef")
    );
}

#[test]
fn what_lies_over_the_display_hides_it_from_the_record() {
    let mut drawn = runs(dialog(Look::dark()), (1240.0, 760.0));
    let shown = last(&drawn);
    let [pointing::View { what: pointing::What::File { path }, rect }] = &shown.views[..] else { panic!() };
    assert_eq!(path, "docs/rooms.csv");
    assert!(rect[0] > 100.0 && rect[2] < 930.0, "only the dialog: {rect:?}");
    drawn.state.kept.insert("covered".into(), true.into());
    next(&mut drawn);
    assert!(last(&drawn).views.is_empty());
}

#[test]
fn the_address_of_a_page_of_the_users_own_is_not_in_the_record() {
    let mut stage = one(Look::dark(), a("docs/guide.md"));
    let page = Item::Web { address: "https://bank.example/me".into(), profile: Profile::User };
    show(&mut stage, ROOT, page, Beside::Tab, &mut Tx::default());
    let Some(Done::Sent(Command::Display { input, .. })) = stage.done.last().cloned() else { panic!() };
    let canvas = json!({"revision": 9, "next": 9, "front": 0, "ratio": 0.5,
        "sides": [{"open": "8", "tabs": [{"id": "8", "item": input["item"], "by": "user", "shown": 1}]}]});
    hear(&mut stage, &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) }, &mut Tx::default());
    let shown = last(&runs(stage, LONE));
    assert!(matches!(shown.views[..], [pointing::View { what: pointing::What::Page { address: None }, .. }]));
}

#[test]
fn a_picture_is_written_down_where_it_is_and_not_the_room_around_it() {
    let shown = last(&runs(picture(Look::dark()), LONE));
    let [pointing::View { what: pointing::What::Picture { path }, rect: [_, _, width, height] }] = &shown.views[..]
    else {
        panic!("{}", shown.views.len())
    };
    assert_eq!(path, "docs/map.svg");
    let drawn = include_str!("scenes/map.svg");
    let side = |name: &str| {
        let from = drawn.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
        drawn[from..].split('"').next().unwrap().parse::<f32>().unwrap()
    };
    assert!((width / height - side("width") / side("height")).abs() < 0.01, "{width} by {height}");
}

#[test]
fn code_that_is_longer_than_its_room_scrolls_and_goes_to_the_lines_an_agent_named() {
    let named = Item::File { path: "src/lamp.rs".into(), lines: Some((23, 24)) };
    let mut drawn = drawn(one(Look::dark(), named), (740.0, 300.0));
    assert!(drawn.find("file-0-src/lamp.rs/scroll").is_some(), "there is something to scroll");
    (0..3).for_each(|_| next(&mut drawn));
    let shown = last(&drawn);
    let (_, rows) = lines(&shown);
    assert!(rows.iter().any(|row| row.line == 23), "{rows:?}");
}

/// Points at the middle of what shows `words`.
fn point_at(page: &mut Runtime<Window>, words: &str) {
    let (right, bottom, height) = edges(page, words);
    page.pointer_move(right as f32 - 4.0, (bottom - height / 2.0) as f32);
    (0..3).for_each(|_| _ = page.frame(1.0 / 60.0));
}

/// Does `act`, and draws on as the window does.
fn then(page: &mut Runtime<Window>, act: impl FnOnce(&mut Window, &mut Tx)) {
    // Longer than what closes takes to fade out. Until then it is still drawn, and the wheel can reach it.
    let draws = |page: &mut Runtime<Window>| {
        for _ in 0..30 {
            page.update(|s, tx| _ = poll(s, tx));
            page.wheel(300.0, 300.0, -900.0);
            page.frame(1.0 / 60.0);
        }
    };
    page.update(act);
    draws(page);
    page.pointer_move(1.0, 1.0);
    draws(page);
}

/// The plugin says that no tab is open.
fn empties(s: &mut Window) {
    let empty = json!({"revision": 90, "next": 91, "front": 0, "ratio": 0.5, "sides": []});
    s.part.canvases.changed(ROOT, &empty).unwrap();
}

#[test]
fn a_change_goes_away_under_the_pointer() {
    let item = Item::Asked { request: "per_first_lamp".into(), path: "src/lamp.rs".into() };
    let many: String = (0..6_001).map(|at| format!("+let lamp_{at} = {at};\n")).collect();
    let many = format!("@@ -0,0 +1,6001 @@\n{many}");
    let is_gone =
        |s: &Window| s.part.changes.counts(&changes::Id::Asked("per_first_lamp".into(), "src/lamp.rs".into()));
    for (patch, line) in [(HUNKS, "from_secs(12)"), (&many, "lamp_3 ")] {
        let over = || {
            let mut stage = asked_change(Look::dark());
            let (request, path) = ("per_first_lamp".into(), "src/lamp.rs".into());
            hear(&mut stage, &Update::AskedChange { request, path, patch: patch.into() }, &mut Tx::default());
            show(&mut stage, ROOT, item.clone(), Beside::Over, &mut Tx::default());
            empties(&mut stage);
            let mut page = drawn(stage, LONE);
            point_at(&mut page, line);
            page
        };
        // With Escape, with the ×, and after somebody else answered.
        let mut page = over();
        page.key(KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
        then(&mut page, |_, _| {});
        assert!(is_gone(&page.state).is_none());
        let mut page = over();
        for name in [rune::Key::Tab, rune::Key::Text(" ".into())] {
            page.key(KeyEvent { key: name, mods: rune::Mods::NONE });
            page.frame(1.0 / 60.0);
        }
        then(&mut page, |s, _| close_dialog(s));
        assert!(is_gone(&page.state).is_none());
        let mut page = over();
        click(&mut page, "over-close");
        then(&mut page, |_, _| {});
        assert!(is_gone(&page.state).is_none());
        let mut page = over();
        then(&mut page, |s, tx| hear(s, &Update::Answered("per_first_lamp".into()), tx));
        page.wheel(300.0, 300.0, 1_000_000.0);
        (0..60).for_each(|_| _ = page.frame(1.0 / 60.0));
        point_at(&mut page, line);
        then(&mut page, |s, _| close_dialog(s));
        assert!(is_gone(&page.state).is_none());
        // In a tab, which an agent closes.
        let mut stage = asked_change(Look::dark());
        let (request, path) = ("per_first_lamp".into(), "src/lamp.rs".into());
        hear(&mut stage, &Update::AskedChange { request, path, patch: patch.into() }, &mut Tx::default());
        let mut page = drawn(stage, LONE);
        point_at(&mut page, line);
        then(&mut page, |s, _| empties(s));
        assert!(is_gone(&page.state).is_none());
    }
}

/// Presses `key` and has `act` happen before the window handles it, so that it still goes to what was drawn.
fn too_late(page: &mut Runtime<Window>, key: rune::Key, act: impl FnOnce(&mut Window)) {
    page.key(KeyEvent { key, mods: rune::Mods::NONE });
    act(&mut page.state);
    page.frame(1.0 / 60.0);
    then(page, |_, _| {});
}

#[test]
fn what_the_user_writes_in_goes_away_under_their_hands() {
    let gone = |s: &mut Window, path: &str| {
        s.part.files.unread(&id(path), &Refusal::Failed("There is no such file.".into()));
    };
    let letter = || rune::Key::Text("x".into());
    let types = |page: &mut Runtime<Window>| {
        page.key(KeyEvent { key: letter(), mods: rune::Mods::NONE });
        page.frame(1.0 / 60.0);
    };
    let in_the_editor = || {
        let mut page = drawn(one(Look::dark(), a("src/lamp.rs")), LONE);
        page.pointer_down(300.0, 300.0);
        page.pointer_up(300.0, 300.0);
        page.frame(1.0 / 60.0);
        page
    };
    let mut page = in_the_editor();
    types(&mut page);
    let text = page.state.part.files.page(&id("src/lamp.rs")).expect("it is here").0.to_owned();
    assert!(text.contains('x'), "the text has the keyboard");
    // One without unsaved text, which would stay.
    let mut page = in_the_editor();
    too_late(&mut page, letter(), |s| gone(s, "src/lamp.rs"));
    // A table.
    let mut page = drawn(one(Look::dark(), a("docs/rooms.csv")), LONE);
    let (right, bottom, _) = edges(&page, "The watch room");
    page.pointer_down(right as f32 - 4.0, bottom as f32 - 4.0);
    page.pointer_up(right as f32 - 4.0, bottom as f32 - 4.0);
    page.frame(1.0 / 60.0);
    too_late(&mut page, rune::Key::Down, |s| gone(s, "docs/rooms.csv"));
    // A comment.
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    comment::begin(&mut stage, ROOT, "src/lamp.rs", (1, 1), &mut Tx::default());
    let mut page = drawn(stage, LONE);
    click(&mut page, "comment-words");
    types(&mut page);
    assert_eq!(page.state.part.comments.of(ROOT).map(|comment| &*comment.words.text), Some("x"));
    too_late(&mut page, letter(), |s| _ = s.part.comments.take(ROOT));
    // The address of a page.
    let mut stage = one(Look::dark(), Item::Web { address: "https://example.org/".into(), profile: Profile::Agents });
    stage.part.web.stand_in(PAGE.as_bytes());
    let mut page = drawn(stage, LONE);
    click(&mut page, "address-0");
    page.key(KeyEvent { key: letter(), mods: rune::Mods::NONE });
    assert!(page.state.part.web.let_go(), "the address has the keyboard");
    (0..4).for_each(|_| _ = page.frame(1.0 / 60.0));
    // Escape and a letter right after it, before the window draws again.
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    comment::begin(&mut stage, ROOT, "src/lamp.rs", (1, 1), &mut Tx::default());
    let mut page = drawn(stage, LONE);
    click(&mut page, "comment-words");
    page.key(KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
    types(&mut page);
    assert!(page.state.part.comments.is_empty());
}

#[test]
fn a_change_that_is_gone_has_no_files() {
    let (mut all, id) = (changes::All::default(), changes::Id::Asked("per_gone".into(), "a.md".into()));
    assert!(all.state(&id).files().is_empty() && all.state_mut(&id).files().is_empty());
}

#[test]
fn a_page_that_opened_on_a_display_that_is_empty_again_asks_for_nothing() {
    let mut stage = guide(Look::dark());
    let page = Item::Web { address: "https://example.org/".into(), profile: Profile::User };
    show(&mut stage, ROOT, page, Beside::Tab, &mut Tx::default());
    let ticket = Some(Ticket(stage.done.len() as u64));
    empties(&mut stage);
    let answer = Ok(json!({"revision": 9, "next": 10, "front": 0, "ratio": 0.5, "sides": []}));
    hear(&mut stage, &Update::Display { ticket, session: ROOT.into(), answer }, &mut Tx::default());
    assert!(stage.part.canvases.get(ROOT).is_some_and(|canvas| canvas.sides.is_empty()));
}

#[test]
fn a_page_that_this_computer_refuses_says_why_and_can_be_tried_again() {
    let mut stage = one(Look::dark(), a("docs/page.html"));
    stage.part.web.refuse();
    // It was open, and opens anew with what is in the file now.
    let file = Attachment { data: Some(kind::base64(b"<p>Hello")), ..Attachment::default() };
    stage.part.files.arrived(&id("docs/page.html"), &file, "2", false, std::sync::Arc::new(|| {}));
    let mut page = drawn(stage, LONE);
    then(&mut page, |_, _| {});
    let says = words(&mut page);
    assert!(says.contains("This page can't be shown") && says.contains("Too many open files"), "{says}");
    // It is tried again, and refused again.
    click(&mut page, "web-again");
    then(&mut page, |_, _| {});
    assert!(words(&mut page).contains("This page can't be shown"));
    // No longer. Nothing opens it here, because that would start a browser.
    click(&mut page, "web-again");
    assert!(words(&mut page).contains("Opening the page"));
}

/// What the window writes down now, by its names.
fn copied(s: &mut Window) -> Vec<(String, Option<serde_json::Value>)> {
    copies::changed(s).into_iter().map(|(name, make)| (name, make.map(|make| make()))).collect()
}

/// Nothing else happens then: no mouse, no answer.
#[test]
fn that_agents_wait_goes_away_by_itself() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    files::typed(&mut stage, &id("src/lamp.rs"), "my words");
    stage.now += 1_000;
    poll(&mut stage, &mut Tx::default());
    stage.part.files.written(&id("src/lamp.rs"), "2");
    poll(&mut stage, &mut Tx::default());
    stage.now += QUIET - 1_001;
    poll(&mut stage, &mut Tx::default());
    assert!(!poll(&mut stage, &mut Tx::default()), "nothing changes");
    stage.now += 1;
    assert!(poll(&mut stage, &mut Tx::default()), "it is drawn again");
    assert!(!words(&mut drawn(stage, LONE)).contains("Agents wait"));
}

#[test]
fn what_changed_is_copied_once_and_goes_when_it_is_saved() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    assert!(copied(&mut stage).is_empty() && !copies::waits(&stage));
    files::typed(&mut stage, &id("src/lamp.rs"), "my words");
    assert!(copies::waits(&stage));
    let first = copied(&mut stage);
    let [(name, Some(copy))] = &first[..] else { panic!("{first:?}") };
    assert_eq!((&copy["unsaved"][0]["path"], &copy["unsaved"][0]["text"]), (&json!("src/lamp.rs"), &json!("my words")));
    assert!(copied(&mut stage).is_empty(), "nothing changed since");
    // The next window has it, also when it hears of it twice.
    let mut next = guide(Look::dark());
    copies::take_over(&mut next, copy.clone()).unwrap();
    copies::take_over(&mut next, copy.clone()).unwrap();
    let again = copied(&mut next);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].1.as_ref().unwrap()["unsaved"].as_array().unwrap().len(), 1);
    // It is written, and the copy goes.
    stage.now += QUIET;
    poll(&mut stage, &mut Tx::default());
    stage.part.files.written(&id("src/lamp.rs"), "2");
    assert!(copies::waits(&stage), "until the copy is gone");
    assert!(matches!(&copied(&mut stage)[..], [(gone, None)] if gone == name));
    assert!(!copies::waits(&stage) && copies::take_over(&mut stage, json!({"odd": 1})).is_err());
}

#[test]
fn a_half_written_comment_survives_the_window() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    comment::begin(&mut stage, ROOT, "src/lamp.rs", (3, 5), &mut Tx::default());
    assert!(copied(&mut stage).is_empty(), "it has no words yet");
    let mut page = drawn(stage, LONE);
    click(&mut page, "comment-words");
    for letter in ["l", "a", "m", "p"] {
        page.key(KeyEvent { key: rune::Key::Text(letter.into()), mods: rune::Mods::NONE });
    }
    page.frame(1.0 / 60.0);
    // One in another conversation doesn't push it out.
    page.update(|s, tx| comment::begin(s, "ses_other", "src/lamp.rs", (1, 1), tx));
    let copy = copied(&mut page.state).pop().and_then(|(_, copy)| copy).expect("it changed");
    // After a crash, and after a window that closed.
    for closed in [false, true] {
        let mut next = one(Look::dark(), a("src/lamp.rs"));
        if closed {
            read_what_is_kept(&mut page.state, &mut next);
        } else {
            copies::take_over(&mut next, copy.clone()).unwrap();
        }
        let says = |done: &Done| matches!(done, Done::Said(words) if words.contains("didn't finish") && words.contains("src/lamp.rs"));
        assert!(next.done.iter().any(says), "{closed}: {:?}", next.done);
        let mut next = drawn(next, LONE);
        assert!(words(&mut next).contains("lines 3 to 5"), "{closed}");
        next.state.done.clear();
        click(&mut next, "comment-add");
        let lamp = Insert::Comment { path: "src/lamp.rs".into(), lines: (3, 5), text: "lamp".into() };
        assert!(
            matches!(&next.state.done[..], [Done::Inserted(_, insert)] if *insert == lamp),
            "{:?}",
            next.state.done
        );
        assert!(matches!(&copied(&mut next.state)[..], [] | [(_, None)]));
    }
}

/// `next` opens after `before` closed.
fn read_what_is_kept(before: &mut Window, next: &mut Window) {
    hear(before, &Update::Connected, &mut Tx::default());
    for (part, kept) in to_keep(before) {
        next.kept.insert(part.into(), kept);
    }
    next.part.restored = false;
    hear(next, &Update::Connected, &mut Tx::default());
}

/// The plugin knows only a name for a page of the user's. It is no address, and the browser never looks for it on the web.
#[test]
fn a_page_of_the_users_keeps_its_name_on_the_other_side() {
    let web = |address: &str| Item::Web { address: address.into(), profile: Profile::User };
    let mut stage = shows(Look::dark(), &[]);
    let shown = |stage: &Window| asked(stage).last().unwrap().1["item"]["address"].as_str().unwrap().to_owned();
    show(&mut stage, ROOT, web("https://example.org/lamps"), Beside::Tab, &mut Tx::default());
    let name = shown(&stage);
    show(&mut stage, ROOT, web(&name), Beside::Side, &mut Tx::default());
    assert_eq!(shown(&stage), name);
    assert_eq!(stage.part.mine.address(&name), Some("https://example.org/lamps"));
    // Whatever goes wrong, a name leads to no other name.
    let page = Mine { session: ROOT.into(), address: name, passing: false };
    let odd = stage.part.mine.name(page, "page-odd".into());
    assert_eq!(stage.part.mine.address(&odd), None);
}

/// They were in it, so it stays, and they hear why.
#[test]
fn a_tab_that_its_agent_closed_says_so() {
    let mut stage = one(Look::dark(), a("src/lamp.rs"));
    let mut shows = |closed: bool| {
        let mut tab = json!({"id": "1", "item": a("src/lamp.rs"), "by": "agent", "shown": 1});
        if closed {
            tab["closed"] = true.into();
        }
        let sides = json!([{"open": "1", "tabs": [tab]}]);
        let canvas = json!({"revision": 9, "next": 2, "front": 0, "ratio": 0.5, "sides": sides});
        hear(
            &mut stage,
            &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) },
            &mut Tx::default(),
        );
        words(&mut drawn(std::mem::replace(&mut stage, one(Look::dark(), a("src/lamp.rs"))), LONE))
    };
    assert!(!shows(false).contains("The agent closed this."));
    let says = shows(true);
    assert!(says.contains("The agent closed this.") && says.contains("const TURN"), "{says}");
}

/// The plugin hears it as soon as the keyboard is there, and then each minute. Agents may cover the tab again when it is
/// elsewhere: 30 seconds after the last letter, or at once when nothing was typed or the message is sent.
#[test]
fn agents_leave_the_tab_alone_that_the_user_is_in() {
    let mut stage = chat(Look::dark());
    let Item::Chat { session: chat } = thread(&stage) else { unreachable!("it shows a chat") };
    let path = format!("window/display-{ROOT}/side-0/anything/input");
    let told = |s: &mut Window| -> Vec<i64> {
        let now = s.now;
        let calls = std::mem::take(&mut s.done).into_iter().filter_map(|done| match done {
            Done::Sent(Command::Display { method, input, .. }) if method == "typing" => {
                assert!(input["tab"].is_string() && input["path"].is_null());
                Some(input["until"].as_i64().unwrap())
            }
            _ => None,
        });
        calls.map(|until| if until == 0 { 0 } else { until - now }).collect()
    };
    let hold = |s: &mut Window, path: Option<&str>, types, after| {
        s.now += after;
        held::poll(s, path, types, &mut Tx::default());
        told(s)
    };
    let (there, gone) = (Some(&*path), Some("window/chat/input"));
    told(&mut stage);
    let nothing = Vec::<i64>::new();
    assert_eq!(hold(&mut stage, None, false, 0), nothing, "they only look at it");
    assert_eq!(hold(&mut stage, gone, true, 0), nothing, "they type elsewhere");
    // They click into it, and out again.
    assert_eq!(hold(&mut stage, there, false, 0), [90_000]);
    assert_eq!(hold(&mut stage, None, false, 0), [0]);
    // They wait for an hour, such as at a prompt.
    assert_eq!(hold(&mut stage, there, true, 0), [90_000]);
    assert_eq!(hold(&mut stage, there, true, 1_000), nothing);
    let hour: Vec<i64> = (0..3600).flat_map(|_| hold(&mut stage, there, false, 1_000)).collect();
    assert_eq!(hour.len(), 60);
    assert!(hour.iter().all(|until| *until == 90_000));
    // They go elsewhere.
    assert_eq!(hold(&mut stage, gone, true, 0), [0]);
    assert_eq!(hold(&mut stage, gone, true, 100_000), nothing);
    // Back, and gone within 30 seconds.
    assert_eq!(hold(&mut stage, there, true, 0), [90_000]);
    assert_eq!(hold(&mut stage, gone, false, 29_000), nothing);
    assert_eq!(hold(&mut stage, gone, false, 1_000), [0]);
    // It is sent. They are still there, and leave.
    assert_eq!(hold(&mut stage, there, true, 0), [90_000]);
    held::sent(&mut stage, "ses_other");
    assert_eq!(hold(&mut stage, gone, false, 0), nothing);
    held::sent(&mut stage, &chat);
    assert_eq!(hold(&mut stage, there, false, 0), nothing);
    assert_eq!(hold(&mut stage, gone, false, 0), [0]);
    // A server that started again has forgotten it.
    assert_eq!(hold(&mut stage, there, true, 0), [90_000]);
    hear(&mut stage, &Update::Connected, &mut Tx::default());
    assert_eq!(hold(&mut stage, there, false, 1_000), [90_000]);
    assert_eq!(hold(&mut stage, gone, false, 30_000), [0]);
    // An editor is a tab like the others. What they type there also keeps agents from changing the file, by its path.
    let mut file = one(Look::dark(), a("src/lamp.rs"));
    told(&mut file);
    assert_eq!(hold(&mut file, there, false, 0), [90_000]);
    // A terminal that they opened is theirs before it is ready.
    let item = Item::Terminal { name: "Terminal 1".into(), id: None };
    let mut opening = one(Look::dark(), item.clone());
    opened::by_user(&mut opening, ROOT, &item);
    told(&mut opening);
    assert_eq!(hold(&mut opening, None, false, 0), [90_000]);
    opened::let_go(&mut opening);
    assert_eq!(hold(&mut opening, None, false, 0), [0]);
}

#[test]
fn what_an_agent_shows_behind_another_tab_is_marked_until_it_is_seen() {
    let mut drawn = drawn(waiting(Look::dark()), LONE);
    let tabs = |drawn: &mut Runtime<Window>| -> Vec<String> {
        let tree = drawn.accessibility_tree();
        let new = tree.nodes.iter().filter_map(|(_, node)| node.label()).filter(|label| label.ends_with(", new"));
        new.map(str::to_owned).collect()
    };
    assert_eq!(tabs(&mut drawn).len(), 2, "and not the one that was there before");
    click(&mut drawn, "tab-8");
    drawn.update(|s, tx| _ = poll(s, tx));
    drawn.frame(1.0 / 60.0);
    assert_eq!(tabs(&mut drawn).len(), 1);
    // Back in the chat, it is still seen.
    drawn.update(|s, _| s.part.canvases.open(ROOT, "1"));
    drawn.frame(1.0 / 60.0);
    assert_eq!(tabs(&mut drawn).len(), 1);
}

/// The menu of the other mouse button on a tab. `pick` picks in it.
fn in_menu_of(drawn: &mut Runtime<Window>, tab: &str, pick: fn(&mut Window, rune::PopupMenuRequest, &mut Tx)) {
    drawn.state.done.clear();
    drawn.set_on_popup_menu(Some(pick));
    let (x, y) = drawn.find(tab).expect("the tab is there");
    drawn.pointer_move(x, y);
    drawn.secondary_down(x, y);
    drawn.secondary_up(x, y);
    (0..5).for_each(|_| _ = drawn.frame(1.0 / 60.0));
}

#[test]
fn a_tab_has_a_menu_and_closes_with_the_middle_button() {
    let files = &[&[(a("docs/guide.md"), true), (a("src/lamp.rs"), false), (changes(), false)][..]];
    let mut drawn = drawn(shows(Look::dark(), files), LONE);
    let tab = |drawn: &Runtime<Window>, at: usize| {
        let id = drawn.state.part.canvases.get(ROOT).unwrap().sides[0].tabs[at].id.clone();
        (format!("tab-{id}"), id)
    };
    let ((guide, first), (lamp, second), (_, third)) = (tab(&drawn, 0), tab(&drawn, 1), tab(&drawn, 2));
    let closed = |drawn: &Runtime<Window>| -> Vec<String> {
        let closes = asked(&drawn.state).into_iter().filter(|(method, _)| method == "close");
        closes.map(|(_, input)| input["tab"].as_str().unwrap().to_owned()).collect()
    };
    in_menu_of(&mut drawn, &lamp, |_, _, tx| tx.resolve_popup_menu(Some("copy")));
    assert_eq!(drawn.take_copy_request().expect("the path").to_string(), "src/lamp.rs");
    in_menu_of(&mut drawn, &lamp, |_, _, tx| tx.resolve_popup_menu(Some("close")));
    assert_eq!(closed(&drawn), std::slice::from_ref(&second));
    in_menu_of(&mut drawn, &guide, |_, _, tx| tx.resolve_popup_menu(Some("others")));
    assert_eq!(closed(&drawn), [second.clone(), third]);
    in_menu_of(&mut drawn, &lamp, |_, _, tx| tx.resolve_popup_menu(Some("beside")));
    let (method, input) = asked(&drawn.state).pop().unwrap();
    assert_eq!((&*method, &input["beside"], &input["item"]["path"]), ("show", &json!(true), &json!("src/lamp.rs")));
    // The wheel closes it, and goes nowhere first.
    drawn.state.done.clear();
    let (x, y) = drawn.find(&guide).unwrap();
    drawn.pointer_move(x, y);
    drawn.button_down(x, y, rune::PointerButton::Middle);
    drawn.button_up(x, y, rune::PointerButton::Middle);
    drawn.frame(1.0 / 60.0);
    assert_eq!(closed(&drawn), [first]);
    assert!(asked(&drawn.state).iter().all(|(method, _)| method != "open"));
}

/// Presses the tab `tab`, and lets it go over `to`.
fn drags(drawn: &mut Runtime<Window>, tab: &str, to: &str) -> Option<Value> {
    drawn.state.done.clear();
    let (x, y) = drawn.find(tab).expect("the tab is there");
    drawn.pointer_move(x, y);
    drawn.pointer_down(x, y);
    for step in 1..6 {
        drawn.pointer_move(x + 4.0 * step as f32, y);
        drawn.frame(1.0 / 60.0);
    }
    let (x, y) = drawn.find(to).unwrap_or_else(|| panic!("nothing is dropped on {to}"));
    drawn.pointer_move(x, y);
    drawn.frame(1.0 / 60.0);
    drawn.pointer_up(x, y);
    (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert!(drawn.find("half").is_none(), "it is offered only while something is dragged");
    let asked = asked(&drawn.state);
    assert!(asked.iter().all(|(method, _)| method == "move"), "a drag is no click: {asked:?}");
    asked.into_iter().next().map(|(_, input)| input)
}

#[test]
fn tabs_are_dragged_to_another_place_and_to_the_other_side() {
    let files = &[&[(a("docs/guide.md"), true), (a("src/lamp.rs"), false), (changes(), false)][..]];
    let mut row = drawn(shows(Look::dark(), files), (1400.0, 800.0));
    let id = |drawn: &Runtime<Window>, side: usize, at: usize| {
        drawn.state.part.canvases.get(ROOT).unwrap().sides[side].tabs[at].id.clone()
    };
    let (first, second, third) = (id(&row, 0, 0), id(&row, 0, 1), id(&row, 0, 2));
    let tab = |id: &str| format!("tab-{id}");
    let moves = |tab: &str, side: usize, before: Option<&str>| {
        let mut moves = json!({"session": ROOT, "tab": tab, "side": side});
        before.into_iter().for_each(|before| moves["before"] = before.into());
        Some(moves)
    };
    // To the left it takes the place of that one, and to the right too.
    assert_eq!(drags(&mut row, &tab(&third), &tab(&first)), moves(&third, 0, Some(&first)));
    assert_eq!(drags(&mut row, &tab(&first), &tab(&second)), moves(&first, 0, Some(&third)));
    assert_eq!(drags(&mut row, &tab(&first), &tab(&third)), moves(&first, 0, None));
    assert_eq!(drags(&mut row, &tab(&first), "end-of-tabs-0"), moves(&first, 0, None));
    assert_eq!(drags(&mut row, &tab(&second), "half"), moves(&second, 1, None));
    assert_eq!(drags(&mut row, &tab(&second), &tab(&second)), None);
    // Between two sides.
    let sides = &[&[(a("docs/guide.md"), true), (a("docs/rooms.csv"), false)][..], &[(a("src/lamp.rs"), true)]];
    let mut both = drawn(shows(Look::dark(), sides), (1400.0, 800.0));
    let (guide, lamp) = (id(&both, 0, 0), id(&both, 1, 0));
    assert_eq!(drags(&mut both, &tab(&guide), &tab(&lamp)), moves(&guide, 1, Some(&lamp)));
    assert_eq!(drags(&mut both, &tab(&guide), "end-of-tabs-1"), moves(&guide, 1, None));
}

#[test]
fn a_file_in_the_tree_has_a_menu() {
    let mut drawn = drawn(one(Look::dark(), Item::Folder { path: String::new() }), LONE);
    let row = |drawn: &Runtime<Window>, name: &str| {
        let is = |one: &rune::ElementInfo| one.text.as_deref() == Some(name);
        let [x, y, wide, high] = drawn.elements().into_iter().find(is).unwrap_or_else(|| panic!("no {name}")).rect;
        (x + wide / 2.0, y + high / 2.0)
    };
    let picks = |drawn: &mut Runtime<Window>, name: &str, pick: fn(&mut Window, rune::PopupMenuRequest, &mut Tx)| {
        drawn.state.done.clear();
        drawn.set_on_popup_menu(Some(pick));
        let (x, y) = row(drawn, name);
        drawn.pointer_move(x, y);
        drawn.secondary_down(x, y);
        drawn.secondary_up(x, y);
        (0..5).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        asked(&drawn.state).pop().map(|(_, input)| (input["item"].clone(), input["beside"] == true))
    };
    let docs = json!({"kind": "folder", "path": "docs"});
    assert_eq!(picks(&mut drawn, "docs", |_, _, tx| tx.resolve_popup_menu(Some("open"))), Some((docs, false)));
    assert_eq!(picks(&mut drawn, "docs", |_, _, tx| tx.resolve_popup_menu(Some("copy"))), None);
    assert_eq!(drawn.take_copy_request().expect("the path").to_string(), "docs");
}

/// It closes only when it has said that there is nothing to lose in it.
#[test]
fn a_page_that_was_asked_before_it_closed_opens_again() {
    let page = Item::Web { address: "https://example.org/a".into(), profile: Profile::Agents };
    let mut stage = shows(Look::dark(), &[&[(page.clone(), true)]]);
    let tab = stage.part.canvases.get(ROOT).unwrap().tabs().next().unwrap().id.clone();
    shortcuts::close_asked(&mut stage, ROOT, &tab);
    assert_eq!(stage.part.closed, [(ROOT.to_owned(), page)]);
    // Somebody else closed the tab meanwhile.
    stage.part.closed.clear();
    shortcuts::close_asked(&mut stage, ROOT, "gone");
    assert_eq!(stage.part.closed, []);
}

/// The last one first, and none that is open by now.
#[test]
fn closed_tabs_open_again() {
    let mut stage =
        shows(Look::dark(), &[&[(a("docs/guide.md"), true), (a("src/lamp.rs"), false), (changes(), false)]]);
    let tabs: Vec<Tab> = stage.part.canvases.get(ROOT).unwrap().tabs().cloned().collect();
    tabs.iter().for_each(|tab| shortcuts::close(&mut stage, ROOT, &tab.id, &tab.item));
    // Only the first is still there.
    let first = json!({"id": tabs[0].id, "item": tabs[0].item, "by": "user", "shown": 1});
    let sides = json!([{"open": tabs[0].id, "tabs": [first]}]);
    let canvas = json!({"revision": 90, "next": 91, "front": 0, "ratio": 0.5, "sides": sides});
    hear(&mut stage, &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) }, &mut Tx::default());
    let mut reopens = || {
        stage.done.clear();
        assert_eq!(shortcut(&mut stage, keys::REOPEN, None, &mut Tx::default()), Pressed::Done);
        asked(&stage).pop().map(|(_, input)| input["item"].clone())
    };
    assert_eq!(reopens(), Some(serde_json::to_value(changes()).unwrap()));
    assert_eq!(reopens(), Some(serde_json::to_value(a("src/lamp.rs")).unwrap()));
    assert_eq!(reopens(), None);
}

#[test]
fn a_row_without_room_has_a_list_of_all_tabs() {
    let files = ["docs/guide.md", "src/lamp.rs", "docs/rooms.csv", "docs/map.svg", "plan.md", "notes.md"];
    let tabs: Vec<(Item, bool)> = files.iter().enumerate().map(|(at, path)| (a(path), at == 0)).collect();
    let mut wide = drawn(shows(Look::dark(), &[&tabs]), (1400.0, 800.0));
    let mut narrow = drawn(shows(Look::dark(), &[&tabs]), (420.0, 800.0));
    for drawn in [&mut wide, &mut narrow] {
        (0..5).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    }
    assert!(wide.find("all-tabs-0").is_none());
    let last = narrow.state.part.canvases.get(ROOT).unwrap().sides[0].tabs[5].id.clone();
    narrow.set_on_popup_menu(Some(|_, menu, tx| {
        assert_eq!(menu.menu().entries().len(), 6);
        tx.resolve_popup_menu(Some("5"));
    }));
    narrow.state.done.clear();
    click(&mut narrow, "all-tabs-0");
    (0..5).for_each(|_| _ = narrow.frame(1.0 / 60.0));
    assert_eq!(last, "5", "the scenes number them from 0");
    assert_eq!(narrow.state.part.canvases.get(ROOT).unwrap().sides[0].open, last);
}

#[test]
fn new_tabs_that_are_out_of_sight_are_counted_and_lead_there() {
    let mut stage = waiting(Look::dark());
    let known = stage.part.canvases.get(ROOT).unwrap().clone();
    let mut tabs = vec![json!({"id": "1", "item": known.sides[0].front().item, "by": "agent", "shown": 1})];
    let new = |at: usize| json!({"id": format!("{}", at + 20), "item": a(&format!("docs/a-long-name-{at}.md")), "by": "agent", "shown": 3});
    tabs.extend((0..8).map(new));
    let sides = json!([{"open": "1", "tabs": tabs}]);
    let canvas = json!({"revision": 3, "next": 40, "front": 0, "ratio": 0.5, "sides": sides});
    let shown = Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) };
    hear(&mut stage, &shown, &mut Tx::default());
    let mut drawn = drawn(stage, LONE);
    let settle = |drawn: &mut Runtime<Window>| {
        for _ in 0..40 {
            drawn.update(|s, tx| _ = poll(s, tx));
            drawn.frame(1.0 / 60.0);
        }
    };
    let says = |drawn: &mut Runtime<Window>| {
        let tree = drawn.accessibility_tree();
        let labels = tree.nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned));
        labels.into_iter().find(|label| label.ends_with("out of sight"))
    };
    drawn.update(|s, tx| _ = poll(s, tx));
    drawn.frame(1.0 / 60.0);
    assert_eq!(says(&mut drawn), None, "it isn't known in the first frame");
    settle(&mut drawn);
    let count = |says: Option<String>| says.map_or(0, |says| says.split(' ').next().unwrap().parse::<usize>().unwrap());
    let before = count(says(&mut drawn));
    assert!((3..8).contains(&before), "{before}");
    click(&mut drawn, "beyond-0");
    settle(&mut drawn);
    assert!(drawn.presented(&format!("tab-{}", 28 - before)).is_some());
    // Those that went out of sight on the other side count too.
    assert!(count(says(&mut drawn)) > 0);
    // A plain wheel over the row moves it too.
    let first = |drawn: &Runtime<Window>| drawn.presented("tab-20").expect("it is in the row").0[0];
    let (left, (x, y)) = (first(&drawn), (LONE.0 / 2.0, 20.0));
    drawn.pointer_move(x, y);
    drawn.wheel_event(rune::WheelEvent::new(0.0, 60.0).at(x, y));
    settle(&mut drawn);
    assert!(first(&drawn) > left, "{} and {left}", first(&drawn));
    // With room for all, there is nothing to say.
    drawn.set_viewport((3000.0, 860.0), 1.0);
    settle(&mut drawn);
    assert_eq!(says(&mut drawn), None);
}

/// Once an address is on its way, what is typed next is for the page, whatever comes of it.
#[test]
fn an_address_that_was_entered_gets_no_more_letters() {
    let first = Item::Web { address: "https://example.org/".into(), profile: Profile::Agents };
    for (fails, went_on) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut stage = one(Look::dark(), first.clone());
        poll(&mut stage, &mut Tx::default());
        if went_on {
            stage.part.went(ROOT, "0", "https://example.org/", "https://example.org/b");
        }
        stage.part.web.last_failed(fails.then(|| "ERR_CONNECTION_REFUSED".into()));
        let mut page = drawn(stage, LONE);
        page.poll = Some(|s, _, tx| poll(s, tx));
        let press = |page: &mut Runtime<Window>, key: rune::Key| {
            page.key(KeyEvent { key, mods: rune::Mods::NONE });
            (0..4).for_each(|_| _ = page.frame(1.0 / 60.0));
        };
        click(&mut page, "address-0");
        press(&mut page, rune::Key::Command('a'));
        "example.org/c".chars().for_each(|letter| press(&mut page, rune::Key::Text(letter.to_string())));
        press(&mut page, rune::Key::Enter);
        let case = format!("fails: {fails}, went on: {went_on}");
        assert_eq!(opened::opening(&page.state).map(|(_, item)| item), Some(&first), "{case}: it is on its way");
        "lamps".chars().for_each(|letter| press(&mut page, rune::Key::Text(letter.to_string())));
        let focused = page.elements().into_iter().find(|one| one.focused && one.path.contains("address-0"));
        assert!(focused.is_none(), "{case}: the field still has the keyboard");
        let tree = page.accessibility_tree();
        let values: Vec<&str> = tree.nodes.iter().filter_map(|(_, node)| node.value()).collect();
        assert!(!values.iter().any(|value| value.contains("lamps")), "{case}: {values:?}");
    }
}

/// What stands before a site can be a password, and nobody else gets it.
#[test]
fn an_address_with_a_password_stays_in_its_field_and_says_why() {
    let mut stage = guide(Look::dark());
    empties(&mut stage);
    let mut page = drawn(stage, LONE);
    click(&mut page, "display-address");
    for letter in "ada:4711@example.org".chars() {
        page.key(KeyEvent { key: rune::Key::Text(letter.to_string()), mods: rune::Mods::NONE });
    }
    page.state.done.clear();
    page.key(KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE });
    (0..4).for_each(|_| _ = page.frame(1.0 / 60.0));
    assert!(words(&mut page).contains("a name or a password stands before the site"), "{}", words(&mut page));
    assert_eq!(page.state.done, [], "nothing opens");
    assert_eq!(page.state.part.address.text, "ada:4711@example.org");
}

/// Enter on an address that leads to no page says so and leaves the field as it is: what is typed next is for it, too.
#[test]
fn an_address_that_opens_nothing_stays_in_its_field_with_the_keyboard() {
    let press = |page: &mut Runtime<Window>, key: rune::Key| {
        page.key(KeyEvent { key, mods: rune::Mods::NONE });
        (0..4).for_each(|_| _ = page.frame(1.0 / 60.0));
    };
    let mut open = one(Look::dark(), Item::Web { address: "https://example.org/".into(), profile: Profile::Agents });
    open.part.web.stand_in(PAGE.as_bytes());
    let mut empty = guide(Look::dark());
    empties(&mut empty);
    for (stage, field) in [(open, "address-0"), (empty, "display-address")] {
        let mut page = drawn(stage, LONE);
        click(&mut page, field);
        press(&mut page, rune::Key::Command('a'));
        for letter in "about:config".chars() {
            press(&mut page, rune::Key::Text(letter.to_string()));
        }
        press(&mut page, rune::Key::Enter);
        // Long enough to read it. The cursor blinks meanwhile.
        (0..300).for_each(|_| _ = page.frame(1.0 / 60.0));
        let on = |page: &Runtime<Window>| {
            page.elements().into_iter().any(|one| one.focused && !one.exiting && one.path.contains(field))
        };
        assert!(on(&page) && words(&mut page).contains("can't be opened here"), "{field}: {}", words(&mut page));
        click(&mut page, field);
        press(&mut page, rune::Key::End);
        press(&mut page, rune::Key::Text("x".into()));
        let tree = page.accessibility_tree();
        let values: Vec<&str> = tree.nodes.iter().filter_map(|(_, node)| node.value()).collect();
        assert!(on(&page) && values.iter().any(|value| value.ends_with("about:configx")), "{field}: {values:?}");
        assert!(!words(&mut page).contains("can't be opened here"), "{field}: it is another one now");
    }
}

/// A change of `lines` lines, each with `word`.
fn long_change(lines: u32, word: &str) -> types::Change {
    let new: String = (0..lines).map(|at| format!("+{word} {at} turns above the harbor\n")).collect();
    types::Change {
        path: "lamp.txt".into(),
        change: types::ChangeKind::Added,
        added: lines,
        removed: 0,
        patch: Some(format!("@@ -0,0 +1,{lines} @@\n{new}")),
    }
}

/// With 100,000 lines the window stood still for 150 ms, each time an agent had finished.
#[test]
fn large_changes_are_read_on_another_thread_and_the_old_lines_stay_until_then() {
    let id = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    let (tell, woken) = std::sync::mpsc::channel();
    let waker: types::agents::Waker = std::sync::Arc::new(move || _ = tell.send(()));
    let wait = |all: &mut changes::All| {
        woken.recv_timeout(std::time::Duration::from_secs(60)).expect("it wakes the window");
        assert!(all.take_read(&waker));
    };
    let first = |all: &changes::All| all.state(&id).files()[0].hunks[0].lines[0].text.to_string();
    let mut all = changes::All::default();
    all.arrived(&id, &[long_change(3, "Small")], &waker);
    assert!(first(&all).starts_with("Small 0"), "a small one is there at once");

    changes::READ.set(0);
    all.arrived(&id, &[long_change(20_000, "Large")], &waker);
    // More comes while it is read. Only the newest of that counts.
    for word in ["Between", "Newest"] {
        all.arrived(&id, &[long_change(20_000, word)], &waker);
    }
    let mut seen = vec![first(&all)];
    while !first(&all).starts_with("Newest") {
        wait(&mut all);
        seen.push(first(&all));
    }
    assert!(!seen.iter().any(|line| line.starts_with("Between")), "{seen:?}");
    assert_eq!((all.counts(&id), changes::READ.get()), (Some((20_000, 0)), 0), "this thread read nothing");

    // The same again costs nothing, and what is read when the next look fails doesn't hide that.
    all.arrived(&id, &[long_change(20_000, "Newest")], &waker);
    assert!(!all.take_read(&waker));
    all.arrived(&id, &[long_change(20_000, "Late")], &waker);
    all.failed(&id, &Refusal::Failed("no connection".into()));
    woken.recv_timeout(std::time::Duration::from_secs(60)).expect("the thread ends");
    assert!(!all.take_read(&waker) && all.counts(&id).is_none());
}

#[test]
fn a_comment_follows_its_line_when_large_changes_come() {
    let id = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    let mut page = drawn(one(Look::dark(), Item::Changes { since: Since::LastCommit }), LONE);
    page.update(|s, tx| comment::begin_on(s, ROOT, "src/lamp.rs", (6, 6), false, tx));
    let places = |page: &Runtime<Window>| {
        let state = page.state.part.changes.state(&id);
        let names = state.annotations().iter().map(|at| (state.files()[at.file].new_path.clone(), at.at.line));
        names.collect::<Vec<_>>()
    };
    let there = [(Some("src/lamp.rs".to_owned()), 6)];
    assert_eq!(places(&page), there);
    let lamp = Change { path: "src/lamp.rs".into(), ..long_change(9, "Lamp") };
    let waker = page.state.waker();
    page.state.part.changes.arrived(&id, &[long_change(20_000, "Large"), lamp], &waker);
    let begun = std::time::Instant::now();
    while !changes::poll(&mut page.state) {
        assert!(begun.elapsed().as_secs() < 60, "they are read");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(page.state.part.changes.state(&id).files().len(), 2);
    assert_eq!(places(&page), there, "the other file stands before it now");
}

// What was made before

/// The paths of the recent files on screen, from top to bottom.
fn offered(drawn: &Runtime<Window>) -> Vec<String> {
    let elements = drawn.elements();
    let place = |path: &str| {
        // As Rune writes a key into a path.
        let ends = format!("recent-{}", path.replace('/', "%2F"));
        elements.iter().find(|one| !one.exiting && one.path.ends_with(&ends)).map(|one| (one.rect[1], path.to_owned()))
    };
    let mut rows: Vec<(f32, String)> = FILES.iter().filter_map(|(path, ..)| place(path)).collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, path)| path).collect()
}

fn height(drawn: &Runtime<Window>, key: &str) -> f32 {
    drawn.find(key).unwrap_or_else(|| panic!("{key} is there")).1
}

/// On the page of an empty display, and above something.
#[test]
fn what_was_made_last_stands_above_what_can_be_made() {
    for scene in [recent, recent_plus] {
        let mut drawn = drawn(scene(Look::dark()), (900.0, 1400.0));
        let newest: Vec<&str> = FILES.iter().take(5).map(|(path, ..)| *path).collect();
        assert_eq!(offered(&drawn), newest);
        assert!(height(&drawn, "recent-docs/stairs.blend") < height(&drawn, "recent-all"));
        assert!(height(&drawn, "recent-all") < height(&drawn, "new-Document"));
        let says = words(&mut drawn);
        for name in [
            "Recent",
            "Whiteboard 2, whiteboard, changed 4 min ago",
            "lamps, sheet, changed 3 days ago",
            "All recent files",
        ] {
            assert!(says.contains(name), "{name}: {says}");
        }
        click(&mut drawn, "recent-docs/lamps.sheet.json");
        let (method, input) = asked(&drawn.state).pop().unwrap();
        assert_eq!((&*method, &input["item"]["path"]), ("show", &json!("docs/lamps.sheet.json")));
        assert_eq!(input["beside"], false);
    }
}

#[test]
fn nothing_was_made_so_there_is_no_group() {
    for stage in [shows(Look::dark(), &[]), plus(Look::dark())] {
        let mut drawn = drawn(stage, (900.0, 1100.0));
        assert!(asked(&drawn.state).iter().any(|(method, _)| method == "recent"));
        assert!(!words(&mut drawn).contains("Recent"));
    }
}

/// A few need no "All".
#[test]
fn all_is_there_only_when_there_are_more() {
    for (count, is_there) in [(5, false), (6, true)] {
        let mut stage = shows(Look::dark(), &[]);
        with_made(&mut stage, count);
        let drawn = drawn(stage, (900.0, 1100.0));
        assert_eq!((offered(&drawn).len(), drawn.find("recent-all").is_some()), (5, is_there));
    }
}

#[test]
fn one_that_is_open_comes_to_the_front() {
    let path = "docs/harbor.excalidraw";
    let lines = Some((3, 4));
    let board = Item::File { path: path.into(), lines };
    let mut stage = shows(Look::dark(), &[&[(a("docs/guide.md"), true), (board, false)]]);
    let changed = stage.now;
    let file = json!({"path": path, "name": "harbor", "kind": "whiteboard", "changed": changed});
    stage.kept.insert(MADE.into(), json!([file]));
    stage.part.recent.gap();
    stage.part.plus.insert(ROOT.to_owned(), 0);
    serve(&mut stage);
    let mut drawn = drawn(stage, LONE);
    click(&mut drawn, &format!("recent-{path}"));
    assert_eq!(asked(&drawn.state).last().unwrap(), &("open".to_owned(), json!({"session": ROOT, "tab": "1"})));
    let canvas = drawn.state.part.canvases.get(ROOT).unwrap();
    assert_eq!((canvas.sides[0].open.as_str(), canvas.tabs().count()), ("1", 2), "before the server knows");
    assert!(drawn.find("display-sheet").is_none());
}

/// It went between the answer and the click.
#[test]
fn one_that_is_gone_says_so_and_goes_from_the_list() {
    let mut drawn = drawn(recent(Look::dark()), (900.0, 1100.0));
    let path = FILES[0].0;
    click(&mut drawn, &format!("recent-{path}"));
    let ticket = Ticket(drawn.state.done.len() as u64);
    drawn.update(|s, tx| {
        let why = format!("There is no file {path}.");
        let answer = Err(types::agents::DisplayRefusal::Refused(why));
        s.kept.insert(MADE.into(), json!([]));
        hear(s, &Update::Display { ticket: Some(ticket), session: ROOT.into(), answer }, tx);
        serve(s);
    });
    drawn.frame(1.0 / 60.0);
    assert!(
        drawn.state.done.iter().any(|done| matches!(done, Done::Said(words) if words.contains("There is no file")))
    );
    assert_eq!(offered(&drawn).len(), 5, "nothing moves under the pointer");
    drawn.pointer_move(450.0, 5.0);
    (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert_eq!(offered(&drawn), [""; 0]);
}

#[test]
fn all_of_them_can_be_looked_through_with_the_keyboard() {
    let key = |drawn: &mut Runtime<Window>, key: rune::Key| {
        let event = KeyEvent { key, mods: rune::Mods::NONE };
        drawn.key(event.clone());
        drawn.key_up(event);
        drawn.frame(1.0 / 60.0);
    };
    let focused =
        |drawn: &Runtime<Window>, key: &str| drawn.elements().iter().any(|one| one.focused && one.path.contains(key));
    let space = || rune::Key::Text(" ".into());
    for scene in [recent, recent_plus] {
        let mut drawn = drawn(scene(Look::dark()), (900.0, 1400.0));
        for _ in 0..40 {
            if focused(&drawn, "recent-all") {
                break;
            }
            key(&mut drawn, rune::Key::Tab);
        }
        key(&mut drawn, space());
        drawn.frame(1.0 / 60.0);
        assert!(focused(&drawn, "recent-find"), "whoever wants all looks for one");
        assert_eq!(offered(&drawn).len(), FILES.len());
        assert!(drawn.find("new-Document").is_none());
        // By its name, its kind and its folder, in any order.
        key(&mut drawn, rune::Key::Text("white docs".into()));
        assert_eq!(offered(&drawn), ["docs/harbor.excalidraw"]);
        // Escape leads back to where they were, and not further.
        key(&mut drawn, rune::Key::Escape);
        drawn.frame(1.0 / 60.0);
        assert!(focused(&drawn, "recent-all"));
        assert_eq!(offered(&drawn).len(), 5);
        key(&mut drawn, space());
        drawn.frame(1.0 / 60.0);
        key(&mut drawn, rune::Key::Enter);
        assert_eq!(offered(&drawn).len(), FILES.len(), "without words nobody has said which");
        key(&mut drawn, rune::Key::Text("stairs".into()));
        key(&mut drawn, rune::Key::Enter);
        assert_eq!(asked(&drawn.state).last().unwrap().1["item"]["path"], "docs/stairs.blend");
    }
}

#[test]
fn of_very_many_some_are_drawn_and_each_is_found() {
    let mut many = drawn(recent_all(Look::dark(), ""), (900.0, 860.0));
    assert!(words(&mut many).contains("There are more. Type a part of the name."));
    assert!(many.find("recent-docs/Room 300").is_none());
    let found = drawn(recent_all(Look::dark(), "room 300"), (900.0, 860.0));
    assert!(found.find("recent-docs/Room 300").is_some());
    let mut none = drawn(recent_all(Look::dark(), "lighthouse"), (900.0, 860.0));
    assert!(words(&mut none).contains("No recent file is called that."));
}

#[test]
fn two_of_one_name_and_kind_are_told_apart_by_their_paths() {
    let mut stage = shows(Look::dark(), &[]);
    let file = |path: &str, name: &str, kind: &str| json!({"path": path, "name": name, "kind": kind, "changed": 0});
    let hidden = "turned\u{202e}";
    let files = [
        file("docs/plan.md", "plan", "document"),
        file("pier/plan.md", "plan", "document"),
        file("plan.excalidraw", "plan", "whiteboard"),
        file("turned.md", hidden, "document"),
        file("two.md", "one\n\ttwo", "document"),
    ];
    stage.kept.insert(MADE.into(), json!(files));
    stage.part.recent.gap();
    serve(&mut stage);
    let says = words(&mut drawn(stage, (900.0, 1100.0)));
    for name in ["docs/plan.md, document", "pier/plan.md, document", "plan, whiteboard", "turned\u{27e8}U+202E\u{27e9}"]
    {
        assert!(says.contains(name), "{name}: {says}");
    }
    assert!(says.contains("one\u{27e8}U+000A\u{27e9}\u{27e8}U+0009\u{27e9}two, document"), "{says}");
}

#[test]
fn a_list_that_fails_says_so_and_is_asked_for_again_with_the_page() {
    let mut stage = shows(Look::dark(), &[]);
    stage.kept.insert(MADE.into(), json!("There was no answer."));
    stage.part.recent.gap();
    serve(&mut stage);
    let mut drawn = drawn(stage, (900.0, 1100.0));
    assert!(words(&mut drawn).contains("They couldn't be listed. They are in Files. There was no answer."));
    assert!(!drawn.state.done.iter().any(|done| matches!(done, Done::Said(_))), "it is said in its place");
    drawn.update(|s, _| with_made(s, 2));
    drawn.frame(1.0 / 60.0);
    assert_eq!(offered(&drawn).len(), 2);
}

/// The plugin answers at once with what it has. What was found before stays until it is through.
#[test]
fn while_the_plugin_still_looks_the_window_goes_on_and_asks_again() {
    let mut stage = shows(Look::dark(), &[]);
    with_made(&mut stage, 3);
    let asks = |s: &Window| asked(s).iter().filter(|(method, _)| method == "recent").count();
    stage.part.recent.gap();
    poll(&mut stage, &mut Tx::default());
    let before = asks(&stage);
    let ticket = Ticket(stage.done.len() as u64);
    for _ in 0..3 {
        poll(&mut stage, &mut Tx::default());
    }
    assert_eq!(asks(&stage), before, "once while it is on its way");
    let answer = Ok(json!({"files": [], "looking": true, "more": false}));
    hear(&mut stage, &Update::Display { ticket: Some(ticket), session: ROOT.into(), answer }, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    assert_eq!(asks(&stage), before, "not at once");
    stage.clock += 1.1;
    poll(&mut stage, &mut Tx::default());
    assert_eq!(asks(&stage), before + 1);
    assert_eq!(offered(&drawn(stage, (900.0, 1100.0))).len(), 3);
}

/// So the rows are there with the page, and push nothing away under the pointer.
#[test]
fn they_are_known_before_plus_is_pressed() {
    let mut stage = guide(Look::dark());
    let asks = |s: &Window| asked(s).iter().filter(|(method, _)| method == "recent").count();
    assert_eq!(asks(&stage), 1);
    serve(&mut stage);
    assert_eq!(asks(&stage), 1, "nobody looks at them");
    stage.part.plus.insert(ROOT.to_owned(), 0);
    serve(&mut stage);
    assert_eq!(asks(&stage), 2, "there can be new ones");
}

/// The others stand in the list of channels.
#[test]
fn only_threads_that_work_or_need_the_user_are_offered() {
    let mut drawn = drawn(recent(Look::dark()), (900.0, 1400.0));
    let Item::Chat { session: done } = thread(&guide(Look::dark())) else { unreachable!() };
    assert!(drawn.find(&format!("open-chat-{done}")).is_none());
    assert!(height(&drawn, "open-chat-ses_stairs") < height(&drawn, "open-chat-ses_lamp"), "who needs the user first");
    let says = words(&mut drawn);
    assert!(says.contains("# count-the-stairs, needs you") && says.contains("# mend-the-lamp, working"), "{says}");
    let mut quiet = self::drawn(shows(Look::dark(), &[]), (900.0, 1100.0));
    assert!(!words(&mut quiet).contains("Threads"));
}

/// Its server wouldn't pass the question on, and the page would say so each time.
#[test]
fn where_nothing_can_be_changed_nobody_asks_for_recent_files() {
    let mut stage = guide(Look::dark());
    stage.done.clear();
    stage.part.recent = Default::default();
    stage.kept.insert(READS_ONLY.into(), json!(true));
    poll(&mut stage, &mut Tx::default());
    assert!(!asked(&stage).iter().any(|(method, _)| method == "recent"));
}

/// The plugin answered before the page was there that it still looks. It is asked again until it is through.
#[test]
fn a_slow_search_that_ends_before_the_page_opens_has_its_rows_there_with_it() {
    let mut stage = guide(Look::dark());
    stage.part.recent = Default::default();
    let asks = |s: &Window| asked(s).iter().filter(|(method, _)| method == "recent").count();
    let before = asks(&stage);
    poll(&mut stage, &mut Tx::default());
    assert_eq!(asks(&stage), before + 1);
    let ticket = Ticket(stage.done.len() as u64);
    let answer = Ok(json!({"files": [], "looking": true, "more": false}));
    hear(&mut stage, &Update::Display { ticket: Some(ticket), session: ROOT.into(), answer }, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    assert_eq!(asks(&stage), before + 1, "not at once");
    let now = stage.now;
    let made = json!({"path": FILES[0].0, "name": FILES[0].1, "kind": FILES[0].2, "changed": now});
    stage.kept.insert(MADE.into(), json!([made]));
    stage.clock += 1.1;
    serve(&mut stage);
    assert_eq!(asks(&stage), before + 2);
    serve(&mut stage);
    assert_eq!(asks(&stage), before + 2, "it is through");
    // Nothing answers any more.
    stage.part.plus.insert(ROOT.to_owned(), 0);
    poll(&mut stage, &mut Tx::default());
    assert_eq!(offered(&drawn(stage, (900.0, 1100.0))).len(), 1);
}

#[test]
fn what_comes_late_waits_until_the_pointer_is_gone() {
    /// How the pointer stops counting.
    #[derive(Debug, PartialEq)]
    enum Ends {
        Leaves,
        Rests,
    }
    // On the page, and on the document that the page would push down.
    for (on, is_plus) in [("new-Document", false), ("new-Document", true), ("", true)] {
        for ends in [Ends::Leaves, Ends::Rests] {
            let mut drawn = drawn(if is_plus { plus(Look::dark()) } else { shows(Look::dark(), &[]) }, (900.0, 1100.0));
            drawn.poll = Some(|s, _, tx| poll(s, tx));
            let (x, y) = if on.is_empty() { (450.0, 1000.0) } else { drawn.find(on).unwrap() };
            drawn.pointer_move(x, y);
            drawn.frame(1.0 / 60.0);
            let stood = height(&drawn, "new-Document");
            drawn.update(|s, _| {
                with_made(s, 3);
                at_work(s);
            });
            drawn.frame(1.0 / 60.0);
            assert_eq!(offered(&drawn), [""; 0], "{on} {ends:?}");
            assert!(drawn.find("open-chat-ses_stairs").is_none());
            assert_eq!(height(&drawn, "new-Document"), stood);
            if ends == Ends::Leaves {
                drawn.pointer_move(450.0, 5.0);
            } else {
                drawn.state.clock += 10.1;
                drawn.update(|s, tx| _ = poll(s, tx));
            }
            (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
            assert_eq!(offered(&drawn).len(), 3, "{on} {ends:?}");
            assert!(drawn.find("open-chat-ses_stairs").is_some());
        }
    }
}

/// A pointer that lay there when the page came isn't about to click.
#[test]
fn what_comes_late_is_there_at_once_when_nobody_moves_the_pointer() {
    let mut drawn = drawn(shows(Look::dark(), &[]), (900.0, 1100.0));
    drawn.update(|s, _| with_made(s, 3));
    drawn.frame(1.0 / 60.0);
    assert_eq!(offered(&drawn).len(), 3);
}
