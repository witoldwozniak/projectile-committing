//! A phone that was paired: the user is told where it can't be missed, and nothing is let in without them.

use delivery::desktop;
use delivery::notices::Notice;
use delivery::phones::{Asked, day_and_time};
use delivery::policy;
use delivery::service::Heard;
use delivery::windows::{self, Said, Told, Who};
use types::{Notifications, Settings};

use crate::world::{Did, START, World};

const KEY: &str = "phone a";
/// The connection of the program for phones.
const PHONES: Who = 9;

fn paired(world: &mut World) {
    pair(world, "a", "iPhone", false);
}

fn pair(world: &mut World, id: &str, name: &str, let_in: bool) {
    let said = Said::Paired { id: id.into(), name: name.into(), at: START, let_in };
    world.hear(Heard::Windows(windows::News::Came(PHONES)));
    world.hear(Heard::Windows(windows::News::Said(PHONES, said)));
    world.hear(Heard::Windows(windows::News::Left(PHONES)));
}

/// The notes about the phone that this window got.
fn notes(did: &[Did], who: Who) -> Vec<&Notice> {
    let notes = did.iter().filter_map(|did| match did {
        Did::Told(to, Told::Note(note)) if *to == who && note.key == KEY => Some(note),
        _ => None,
    });
    notes.collect()
}

/// The buttons of each notification about it.
fn shown(did: &[Did]) -> Vec<(&str, Vec<&str>)> {
    let shown = did.iter().filter_map(|did| match did {
        Did::Shown { key, title, choices, .. } if key == KEY => {
            Some((&**title, choices.iter().map(String::as_str).collect()))
        }
        _ => None,
    });
    shown.collect()
}

fn asked(did: &[Did]) -> Vec<&Asked> {
    did.iter().filter_map(|did| if let Did::Phones(asked) = did { Some(asked) } else { None }).collect()
}

fn chooses(world: &mut World, choice: &str) {
    world.hear(Heard::Windows(windows::News::Said(1, Said::Chose { key: KEY.into(), choice: choice.into() })));
}

fn is_gone(did: &[Did]) -> bool {
    did.contains(&Did::Closed(KEY.into())) && did.contains(&Did::Told(1, Told::NoteGone(KEY.into())))
}

fn keep() -> Asked {
    Asked::Keep("a".into())
}

fn remove() -> Asked {
    Asked::Remove("a".into())
}

const ASKS: (&str, [&str; 2]) = ("Is this device yours?", ["remove", "keep"]);

#[test]
fn every_window_and_the_desktop_ask_whatever_the_settings_say() {
    let settings = Settings { notifications: Notifications::Off, notes_in_window: false, ..Settings::default() };
    let mut world = World::new(settings);
    // One in front, one behind it, and one that opens later.
    world.window(1, true, &[]);
    world.window(2, false, &[]);
    world.done();
    paired(&mut world);
    let did = world.done();
    assert_eq!(shown(&did), [(ASKS.0, ASKS.1.to_vec())]);
    assert_eq!((notes(&did, 1).len(), notes(&did, 2).len()), (1, 1));
    let note = notes(&did, 1)[0];
    assert!(note.text.contains("\"iPhone\"") && note.text.contains(&day_and_time(START)), "{}", note.text);
    let choices: Vec<&str> = note.choices.iter().map(|choice| &*choice.label).collect();
    assert_eq!(choices, ["Remove it", "It's mine"]);
    assert!(did.contains(&Did::Told(PHONES, Told::Paired("a".into()))), "it needn't say it again");
    assert!(asked(&did).is_empty(), "nothing is let in");
    world.window(3, false, &[]);
    assert_eq!(notes(&world.done(), 3).len(), 1);
}

#[test]
fn the_same_pairing_is_one_question_and_two_with_one_name_are_two() {
    let mut world = World::new(Settings::default());
    paired(&mut world);
    world.done();
    paired(&mut world);
    let did = world.done();
    assert!(shown(&did).is_empty());
    assert!(did.contains(&Did::Told(PHONES, Told::Paired("a".into()))), "it may not have heard it the first time");
    pair(&mut world, "b", "iPhone", false);
    assert!(world.done().iter().any(|did| matches!(did, Did::Shown { key, .. } if key == "phone b")));
}

#[test]
fn a_pairing_that_is_not_kept_is_not_confirmed() {
    let mut world = World::new(Settings::default());
    // Nothing can be written there now.
    let (folder, away) = (world.folder.clone(), world.folder.with_extension("away"));
    std::fs::rename(&folder, &away).unwrap();
    std::fs::write(&folder, "a file").unwrap();
    paired(&mut world);
    let did = world.done();
    assert_eq!(shown(&did).len(), 1, "the user is told all the same");
    assert!(!did.contains(&Did::Told(PHONES, Told::Paired("a".into()))));
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&away, &folder).unwrap();
    paired(&mut world);
    assert!(world.done().contains(&Did::Told(PHONES, Told::Paired("a".into()))));
}

#[test]
fn each_answer_is_passed_on_and_the_question_goes_when_it_is_confirmed() {
    for (choice, asks, answer) in [("keep", keep(), true), ("remove", remove(), true), ("remove", remove(), false)] {
        let mut world = World::new(Settings::default());
        world.window(1, true, &[]);
        paired(&mut world);
        world.done();
        chooses(&mut world, choice);
        let did = world.done();
        assert_eq!(asked(&did), [&asks]);
        assert!(!is_gone(&did), "nobody confirmed it");
        world.hear(Heard::Phones(asks, Ok(answer)));
        assert!(is_gone(&world.done()));
        world.pass(policy::HOUR);
        let did = world.done();
        assert!(asked(&did).is_empty() && shown(&did).is_empty());
    }
}

#[test]
fn an_answer_that_does_not_get_through_is_said_and_tried_again_also_after_a_restart() {
    for (choice, asks, title) in
        [("keep", keep(), "Your device isn't let in yet"), ("remove", remove(), "A device isn't removed yet")]
    {
        let mut world = World::new(Settings::default());
        world.window(1, true, &[]);
        paired(&mut world);
        chooses(&mut world, choice);
        world.done();
        world.hear(Heard::Phones(asks.clone(), Err("The program for phones isn't running.".into())));
        let did = world.done();
        assert_eq!(notes(&did, 1)[0].title, title);
        assert!(notes(&did, 1)[0].text.contains("The program for phones isn't running."));
        assert_eq!(shown(&did)[0].0, title);
        assert!(asked(&did).is_empty(), "not at once");
        world.pass(policy::SAVE_AGAIN);
        assert_eq!(asked(&world.done()), [&asks]);
        // Also when the ten minutes are over: the program for phones decides what still counts.
        world.kill();
        world.pass(policy::HOUR);
        let did = world.done();
        assert_eq!(asked(&did), [&asks], "once, until there is an answer");
        world.hear(Heard::Phones(asks, Ok(true)));
        assert!(world.done().contains(&Did::Closed(KEY.into())));
    }
}

#[test]
fn who_changes_their_mind_gets_the_last_answer_and_what_was_removed_stays_out() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    chooses(&mut world, "keep");
    world.done();
    chooses(&mut world, "remove");
    assert!(asked(&world.done()).is_empty(), "the first one isn't answered yet");
    world.hear(Heard::Phones(keep(), Ok(true)));
    let did = world.done();
    assert_eq!(asked(&did), [&remove()]);
    assert!(!is_gone(&did));
    chooses(&mut world, "keep");
    world.hear(Heard::Phones(remove(), Ok(true)));
    let did = world.done();
    assert!(asked(&did).is_empty() && is_gone(&did));
}

#[test]
fn without_an_answer_it_ends_and_the_note_says_that_nothing_got_in() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    world.pass(policy::PAIRING - 1);
    assert_eq!(notes(&world.done(), 1).len(), 1);
    world.pass(1);
    let did = world.done();
    let ended = notes(&did, 1)[0];
    assert!(ended.title == "A device wasn't let in" && ended.text.contains("nothing got in"), "{}", ended.text);
    assert_eq!(shown(&did), [("A device wasn't let in", vec!["seen"])]);
    // An older note, such as in a window that hangs, lets nothing in.
    chooses(&mut world, "keep");
    let did = world.done();
    assert!(asked(&did).is_empty() && is_gone(&did));
}

#[test]
fn a_no_counts_also_when_it_ended() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    world.pass(policy::HOUR);
    world.done();
    chooses(&mut world, "remove");
    assert_eq!(asked(&world.done()), [&remove()]);
}

#[test]
fn a_yes_that_came_too_late_says_that_nothing_got_in() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    chooses(&mut world, "keep");
    world.done();
    world.hear(Heard::Phones(keep(), Ok(false)));
    assert_eq!(notes(&world.done(), 1)[0].title, "A device wasn't let in");
}

#[test]
fn a_phone_that_a_command_let_in_is_told_as_that_and_never_as_one_that_stayed_out() {
    // At once, while the user is asked, and after it was said that nothing got in.
    for before in [None, Some(policy::MINUTE), Some(policy::HOUR)] {
        let mut world = World::new(Settings::default());
        world.window(1, true, &[]);
        if let Some(time) = before {
            paired(&mut world);
            world.pass(time);
        }
        world.done();
        pair(&mut world, "a", "iPhone", true);
        let did = world.done();
        assert!(did.contains(&Did::Told(PHONES, Told::Paired("a".into()))));
        assert!(notes(&did, 1)[0].text.contains("can see and do everything"), "{}", notes(&did, 1)[0].text);
        assert_eq!(shown(&did), [(ASKS.0, ASKS.1.to_vec())]);
        // An older line that comes late takes nothing back.
        paired(&mut world);
        world.pass(policy::HOUR);
        assert!(shown(&world.done()).is_empty());
        chooses(&mut world, "remove");
        assert_eq!(asked(&world.done()), [&remove()]);
        world.hear(Heard::Phones(remove(), Err("It broke.".into())));
        assert!(notes(&world.done(), 1)[0].text.contains("can see and do everything"));
        world.hear(Heard::Phones(remove(), Ok(true)));
        // Removed in the settings before the user says yes here.
        pair(&mut world, "a", "iPhone", true);
        chooses(&mut world, "keep");
        world.done();
        world.hear(Heard::Phones(keep(), Ok(false)));
        let did = world.done();
        assert!(is_gone(&did) && notes(&did, 1).is_empty());
    }
}

#[test]
fn a_restart_asks_again_and_counts_the_time_that_nothing_ran() {
    let mut world = World::new(Settings::default());
    paired(&mut world);
    world.done();
    world.kill();
    world.pass(1000);
    assert_eq!(shown(&world.done()), [(ASKS.0, ASKS.1.to_vec())], "the desktop may have been restarted too");
    world.kill();
    world.now += policy::PAIRING;
    world.pass(1000);
    assert_eq!(shown(&world.done()), [("A device wasn't let in", vec!["seen"])]);
    // It is said until somebody read it, but not at each start.
    world.kill();
    world.pass(1000);
    assert!(shown(&world.done()).is_empty());
    world.window(1, true, &[]);
    assert_eq!(notes(&world.done(), 1).len(), 1);
}

#[test]
fn a_click_on_the_notification_counts_when_there_was_time_to_read_it() {
    let mut world = World::new(Settings::default());
    paired(&mut world);
    world.done();
    let click = |world: &mut World| world.desktop(desktop::News::Chose { key: KEY.into(), choice: "keep".into() });
    world.pass(policy::TOO_SOON - 1);
    click(&mut world);
    let did = world.done();
    assert!(asked(&did).is_empty());
    assert_eq!(shown(&did).len(), 1, "the click took it away");
    world.pass(policy::TOO_SOON);
    click(&mut world);
    assert_eq!(asked(&world.done()), [&keep()]);
}

#[test]
fn a_click_on_a_notification_does_not_go_to_a_program_that_is_no_window() {
    let mut world = World::new(Settings::default());
    paired(&mut world);
    world.hear(Heard::Windows(windows::News::Came(5)));
    world.done();
    world.desktop(desktop::News::Clicked { key: KEY.into(), token: None });
    assert!(world.done().contains(&Did::Started), "a window opens");
}
