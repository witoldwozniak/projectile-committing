//! A phone that was paired: the user is told where it can't be missed, and nothing is let in without them.

use delivery::desktop;
use delivery::notices::Notice;
use delivery::phones::{Asked, Failed, day_and_time};
use delivery::policy;
use delivery::service::Heard;
use delivery::windows::{self, Said, Told, Who};
use types::{Notifications, Settings};

use crate::world::{Did, START, World};

const KEY: &str = "phone a";
/// The connection of the program for phones.
const PHONES: Who = 9;

fn paired(world: &mut World) {
    pair(world, "a", "iPhone");
}

fn pair(world: &mut World, id: &str, name: &str) {
    let said = Said::Paired { id: id.into(), name: name.into(), at: START };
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

/// Nobody heard it.
fn away() -> Failed {
    Failed { why: "The program for phones isn't running.".into(), unheard: true }
}

/// It may have been done.
fn silent() -> Failed {
    Failed { why: "The program for phones doesn't answer.".into(), unheard: false }
}

/// Nothing can be written in its folder until this is called.
fn full(world: &World) -> impl FnOnce() + use<> {
    let (folder, away) = (world.folder.clone(), world.folder.with_extension("away"));
    std::fs::rename(&folder, &away).unwrap();
    std::fs::write(&folder, "a file").unwrap();
    move || {
        std::fs::remove_file(&folder).unwrap();
        std::fs::rename(&away, &folder).unwrap();
    }
}

const NOTHING: &str = "It sees and does nothing.";
/// After a yes: it may be let in at any moment.
const UNTIL: &str = "It sees and does nothing until your answer gets through.";
const MAYBE: &str = "It may be able to see and do everything.";
const ALL: &str = "It can see and do everything.";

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
    pair(&mut world, "b", "iPhone");
    assert!(world.done().iter().any(|did| matches!(did, Did::Shown { key, .. } if key == "phone b")));
}

#[test]
fn a_pairing_that_is_not_kept_is_not_confirmed() {
    let mut world = World::new(Settings::default());
    let room = full(&world);
    paired(&mut world);
    let did = world.done();
    assert_eq!(shown(&did).len(), 1, "the user is told all the same");
    assert!(!did.contains(&Did::Told(PHONES, Told::Paired("a".into()))));
    room();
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
        world.hear(Heard::Phones(asks.clone(), Err(away())));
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
    let did = world.done();
    assert!(notes(&did, 1)[0].title == "A device isn't let in" && notes(&did, 1)[0].text.contains(NOTHING));
    chooses(&mut world, "seen");
    assert!(is_gone(&world.done()));
}

/// The last thing that the user was told about the phone.
fn last_words(did: &[Did]) -> String {
    notes(did, 1).last().expect("the user was told").text.clone()
}

#[test]
fn a_yes_that_cannot_be_written_down_lets_nothing_in() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    let room = full(&world);
    chooses(&mut world, "keep");
    world.pass(policy::MINUTE);
    let did = world.done();
    assert!(asked(&did).is_empty());
    assert!(last_words(&did).contains(UNTIL) && last_words(&did).contains("can't be written down"));
    room();
    world.pass(policy::SAVE_AGAIN);
    assert_eq!(asked(&world.done()), [&keep()]);
}

#[test]
fn a_kill_right_after_a_yes_was_sent_does_not_say_that_nothing_got_in() {
    let mut world = World::new(Settings::default());
    paired(&mut world);
    world.window(1, true, &[]);
    chooses(&mut world, "keep");
    assert_eq!(asked(&world.done()), [&keep()]);
    // It is let in, and that can't be written down any more.
    let room = full(&world);
    world.hear(Heard::Phones(keep(), Ok(true)));
    room();
    world.kill();
    world.window(1, true, &[]);
    world.pass(policy::HOUR);
    let did = world.done();
    assert!(notes(&did, 1).iter().all(|note| note.text.contains(MAYBE)), "{did:?}");
    assert_eq!(asked(&did), [&keep()]);
}

#[test]
fn a_pairing_that_was_dealt_with_is_only_confirmed_when_it_comes_again() {
    for (choice, asks) in [("keep", keep()), ("remove", remove())] {
        let mut world = World::new(Settings::default());
        world.window(1, true, &[]);
        paired(&mut world);
        chooses(&mut world, choice);
        world.hear(Heard::Phones(asks, Ok(true)));
        world.kill();
        world.window(1, true, &[]);
        world.done();
        paired(&mut world);
        world.pass(policy::HOUR);
        let did = world.done();
        assert!(did.contains(&Did::Told(PHONES, Told::Paired("a".into()))));
        assert!(notes(&did, 1).is_empty() && shown(&did).is_empty() && asked(&did).is_empty());
    }
}

#[test]
fn the_note_never_says_less_than_what_the_phone_may_do() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    // The user says yes and changes their mind while that is on its way. What came of it, then the removal, and what is true.
    let cases = [(Ok(true), ALL), (Ok(false), NOTHING), (Err(silent()), MAYBE), (Err(away()), NOTHING)];
    for (at, (answer, truth)) in cases.into_iter().enumerate() {
        let mut world = World::new(Settings::default());
        world.window(1, true, &[]);
        paired(&mut world);
        chooses(&mut world, "keep");
        chooses(&mut world, "remove");
        world.hear(Heard::Phones(keep(), answer));
        assert_eq!(asked(&world.done()), [&keep(), &remove()]);
        for failed in [away(), silent()] {
            world.hear(Heard::Phones(remove(), Err(failed)));
            let did = world.done();
            assert!(last_words(&did).contains(truth), "{at}: {}", last_words(&did));
            world.pass(policy::SAVE_AGAIN);
            world.done();
        }
    }
    // One yes was lost on its way back. That nobody hears the next one changes nothing about it.
    chooses(&mut world, "keep");
    for failed in [silent(), away()] {
        world.hear(Heard::Phones(keep(), Err(failed)));
        let did = world.done();
        assert!(last_words(&did).contains(MAYBE), "{}", last_words(&did));
        world.pass(policy::SAVE_AGAIN);
    }
}

#[test]
fn what_the_note_says_after_a_yes_holds_while_it_is_tried_again() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    chooses(&mut world, "keep");
    world.done();
    world.hear(Heard::Phones(keep(), Err(away())));
    let did = world.done();
    assert!(last_words(&did).contains(UNTIL), "{}", last_words(&did));
    // The next try isn't told, or the note would change every ten seconds. The phone may be let in from here on.
    world.pass(policy::SAVE_AGAIN);
    let did = world.done();
    assert_eq!(asked(&did), [&keep()]);
    assert!(notes(&did, 1).is_empty());
}

#[test]
fn a_no_is_written_down_before_it_is_sent_and_sent_also_when_it_cannot_be() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    chooses(&mut world, "keep");
    world.hear(Heard::Phones(keep(), Err(silent())));
    chooses(&mut world, "remove");
    assert_eq!(asked(&world.done()), [&keep(), &remove()]);
    assert!(world.written_when_asked().contains("\"removes\""), "a kill now must not bring the yes back");

    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    chooses(&mut world, "keep");
    let room = full(&world);
    chooses(&mut world, "remove");
    world.done();
    world.hear(Heard::Phones(keep(), Ok(true)));
    let did = world.done();
    assert_eq!(asked(&did), [&remove()]);
    assert!(
        last_words(&did).contains("can't be written down") && last_words(&did).contains(ALL),
        "{}",
        last_words(&did)
    );
    room();
}

#[test]
fn while_an_answer_is_on_its_way_the_windows_say_what_the_phone_may_do() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    world.done();
    chooses(&mut world, "keep");
    let did = world.done();
    assert!(last_words(&did).contains(MAYBE) && last_words(&did).contains("on its way"), "{}", last_words(&did));
    assert!(did.contains(&Did::Closed(KEY.into())), "the desktop doesn't ask any more");
    assert!(shown(&did).is_empty(), "nor does it blink for an answer that takes a moment");
    chooses(&mut world, "remove");
    world.hear(Heard::Phones(keep(), Ok(true)));
    assert!(last_words(&world.done()).contains(ALL));
    // A window that opens during a later try hears why the last one didn't work.
    world.hear(Heard::Phones(remove(), Err(silent())));
    world.pass(policy::SAVE_AGAIN);
    world.window(2, false, &[]);
    assert!(notes(&world.done(), 2)[0].text.contains("doesn't answer"));
}

#[test]
fn the_same_trouble_is_told_once_and_again_after_an_answer() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    paired(&mut world);
    chooses(&mut world, "keep");
    world.done();
    let mut told = 0;
    for _ in 0..360 {
        world.hear(Heard::Phones(keep(), Err(away())));
        world.pass(policy::SAVE_AGAIN);
        let did = world.done();
        assert_eq!(shown(&did).len(), notes(&did, 1).len());
        told += shown(&did).len();
    }
    assert_eq!(told, 1);
    // "Try now": the window waits for something new, and the desktop took its notification away.
    world.hear(Heard::Phones(keep(), Err(away())));
    chooses(&mut world, "keep");
    assert_eq!(asked(&world.done()), [&keep()]);
    world.hear(Heard::Phones(keep(), Err(away())));
    let did = world.done();
    assert_eq!((shown(&did).len(), notes(&did, 1).len()), (1, 1));
}

#[test]
fn a_clock_that_goes_back_does_not_make_the_time_longer() {
    let mut world = World::new(Settings::default());
    paired(&mut world);
    world.done();
    world.off = -policy::DAY;
    // The program looks at the clock at least every 30 seconds.
    world.pass(0);
    world.pass(policy::PAIRING);
    assert_eq!(shown(&world.done()), [("A device wasn't let in", vec!["seen"])]);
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
