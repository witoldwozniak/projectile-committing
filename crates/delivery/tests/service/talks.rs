//! Agents that write to each other without end.

use delivery::desktop;
use delivery::service::Heard;
use delivery::windows::{self, Said, Told};
use types::Author as By;
use types::tracker::{Address, Author, Content, Post, Reaction};
use types::{Command, Ended, Message, Notifications, Session, Settings, Update, UserMessage};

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

fn ends(world: &mut World, request: &str, how: Ended) {
    world.agents(vec![Update::Ended { request: request.into(), how }, Update::Answered(request.into())]);
}

/// The user answers a request.
fn answer(world: &mut World, request: &str, session: &str) {
    world.agents(vec![Update::Asked(asks(request, Some(session)))]);
    ends(world, request, Ended::Elsewhere);
    world.pass(2000);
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
    answer(&mut world, "per_1", "ses_b");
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
        let text = "\"Title of ses_a\" and \"Title of ses_b\" set each other to work 20 times within an hour, without a word \
                    from you.";
        assert!(did.contains(&Did::Told(1, Told::Problems(vec![text.into()]))));
        // An answer in one of them takes it from all.
        world.hear(Heard::Windows(windows::News::Said(2, Said::Chose { key: KEY.into(), choice: "go_on".into() })));
        let (started, did) = settle(&mut world, &[]);
        assert_eq!(started, 10);
        assert!((1..=3).all(|who| did.contains(&Did::Told(who, Told::NoteGone(KEY.into())))));
    }
}

/// Who wrote a message says the harness. Without a name it can be the user in another app, and in a thread also the agent
/// that started it.
#[test]
fn only_what_the_user_may_have_written_starts_the_count_again() {
    let by = |by: By| (by.clone(), by);
    for (thread, (name, by), counts) in [
        (false, by(By::User), true),
        (false, by(By::Unknown), true),
        (false, by(By::Agent("ses_a".into())), false),
        (false, by(By::Program("timer".into())), false),
        (true, by(By::User), true),
        (true, by(By::Unknown), false),
        (true, by(By::Parent("ses_a".into())), false),
    ] {
        let mut world = World::new(Settings::default());
        let parent = thread.then(|| "ses_a".to_owned());
        world.agents(vec![Update::Session(Box::new(Session { parent, ..session("ses_b") }))]);
        world.done();
        write(&mut world, 1..16, &[]);
        let prompt = Message::User(UserMessage { created: Some(world.now), by, ..Default::default() });
        world.pass(1000);
        let mut started = 0;
        for revision in 16..36 {
            let (from, to) = if revision % 2 == 0 { ("ses_a", "ses_b") } else { ("ses_b", "ses_a") };
            post(&mut world, revision, from, to);
            let messages = |session: &str| if session == "ses_b" { vec![prompt.clone()] } else { vec![] };
            started += settle_with(&mut world, messages).0;
            world.pass(1000);
        }
        assert_eq!(started, if counts { 20 } else { 5 }, "by {name:?}, in a thread: {thread}");
    }
}

#[test]
fn a_request_that_only_goes_away_is_no_answer() {
    // Its run was stopped, or it was gone when the connection came back.
    for (how, started) in [(Ended::Unanswered, 5), (Ended::Unknown, 5), (Ended::Here, 15), (Ended::Elsewhere, 15)] {
        let mut world = two();
        write(&mut world, 1..16, &[]);
        world.agents(vec![Update::Asked(asks("per_1", Some("ses_b")))]);
        ends(&mut world, "per_1", how);
        world.pass(2000);
        assert_eq!(write(&mut world, 16..31, &[]).0, started, "{how:?}");
    }
}

#[test]
fn let_them_go_on_and_what_the_user_did_survive_a_restart() {
    let mut world = two();
    write(&mut world, 1..22, &[]);
    world.desktop(desktop::News::Chose { key: KEY.into(), choice: "go_on".into() });
    // Killed before it heard that what waited has arrived.
    world.done();
    world.kill();
    world.pass(1000);
    world.arrive(vec![session("ses_a"), session("ses_b")]);
    assert_eq!(settle(&mut world, &[]).0, 1);
    world.pass(1000);
    assert_eq!(write(&mut world, 22..50, &[]).0, 20 - 1);
}

fn told_text(did: &[Did]) -> Vec<String> {
    let texts = did.iter().filter_map(|did| match did {
        Did::Sent(_, Command::Tell { text, .. }) => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

#[test]
fn only_so_many_letters_are_kept_and_the_rest_is_told_as_a_number() {
    let kept = |world: &World| {
        let kept = std::fs::read_to_string(world.folder.join("delivery.json")).unwrap();
        serde_json::from_str::<serde_json::Value>(&kept).unwrap()["waiting"].as_array().unwrap().len()
    };
    let flood = |world: &mut World, revisions: std::ops::Range<u64>| {
        for revision in revisions {
            post(world, revision, "ses_a", "ses_b");
            settle(world, &[]);
        }
    };
    let mut world = two();
    flood(&mut world, 1..21);
    flood(&mut world, 21..521);
    assert_eq!(kept(&world), 20);
    world.kill();
    world.arrive(vec![session("ses_a"), session("ses_b")]);
    settle(&mut world, &[]);
    world.pass(1000);
    world.desktop(desktop::News::Chose { key: KEY.into(), choice: "go_on".into() });
    let (started, did) = settle(&mut world, &[]);
    let texts = told_text(&did);
    assert_eq!((started, texts.len(), kept(&world)), (21, 21, 0));
    let last = texts.last().unwrap();
    assert!(last.starts_with("From: a program") && last.contains("480 more messages from the agent ses_a"), "{last}");
    world.pass(HOUR);
    assert_eq!(told_text(&settle(&mut world, &[]).1), [] as [&str; 0], "it is said once");

    // Stopped, nobody hears of them.
    let mut world = two();
    flood(&mut world, 1..60);
    world.desktop(desktop::News::Chose { key: KEY.into(), choice: "stop".into() });
    let (_, did) = settle(&mut world, &[]);
    assert_eq!((told_text(&did).len(), kept(&world)), (0, 0));
    world.pass(1000);
    answer(&mut world, "per_1", "ses_b");
    flood(&mut world, 60..61);
    assert_eq!(told_text(&settle(&mut world, &[]).1), [] as [&str; 0]);
}

#[test]
fn after_a_restart_nothing_is_decided_about_a_stopped_pair_before_the_conversations_are_known() {
    let mut world = two();
    write(&mut world, 1..22, &[]);
    world.desktop(desktop::News::Chose { key: KEY.into(), choice: "stop".into() });
    settle(&mut world, &[]);
    world.pass(1000);
    // While the program is away, the user writes to one of them.
    let written = Message::User(UserMessage { created: Some(world.now), ..Default::default() });
    world.pass(1000);
    world.kill();
    world.agents(vec![Update::Connected]);
    post(&mut world, 22, "ses_a", "ses_b");
    world.pass(30_000);
    assert_eq!(settle(&mut world, &[]).0, 0);
    world.arrive(vec![session("ses_a"), session("ses_b")]);
    assert_eq!(settle(&mut world, &[written]).0, 1, "it isn't dropped");
}

/// Letters that are dropped before anything is decided must not each become one that says so.
#[test]
fn what_was_dropped_is_said_only_when_the_agents_may_go_on() {
    let flood = |world: &mut World, revisions: std::ops::Range<u64>| {
        let mut sent = Vec::new();
        for revision in revisions {
            post(world, revision, "ses_a", "ses_b");
            for did in world.done() {
                if let Did::Sent(ticket, Command::Tell { text, .. }) = did {
                    world.agents(vec![Update::Done(ticket)]);
                    sent.push(text);
                }
            }
        }
        sent
    };
    // The messages of both are asked for, and nobody answers yet.
    let mut world = two();
    assert_eq!(flood(&mut world, 1..81).len(), 20);
    world.messages("ses_a", vec![]);
    world.messages("ses_b", vec![]);
    let (started, did) = settle(&mut world, &[]);
    assert_eq!((started, asked(&did)), (0, 1), "now the user is asked");

    // After a restart the conversations aren't known yet.
    world.kill();
    world.agents(vec![Update::Connected]);
    assert_eq!(flood(&mut world, 81..141), [] as [&str; 0]);
    world.arrive(vec![session("ses_a"), session("ses_b")]);
    assert_eq!(settle(&mut world, &[]).0, 0);
    world.pass(1000);
    world.desktop(desktop::News::Chose { key: KEY.into(), choice: "go_on".into() });
    let texts = told_text(&settle(&mut world, &[]).1);
    assert_eq!(texts.len(), 21);
    assert!(texts[20].contains("100 more messages from the agent ses_a"), "{}", texts[20]);
}
