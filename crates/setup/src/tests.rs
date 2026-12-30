use host::{click, draw as drawn, words};
use look::Look;
use rune::{Key, KeyEvent, Mods, Runtime};

use crate::scenes::{Window, draw, empty, example, first, tell, there};
use crate::{Ask, Tell, breaks, check, closes, hear};

const SIZE: (f32, f32) = (720.0, 2200.0);

fn open(s: Window) -> Runtime<Window> {
    drawn(s, SIZE, draw)
}

fn typed(drawn: &mut Runtime<Window>, field: &str, words: &str) {
    click(drawn, field);
    for letter in words.chars() {
        drawn.key(KeyEvent { key: Key::Text(letter.to_string()), mods: Mods::NONE });
    }
    drawn.frame(0.1);
}

#[test]
fn the_lines_are_those_of_the_format() {
    for name in ["rows", "link", "wrote", "ended"] {
        assert_eq!(serde_json::to_value(tell(name)).unwrap(), example(&format!("tells/{name}")), "{name}");
    }
    for name in ["check", "do", "server"] {
        let ask: Ask = serde_json::from_value(example(&format!("asks/{name}"))).unwrap();
        assert_eq!(serde_json::to_value(ask).unwrap(), example(&format!("asks/{name}")), "{name}");
    }
}

#[test]
fn the_name_is_typed_and_sent_and_the_step_is_done_once() {
    let mut drawn = open(first(Look::dark()));
    typed(&mut drawn, "setup-git-name", "Ada");
    typed(&mut drawn, "setup-git-email", "ada@example.com");
    // The rows come again while somebody types, such as when they come back to the window.
    drawn.update(|s, _| hear(s, tell("rows")));
    click(&mut drawn, "setup-do-git");
    click(&mut drawn, "setup-do-git");
    click(&mut drawn, "setup-do-programs");
    drawn.update(|s, _| check(s));
    let wanted: Ask = serde_json::from_value(example("asks/do")).unwrap();
    assert_eq!(drawn.state.asked, [wanted], "one step at a time");
    drawn.update(|s, _| {
        hear(s, there());
        hear(s, Tell::Ended { id: "git".into(), problem: None });
    });
    drawn.frame(0.1);
    assert!(words(&mut drawn).contains("Ada <ada@example.com>"));
    assert!(drawn.find("setup-git-name").is_none(), "what is there needs no fields");
    click(&mut drawn, "setup-change-git");
    assert!(drawn.find("setup-git-name").is_some());
}

#[test]
fn the_team_starts_only_once_nothing_is_missing() {
    let mut drawn = open(first(Look::dark()));
    click(&mut drawn, "setup-start");
    assert_eq!(drawn.state.started, 0);
    drawn.update(|s, _| hear(s, there()));
    drawn.frame(0.1);
    // Something that is only good to have is still missing.
    assert!(words(&mut drawn).contains("Not there"));
    click(&mut drawn, "setup-start");
    assert_eq!(drawn.state.started, 1);
    // Not while a step goes on.
    drawn.update(|s, _| crate::act(s, "sound"));
    drawn.frame(0.1);
    click(&mut drawn, "setup-start");
    assert_eq!(drawn.state.started, 1);
}

#[test]
fn a_failure_is_said_and_what_was_typed_stays() {
    let mut drawn = open(first(Look::dark()));
    typed(&mut drawn, "setup-git-email", "ada@example.com");
    click(&mut drawn, "setup-do-git");
    drawn.update(|s, _| {
        hear(s, tell("rows"));
        hear(s, tell("ended"));
    });
    drawn.frame(0.1);
    assert!(words(&mut drawn).contains("Write your name"));
    click(&mut drawn, "setup-do-git");
    let Some(Ask::Do { given, .. }) = drawn.state.asked.last() else { panic!("nothing was asked") };
    assert_eq!(given["email"].0, "ada@example.com");
    assert!(!words(&mut drawn).contains("Write your name"), "it is tried again");
}

#[test]
fn a_problem_goes_once_it_is_solved_in_another_way() {
    let mut drawn = open(first(Look::dark()));
    click(&mut drawn, "setup-do-programs");
    drawn.update(|s, _| {
        hear(s, Tell::Wrote { id: "programs".into(), line: "No match for argument".into() });
        hear(s, tell("rows"));
        hear(s, Tell::Ended { id: "programs".into(), problem: Some("It couldn't install them.".into()) });
    });
    drawn.frame(0.1);
    let said = words(&mut drawn);
    assert!(said.contains("couldn't install") && said.contains("Try again"), "{said}");
    assert!(drawn.find("setup-says-programs").is_some());
    drawn.update(|s, _| hear(s, there()));
    drawn.frame(0.1);
    assert!(!words(&mut drawn).contains("couldn't install") && drawn.find("setup-says-programs").is_none());
}

#[test]
fn what_was_seen_beside_the_button_is_what_is_asked_for() {
    let mut drawn = open(first(Look::dark()));
    click(&mut drawn, "setup-do-programs");
    let Some(Ask::Do { shown: Some(shown), .. }) = drawn.state.asked.last().cloned() else { panic!("nothing") };
    assert!(shown.contains("dnf install -y gh") && words(&mut drawn).contains(&shown), "{shown}");
}

#[test]
fn a_program_that_is_gone_is_said_and_can_be_asked_again() {
    let mut drawn = open(first(Look::dark()));
    click(&mut drawn, "setup-do-programs");
    drawn.update(|s, _| breaks(s, "It has ended.".into()));
    drawn.frame(0.1);
    assert!(words(&mut drawn).contains("It has ended."));
    click(&mut drawn, "setup-check");
    assert_eq!(drawn.state.asked.last(), Some(&Ask::Check));
    drawn.update(|s, _| hear(s, tell("rows")));
    drawn.frame(0.1);
    assert!(!words(&mut drawn).contains("It has ended."));
}

#[test]
fn a_command_for_the_terminal_can_be_copied() {
    let mut drawn = open(first(Look::dark()));
    click(&mut drawn, "setup-copy-sound");
    assert!(words(&mut drawn).contains("Copied"));
}

#[test]
fn nothing_can_be_started_before_the_computer_was_looked_at() {
    let mut drawn = open(empty(Look::dark()));
    click(&mut drawn, "setup-start");
    assert_eq!(drawn.state.started, 0);
    assert!(words(&mut drawn).contains("Looking at this computer"));
}

/// In a small window, and with text twice as large, nothing lies outside of it.
#[test]
fn it_fits_into_a_narrow_window() {
    let mut drawn = drawn(first(Look::dark()), (320.0, 500.0), draw);
    drawn.frame(0.1);
    for key in ["setup-do-programs", "setup-git-name", "setup-start", "setup-check", "setup-copy-sound"] {
        let ([x, _, wide, _], _) = drawn.presented(key).unwrap_or_else(|| panic!("{key} is drawn"));
        assert!(x >= 0.0 && x + wide <= 320.0, "{key}: {x} {wide}");
    }
}

/// The row of a secret, with something typed into it.
fn secret() -> Runtime<Window> {
    let mut s = first(Look::dark());
    s.starts = false;
    let mut drawn = open(s);
    typed(&mut drawn, "setup-github_token-token", "lampoil");
    drawn
}

#[test]
fn a_secret_is_covered_and_sent_once_and_stays_nowhere() {
    let mut drawn = secret();
    let said = words(&mut drawn);
    assert!(!said.contains("lampoil") && said.contains("exactly ada/lighthouse"), "{said}");
    // Rows that come again take nothing from who types.
    drawn.update(|s, _| hear(s, tell("rows")));
    click(&mut drawn, "setup-do-github_token");
    let Some(ask @ Ask::Do { given, .. }) = drawn.state.asked.last() else { panic!("nothing was asked") };
    assert_eq!(given["token"].0, "lampoil");
    assert!(!format!("{ask:?}").contains("lampoil"));
    assert!(drawn.state.state.edits.values().all(|edit| !edit.text.contains("lampoil")));
    // It isn't there after a failure either, nor by going a step back in the field.
    drawn.update(|s, _| {
        hear(s, tell("rows"));
        hear(s, Tell::Ended { id: "github_token".into(), problem: Some("GitHub doesn't know this token.".into()) });
    });
    drawn.frame(0.1);
    click(&mut drawn, "setup-github_token-token");
    drawn.key(KeyEvent { key: Key::Text("z".into()), mods: Mods { ctrl: true, ..Mods::NONE } });
    click(&mut drawn, "setup-do-github_token");
    let Some(Ask::Do { given, .. }) = drawn.state.asked.last() else { panic!("nothing was asked") };
    assert_eq!(given["token"].0, "");
}

#[test]
fn whoever_leaves_the_page_leaves_no_secret_on_it() {
    let mut drawn = secret();
    typed(&mut drawn, "setup-git-name", "Ada");
    drawn.update(|s, _| {
        assert!(s.state.forget());
        assert!(!s.state.forget());
    });
    let left: Vec<_> =
        drawn.state.state.edits.values().map(|edit| edit.text.clone()).filter(|text| !text.is_empty()).collect();
    assert_eq!(left, ["Ada"]);
}

#[test]
fn the_page_that_a_step_waits_for_can_be_opened_until_it_is_over() {
    let mut drawn = open(first(Look::dark()));
    click(&mut drawn, "setup-do-github_token");
    let Tell::Link { link, .. } = tell("link") else { panic!("no link") };
    drawn.update(|s, _| hear(s, Tell::Link { id: "github_token".into(), link }));
    drawn.frame(0.1);
    assert!(drawn.find("setup-goes-github_token").is_some());
    drawn.update(|s, _| hear(s, Tell::Ended { id: "github_token".into(), problem: None }));
    drawn.frame(0.1);
    assert!(drawn.find("setup-goes-github_token").is_none());
}

#[test]
fn a_command_runs_in_the_terminal_of_the_app_where_there_is_one() {
    let mut drawn = open(first(Look::dark()));
    assert!(drawn.find("setup-run-sound").is_none(), "there is no team yet, and so no terminal");
    drawn.update(|s, _| s.starts = false);
    drawn.frame(0.1);
    click(&mut drawn, "setup-run-sound");
    assert_eq!(drawn.state.ran, ["sudo apt install pipewire-bin"]);
}

#[test]
fn the_keyboard_goes_into_the_field_that_a_click_opened() {
    let mut drawn = open(first(Look::dark()));
    drawn.update(|s, _| hear(s, there()));
    drawn.frame(0.1);
    click(&mut drawn, "setup-change-git");
    drawn.key(KeyEvent { key: Key::Text("!".into()), mods: Mods::NONE });
    drawn.frame(0.1);
    let name = drawn.state.state.edits[&("git".to_owned(), "name".to_owned())].text.clone();
    assert!(name.contains('!') && name.contains("Ada"), "{name}");
}

/// The keyboard still holds the field that was drawn when the letter comes.
#[test]
fn a_letter_right_after_the_row_went_ends_nothing() {
    let mut drawn = secret();
    // Without a frame in between.
    hear(&mut drawn.state, Tell::Rows { rows: Vec::new() });
    drawn.state.state.edits.clear();
    drawn.key(KeyEvent { key: Key::Text("x".into()), mods: Mods::NONE });
    drawn.paste_content(rune::ClipboardContent::new("lampoil"));
    drawn.frame(0.1);
    assert!(!words(&mut drawn).contains("lampoil"));
    let edits = &drawn.state.state.edits;
    assert!(edits.iter().filter(|((row, _), _)| row == "github_token").all(|(_, edit)| edit.is_secure()));
}

#[test]
fn a_row_leads_to_another_page_once_the_team_runs() {
    let mut drawn = open(first(Look::dark()));
    assert!(drawn.find("setup-opens-models").is_none(), "there is no other page yet");
    drawn.update(|s, _| s.starts = false);
    drawn.frame(0.1);
    click(&mut drawn, "setup-opens-models");
    assert_eq!(drawn.state.went, [crate::Page::Accounts]);
}

fn types(drawn: &mut Runtime<Window>, words: &str) {
    for letter in words.chars() {
        drawn.key(KeyEvent { key: Key::Text(letter.to_string()), mods: Mods::NONE });
        drawn.frame(1.0 / 60.0);
    }
}

fn text(drawn: &Runtime<Window>, row: &str, field: &str) -> String {
    drawn.state.state.edits[&(row.to_owned(), field.to_owned())].text.clone()
}

/// The name was the last that they wrote, and its fields went when it was saved. They come back while the token is typed,
/// which everybody could read there.
#[test]
fn a_field_that_comes_back_takes_the_keyboard_from_no_token() {
    let mut drawn = open(first(Look::dark()));
    typed(&mut drawn, "setup-git-name", "Ada");
    drawn.update(|s, _| crate::act(s, "git"));
    drawn.update(|s, _| {
        hear(s, there());
        hear(s, Tell::Ended { id: "git".into(), problem: None });
    });
    drawn.frame(0.1);
    assert!(drawn.find("setup-git-name").is_none());
    typed(&mut drawn, "setup-github_token-token", "lamp");
    drawn.update(|s, _| hear(s, tell("rows")));
    drawn.frame(0.1);
    assert!(drawn.find("setup-git-name").is_some());
    types(&mut drawn, "oil");
    assert_eq!((text(&drawn, "git", "name"), text(&drawn, "github_token", "token")), (String::new(), "lampoil".into()));
}

/// The rows are looked at anew when somebody comes back to the window, and a button gets other words under their finger. What it
/// says now is nothing that they read.
#[test]
fn a_button_does_only_what_was_read() {
    let other = || {
        let Tell::Rows { mut rows } = tell("rows") else { unreachable!("the example holds rows") };
        rows[0].shows = Some("Your desktop asks for your password and runs: dnf install -y something-else.".into());
        Tell::Rows { rows }
    };
    let mut drawn = open(first(Look::dark()));
    let enter = |drawn: &mut Runtime<Window>| {
        drawn.key(KeyEvent { key: Key::Text(" ".into()), mods: Mods::NONE });
        drawn.key_up(KeyEvent { key: Key::Text(" ".into()), mods: Mods::NONE });
        drawn.frame(1.0 / 60.0);
    };
    drawn.update(|_, tx| tx.focus("setup-do-programs", true));
    drawn.frame(0.1);
    // In the same moment, and right after it was drawn.
    drawn.update(|s, _| hear(s, other()));
    enter(&mut drawn);
    enter(&mut drawn);
    assert_eq!(drawn.state.asked, []);
    // Whoever goes on pressing it reads nothing.
    for _ in 0..7 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        enter(&mut drawn);
        assert_eq!(drawn.state.asked, []);
    }
    // The same rows again change nothing.
    std::thread::sleep(std::time::Duration::from_millis(600));
    drawn.update(|s, _| hear(s, other()));
    enter(&mut drawn);
    let [Ask::Do { id, shown, .. }] = &drawn.state.asked[..] else { panic!("{:?}", drawn.state.asked) };
    assert!(id == "programs" && shown.as_ref().unwrap().contains("something-else"));
}

/// They click just as the button gets other words, and go on writing the name.
#[test]
fn a_click_that_came_too_soon_leaves_the_keyboard_in_the_field() {
    let mut drawn = open(first(Look::dark()));
    typed(&mut drawn, "setup-git-name", "Ada");
    let Tell::Rows { mut rows } = tell("rows") else { panic!("not the rows") };
    rows.iter_mut().find(|row| row.id == "git").unwrap().shows = Some("Something else.".into());
    drawn.update(|s, _| hear(s, Tell::Rows { rows }));
    drawn.frame(0.1);
    click(&mut drawn, "setup-do-git");
    std::thread::sleep(look::motion::TOO_SOON + std::time::Duration::from_millis(100));
    for letter in " Lamp".chars() {
        let key = KeyEvent { key: Key::Text(letter.to_string()), mods: Mods::NONE };
        drawn.key(key.clone());
        drawn.frame(0.1);
        drawn.key_up(key);
        drawn.frame(0.1);
    }
    assert_eq!(drawn.state.asked, []);
    assert_eq!(drawn.state.state.edits[&("git".into(), "name".into())].text, "Ada Lamp");
    click(&mut drawn, "setup-do-git");
    let [Ask::Do { given, .. }] = &drawn.state.asked[..] else { panic!("{:?}", drawn.state.asked) };
    assert_eq!(given["name"].0, "Ada Lamp");
}

#[test]
fn what_is_there_can_still_be_made_newer() {
    let mut drawn = open(first(Look::dark()));
    let said = words(&mut drawn);
    assert!(said.contains("Claude Code 2.1.300 is there") && said.contains("Runs claude update"), "{said}");
    click(&mut drawn, "setup-do-claude_update");
    let Some(Ask::Do { id, .. }) = drawn.state.asked.last() else { panic!("nothing was asked") };
    assert_eq!(id, "claude_update");
}

#[test]
fn whoever_comes_first_reads_what_the_app_is_and_what_is_needed_next() {
    let order = |drawn: &mut Runtime<Window>| {
        let said = words(drawn);
        let at = ["a team of AI agents", "Needed for agents to answer", "Needed for the team to start", "Good to have"]
            .map(|one| said.find(one).unwrap_or_else(|| panic!("{one} is missing from:\n{said}")));
        at.iter().zip(&at[1..]).map(|(one, next)| one < next).collect::<Vec<_>>()
    };
    // Before there is a team nobody can connect a provider.
    let mut before = open(first(Look::dark()));
    assert_eq!(order(&mut before), [true, false, true]);
    let mut stage = first(Look::dark());
    stage.starts = false;
    assert_eq!(order(&mut open(stage)), [true, true, true]);
}

#[test]
fn what_is_open_closes_one_after_the_other_and_takes_a_secret_with_it() {
    let mut drawn = open(first(Look::dark()));
    drawn.update(|s, _| {
        assert!(!closes(s));
        s.state.unfolded.insert("programs".into());
        s.state.changes.insert("github_token".into());
        let edit = s.state.edits.get_mut(&("github_token".to_owned(), "token".to_owned())).expect("a field");
        edit.insert("lampoil");
        assert!(closes(s) && s.state.changes.is_empty() && !s.state.unfolded.is_empty());
        assert!(s.state.edits.values().all(|edit| !edit.text.contains("lampoil")));
        assert!(closes(s) && s.state.unfolded.is_empty() && !closes(s));
    });
}

#[test]
fn one_button_is_the_next_to_press() {
    let next = |stage: &Window| crate::view::next(stage).map(str::to_owned);
    let mut stage = first(Look::dark());
    assert_eq!(next(&stage).as_deref(), Some("programs"));
    let Tell::Rows { mut rows } = tell("rows") else { unreachable!("the example holds rows") };
    rows[0].state = crate::Is::There;
    hear(&mut stage, Tell::Rows { rows });
    assert_eq!(next(&stage).as_deref(), Some("git"));
    // Then it is the one that starts the team, and in the team it is the provider.
    hear(&mut stage, there());
    assert_eq!(next(&stage), None);
    stage.starts = false;
    assert_eq!(next(&stage).as_deref(), Some("models"));
}
