//! Agents that write to each other without end.

use delivery::desktop;
use delivery::service::Heard;
use delivery::windows::{self, Said, Told};
use types::tracker::{Address, Author, Content, Post, Reaction};
use types::{Command, Message, Notifications, Session, Settings, Update, UserMessage};

use crate::world::{Did, HOME, World, asks, on, record, said, session};

const HOUR: i64 = 3_600_000;
const KEY: &str = "talk between ses_a ses_b";

fn post(world: &mut World, revision: u64, from: &str, to: &str) {
    let post = Post { to: Address::Session(to.into()), text: "Hi".into() };
    let record = record(revision, &format!("post_{revision}"), Author::Agent(from.into()), Content::Post(post));
    world.record(record);
}

/// Plays the harness: every letter arrives, and every conversation that is opened has `messages`. Returns how many letters
/// started an agent.
fn settle(world: &mut World, messages: &[Message]) -> (usize, Vec<Did>) {
    settle_with(world, |_| messages.to_vec())
}

fn settle_with(world: &mut World, messages: impl Fn(&str) -> Vec<Message>) -> (usize, Vec<Did>) {
    let (mut started, mut all) = (0, Vec::new());
    loop {
        let did = world.done();
        if did.is_empty() {
            return (started, all);
        }
        for did in &did {
            match did {
                Did::Sent(ticket, Command::Tell { wake, .. }) => {
                    started += usize::from(*wake);
                    world.agents(vec![Update::Done(*ticket)]);
                }
                Did::Sent(_, Command::Open { session, .. }) => world.messages(session, messages(session)),
                _ => {}
            }
        }
        all.extend(did);
    }
}

fn two() -> World {
    let mut world = World::new(Settings::default());
    world.agents(vec![Update::Session(Box::new(session("ses_b")))]);
    world.done();
    world
}

/// The two write in turn, one letter a second, with the numbers in `revisions`.
fn write(world: &mut World, revisions: std::ops::Range<u64>, messages: &[Message]) -> (usize, Vec<Did>) {
    let (mut started, mut all) = (0, Vec::new());
    for revision in revisions {
        let (from, to) = if revision % 2 == 0 { ("ses_a", "ses_b") } else { ("ses_b", "ses_a") };
        post(world, revision, from, to);
        let (more, did) = settle(world, messages);
        started += more;
        all.extend(did);
        world.pass(1000);
    }
    let (more, did) = settle(world, messages);
    all.extend(did);
    (started + more, all)
}

fn asked(did: &[Did]) -> usize {
    did.iter()
        .filter(|did| matches!(did, Did::Shown { key, choices, .. } if key == KEY && choices == &["go_on", "stop"]))
        .count()
}

#[test]
fn two_agents_stop_after_twenty_letters_and_the_user_is_asked_once() {
    let mut world = two();
    let (started, did) = write(&mut world, 1..101, &[]);
    assert_eq!((started, asked(&did)), (20, 1));
    // Neither a restart nor time lets them go on.
    world.kill();
    world.arrive(vec![session("ses_a"), session("ses_b")]);
    world.pass(3 * HOUR);
    let (started, did) = settle(&mut world, &[]);
    assert_eq!((started, asked(&did)), (0, 0));
    // The user isn't held up by it.
    let reaction = Content::Reaction(Reaction { on: on("ses_far", "msg_1"), emoji: "👍".into() });
    world.record(record(500, "reaction_1", Author::User, reaction));
    assert_eq!(settle(&mut world, &[]).0, 1);
}

#[test]
fn let_them_go_on_brings_what_waited_and_counts_anew() {
    let mut world = two();
    write(&mut world, 1..31, &[]);
    world.desktop(desktop::News::Chose { key: KEY.into(), choice: "go_on".into() });
    assert_eq!(settle(&mut world, &[]).0, 10);
    world.pass(1000);
    let (started, did) = write(&mut world, 31..61, &[]);
    assert_eq!((started, asked(&did)), (10, 1));
}

#[test]
fn stop_drops_what_waited_and_what_comes_until_the_user_does_something() {
    let mut world = two();
    write(&mut world, 1..31, &[]);
    world.hear(Heard::Windows(windows::News::Said(7, Said::Chose { key: KEY.into(), choice: "stop".into() })));
    assert!(world.done().contains(&Did::Closed(KEY.into())));
    let (started, did) = write(&mut world, 31..41, &[]);
    assert_eq!((started, asked(&did)), (0, 0));
    world.pass(2 * HOUR);
    assert_eq!(write(&mut world, 41..43, &[]).0, 0);
    // The user writes in one of them, and its agent works on it.
    let wrote = Message::User(UserMessage { id: "msg_u".into(), created: Some(world.now), ..Default::default() });
    world.pass(1000);
    world.agents(vec![Update::Session(Box::new(Session { idle: Some(world.now), ..session("ses_a") }))]);
    settle(&mut world, std::slice::from_ref(&wrote));
    let (started, _) = write(&mut world, 43..49, &[wrote]);
    assert_eq!(started, 6, "what was dropped doesn't come back");
}

#[test]
fn something_from_the_user_starts_the_count_again() {
    // A message, found when it matters.
    let mut world = two();
    assert_eq!(write(&mut world, 1..16, &[]).0, 15);
    let wrote = Message::User(UserMessage { id: "msg_u".into(), created: Some(world.now), ..Default::default() });
    world.pass(1000);
    let (started, did) = write(&mut world, 16..36, &[said("msg_0", "Go"), wrote]);
    assert_eq!((started, asked(&did)), (20, 0));

    // An answer, and a reaction.
    let mut world = two();
    write(&mut world, 1..16, &[]);
    world.agents(vec![Update::Asked(asks("per_1", Some("ses_b")))]);
    world.agents(vec![Update::Answered("per_1".into())]);
    world.pass(1000);
    assert_eq!(write(&mut world, 16..31, &[]).0, 15);
    let reaction = Content::Reaction(Reaction { on: on("ses_a", "msg_1"), emoji: "👍".into() });
    world.record(record(31, "reaction_1", Author::User, reaction));
    settle(&mut world, &[]);
    world.pass(1000);
    assert_eq!(write(&mut world, 32..47, &[]).0, 15);

    // So does time.
    let mut world = two();
    write(&mut world, 1..21, &[]);
    world.pass(HOUR);
    assert_eq!(write(&mut world, 21..41, &[]).0, 20);
}

#[test]
fn one_agent_can_not_start_any_number_of_others() {
    let mut world = two();
    let mut started = 0;
    for revision in 1..100 {
        post(&mut world, revision, "ses_a", &format!("ses_far{revision}"));
        started += settle(&mut world, &[]).0;
    }
    assert_eq!(started, 60);
    // Others still can.
    post(&mut world, 100, "ses_b", "ses_far1");
    assert_eq!(settle(&mut world, &[]).0, 1);
}

#[test]
fn the_question_with_its_buttons_is_in_every_window_whatever_the_settings_are() {
    let off = Settings { notifications: Notifications::Off, ..Settings::default() };
    let muted = Settings { muted: [HOME.to_owned()].into(), ..Settings::default() };
    let no_notes = Settings { notes_in_window: false, ..Settings::default() };
    let asks = |did: &[Did], who: u64| -> Vec<String> {
        let notes = did.iter().filter_map(|did| match did {
            Did::Told(to, Told::Note(note)) if *to == who && note.key == KEY => Some(note),
            _ => None,
        });
        notes.flat_map(|note| note.choices.iter().map(|choice| choice.id.clone())).collect()
    };
    for settings in [off, muted, no_notes, Settings::default()] {
        let mut world = two();
        world.set(settings);
        // One in front, one behind it, and one that opens when the agents wait already.
        world.window(1, true, &[]);
        world.window(2, false, &[]);
        let (started, did) = write(&mut world, 1..31, &[]);
        world.window(3, false, &[]);
        let later = world.done();
        assert_eq!(started, 20);
        for (did, who) in [(&did, 1), (&did, 2), (&later, 3)] {
            assert_eq!(asks(did, who), ["go_on", "stop"], "window {who}, once");
        }
        let text = "\"Title of ses_a\" and \"Title of ses_b\" started each other 20 times within an hour, without anything \
                    from you.";
        assert!(did.contains(&Did::Told(1, Told::Problems(vec![text.into()]))));
        // An answer in one of them takes it from all.
        world.hear(Heard::Windows(windows::News::Said(2, Said::Chose { key: KEY.into(), choice: "go_on".into() })));
        let (started, did) = settle(&mut world, &[]);
        assert_eq!(started, 10);
        assert!((1..=3).all(|who| did.contains(&Did::Told(who, Told::NoteGone(KEY.into())))));
    }
}

/// An agent can write to a thread that it started, and that looks as if the user had written there.
#[test]
fn what_is_written_to_a_thread_does_not_count_as_the_user() {
    let mut world = World::new(Settings::default());
    let thread = Session { parent: Some("ses_a".into()), ..session("ses_b") };
    world.agents(vec![Update::Session(Box::new(thread))]);
    world.done();
    let mut started = 0;
    for round in 0..6 {
        let prompt = UserMessage { id: format!("msg_{round}"), created: Some(world.now), ..Default::default() };
        world.pass(1000);
        // Its parent's own conversation has nothing from the user.
        for revision in round * 19 + 1..=(round + 1) * 19 {
            let (from, to) = if revision % 2 == 0 { ("ses_a", "ses_b") } else { ("ses_b", "ses_a") };
            post(&mut world, revision, from, to);
            started += settle_with(&mut world, |session| match session {
                "ses_b" => vec![Message::User(prompt.clone())],
                _ => vec![],
            })
            .0;
            world.pass(1000);
        }
    }
    assert_eq!(started, 20);
    // An answer there is the user's.
    world.agents(vec![Update::Asked(asks("per_1", Some("ses_b")))]);
    world.agents(vec![Update::Answered("per_1".into())]);
    assert!(settle(&mut world, &[]).0 > 0);
}
