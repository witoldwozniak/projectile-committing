//! What agents are told.

use std::collections::HashMap;

use delivery::tracker::News;
use serde_json::json;
use types::tracker::{
    Address, Author, Content, Edit, Forward, Post, Project, ProjectState, Reaction, Record, Reply, RuleState,
};
use types::{Command, Refusal, Session, Settings, Ticket, Update};

use crate::world::{Did, HOME, World, answered, on, record, said, session, unsure};

/// A letter as the harness gets it.
#[derive(Clone, Debug, PartialEq)]
struct Letter {
    ticket: Ticket,
    session: String,
    id: String,
    text: String,
    wake: bool,
}

fn letters(sent: Vec<(Ticket, Command)>) -> Vec<Letter> {
    let letters = sent.into_iter().filter_map(|(ticket, command)| match command {
        Command::Tell { session, id, text, wake, .. } => Some(Letter { ticket, session, id, text, wake }),
        _ => None,
    });
    letters.collect()
}

fn reaction(revision: u64, session: &str, emoji: &str) -> Record {
    let content = Content::Reaction(Reaction { on: on(session, "msg_1"), emoji: emoji.into() });
    record(revision, &format!("reaction_{revision}"), Author::User, content)
}

fn waiting(world: &World) -> usize {
    let text = std::fs::read_to_string(world.folder.join("delivery.json")).unwrap();
    serde_json::from_str::<serde_json::Value>(&text).unwrap()["waiting"].as_array().unwrap().len()
}

#[test]
fn each_thing_that_is_done_with_a_message_reaches_the_right_agent() {
    let talk = vec![said("msg_1", "Light the lamp"), answered("msg_2", "It is lit.")];
    let forward = Forward { on: on("ses_a", "msg_2"), text: "It is lit.".into(), to: "ses_b".into(), note: "".into() };
    let edit = |text: Option<&str>| Content::Edit(Edit { on: on("ses_a", "msg_1"), text: text.map(str::to_owned) });
    let post = Post { to: Address::Session("ses_b".into()), text: "Hi".into() };
    let agent = Author::Agent("ses_a".into());
    let all = [
        (
            Author::User,
            Content::Reaction(Reaction { on: on("ses_a", "msg_2"), emoji: "👍".into() }),
            "ses_a",
            true,
            "👍 to your message msg_2, which says:\n> It is lit.",
        ),
        (
            Author::User,
            Content::Reply(Reply { on: on("ses_a", "msg_2"), message: "msg_3".into() }),
            "ses_a",
            false,
            "msg_3 answers your message msg_2, which says:\n> It is lit.",
        ),
        (
            Author::User,
            edit(Some("Light both")),
            "ses_a",
            true,
            "the user's message msg_1, which says:\n> Light the lamp\nIt should have said:\n> Light both",
        ),
        (Author::User, edit(None), "ses_a", false, "deleted the user's message msg_1, which says:\n> Light the lamp"),
        (Author::User, Content::Forward(forward), "ses_b", true, "> It is lit."),
        (agent, Content::Post(post), "ses_b", true, "The agent \"Title of ses_a\" (ses_a) writes to you:\n> Hi"),
    ];
    for (author, content, to, wake, words) in all {
        let mut world = World::new(Settings::default());
        world.agents(vec![Update::Session(Box::new(session("ses_b")))]);
        world.record(record(1, "record_1", author, content.clone()));
        if content.on().is_some() && !matches!(content, Content::Forward(_)) {
            assert!(matches!(&world.sent()[..], [(_, Command::Open { session, .. })] if session == "ses_a"));
            world.messages("ses_a", talk.clone());
        }
        let sent = letters(world.sent());
        let [letter] = &sent[..] else { panic!("{}: {sent:?}", content.kind()) };
        assert_eq!((&*letter.session, letter.wake), (to, wake), "{}", content.kind());
        assert!(letter.text.contains(words), "{}: {}", content.kind(), letter.text);
        assert_eq!(waiting(&world), 1, "it is not done before the harness says so");
        world.agents(vec![Update::Done(letter.ticket)]);
        assert_eq!(waiting(&world), 0);
        world.pass(120_000);
        assert_eq!(letters(world.sent()), []);
    }
}

#[test]
fn a_message_that_is_far_back_is_looked_for_and_the_letter_goes_without_it_in_the_end() {
    let mut world = World::new(Settings::default());
    world.record(reaction(1, "ses_a", "👍"));
    world.done();
    let page = |messages, older| Update::Older { session: "ses_a".into(), messages, older };
    world.agents(vec![Update::Messages {
        session: "ses_a".into(),
        messages: vec![answered("msg_9", "Late")],
        older: true,
    }]);
    assert!(matches!(&world.sent()[..], [(_, Command::Older { .. })]));
    world.agents(vec![page(vec![said("msg_1", "Early")], true)]);
    let sent = world.sent();
    assert!(matches!(&sent[1], (_, Command::Close { .. })), "{sent:?}");
    assert!(letters(sent)[0].text.contains("> Early"));

    world.record(reaction(2, "ses_a", "👎"));
    world.done();
    world.pass(1000);
    world.record(reaction(3, "ses_a", "👎"));
    world.agents(vec![Update::Refused { ticket: Ticket(0), why: unsure() }]);
    assert_eq!(letters(world.sent()), [], "one after the other");
}

#[test]
fn nothing_is_lost_while_the_harness_or_its_answer_is_missing() {
    let mut world = World::silent(Settings::default());
    world.tracker(News::All { revision: 1, records: vec![reaction(1, "ses_far", "👍")] });
    world.pass(600_000);
    assert_eq!(letters(world.sent()), [], "nobody is there");
    world.arrive(vec![session("ses_a")]);
    let first = letters(world.sent()).remove(0);
    assert!(first.text.contains("the message msg_1 of this conversation"), "a session that isn't on the list");
    world.agents(vec![Update::Refused { ticket: first.ticket, why: unsure() }]);
    assert_eq!(letters(world.sent()), []);
    world.pass(1000);
    let second = letters(world.sent()).remove(0);
    assert_eq!(second.id, first.id);
    // No answer at all.
    world.pass(60_000);
    let third = letters(world.sent()).remove(0);
    assert_eq!(third.id, first.id);
    // One that comes late counts for the letter that it is about.
    world.agents(vec![Update::Done(second.ticket), Update::Done(third.ticket)]);
    world.pass(120_000);
    assert_eq!((letters(world.sent()), waiting(&world)), (vec![], 0));
}

#[test]
fn a_letter_that_is_refused_for_good_is_said_to_the_user_and_does_not_hold_up_the_next() {
    let mut world = World::new(Settings::default());
    world.record(reaction(1, "ses_far", "👍"));
    world.record(reaction(2, "ses_far", "👀"));
    let mut tries = 0;
    let shown = loop {
        let done = world.done();
        let commands = done.iter().filter_map(|did| match did {
            Did::Sent(ticket, command) => Some((*ticket, command.clone())),
            _ => None,
        });
        let sent = letters(commands.collect());
        if let Some(Did::Shown { title, text, .. }) = done.iter().find(|did| matches!(did, Did::Shown { .. })) {
            assert!(sent.iter().all(|letter| letter.text.contains("👀")), "{sent:?}");
            break (title.clone(), text.clone());
        }
        for letter in sent.iter().filter(|letter| letter.text.contains("👍")) {
            tries += 1;
            let why = Refusal::Failed("no such session".into());
            world.agents(vec![Update::Refused { ticket: letter.ticket, why }]);
        }
        world.pass(1000);
        assert!(world.now < crate::world::START + 600_000);
    };
    assert_eq!((tries, shown), (5, ("A reaction didn't reach the agent".into(), "no such session".into())));
}

#[test]
fn a_change_that_came_before_the_letter_went_takes_its_place() {
    let mut world = World::silent(Settings::default());
    world.tracker(News::All { revision: 0, records: vec![] });
    world.record(record(1, "reaction_1", Author::User, reaction(1, "ses_far", "👍").content));
    world.record(record(2, "reaction_1", Author::User, reaction(1, "ses_far", "👎").content));
    world.record(reaction(3, "ses_far", "👀"));
    world.tracker(News::Changed { revision: 4, id: "reaction_3".into(), record: None });
    world.arrive(vec![]);
    let sent = letters(world.sent());
    assert!(sent.len() == 1 && sent[0].text.contains("👎"), "{sent:?}");
    world.agents(vec![Update::Done(sent[0].ticket)]);
    assert_eq!((letters(world.sent()), waiting(&world)), (vec![], 0), "the one that was taken back isn't told");
}

#[test]
fn a_post_to_a_project_waits_for_its_coordinator() {
    let mut world = World::new(Settings::default());
    let project = Project { name: "Lighthouse".into(), directory: HOME.into(), state: ProjectState::Active };
    world.record(record(1, "project_1", Author::User, Content::Project(project)));
    let post = Post { to: Address::Project("project_1".into()), text: "Is it lit?".into() };
    world.record(record(2, "post_1", Author::Agent("ses_far".into()), Content::Post(post)));
    world.pass(1000);
    assert_eq!((letters(world.sent()), waiting(&world)), (vec![], 1));
    let coordinator = Session { agent: Some("coordinator".into()), ..session("ses_c") };
    let worker = Session { agent: Some("builder".into()), ..session("ses_w") };
    world.agents(vec![Update::Session(Box::new(worker)), Update::Session(Box::new(coordinator))]);
    let sent = letters(world.sent());
    assert_eq!(sent.iter().map(|letter| &*letter.session).collect::<Vec<_>>(), ["ses_c"]);
}

/// What the harness has after all of it, as OpenCode keeps it: a second message with an id that it has is none.
#[derive(Default)]
struct Harness {
    /// By session, in their order.
    has: HashMap<String, Vec<String>>,
    open: Vec<Letter>,
}

struct Random(u64);

impl Random {
    fn below(&mut self, end: u64) -> u64 {
        // xorshift64
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }
}

/// Whatever happens in whatever order, and however often this program is killed: each change arrives once, and those of
/// one session in their order. A kill can come before the file was written although the harness was told already, and then
/// the file is put back to what it was.
#[test]
fn everything_arrives_once_however_often_the_program_is_killed() {
    for seed in 1..=150 {
        let mut random = Random(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed));
        let mut world = World::new(Settings::default());
        let mut harness = Harness::default();
        let mut records: Vec<Record> = Vec::new();
        let mut steps = 0;
        loop {
            steps += 1;
            assert!(steps < 5000, "seed {seed} doesn't come to an end");
            // After a while nothing new goes wrong.
            let troubled = steps < 60;
            let file = world.folder.join("delivery.json");
            let before = std::fs::read(&file).ok();
            match random.below(if troubled { 8 } else { 3 }) {
                0 | 1 if harness.open.is_empty() => world.pass(2000),
                0 | 1 => {
                    let at = usize::try_from(random.below(harness.open.len() as u64)).unwrap();
                    let letter = harness.open.remove(at);
                    let has = harness.has.entry(letter.session.clone()).or_default();
                    if !has.contains(&letter.id) {
                        has.push(letter.id.clone());
                    }
                    if !troubled || random.below(2) == 0 {
                        world.agents(vec![Update::Done(letter.ticket)]);
                    }
                }
                2 => world.pass(30_000),
                3 | 4 if records.len() < 12 => {
                    let revision = records.len() as u64 + 1;
                    records.push(reaction(
                        revision,
                        ["ses_x", "ses_y"][usize::try_from(random.below(2)).unwrap()],
                        "👍",
                    ));
                    world.record(records.last().unwrap().clone());
                }
                5 => world.agents(vec![Update::Offline("gone".into())]),
                _ => {
                    // What it asked for at the last moment may still arrive.
                    let sent = letters(world.sent());
                    harness.open.extend(sent);
                    if let Some(before) = before.filter(|_| random.below(2) == 0) {
                        std::fs::write(&file, before).unwrap();
                    }
                    world.kill();
                    world.tracker(News::All { revision: records.len() as u64, records: records.clone() });
                }
            }
            harness.open.extend(letters(world.sent()));
            if random.below(2) == 0 || !troubled {
                world.agents(vec![Update::Connected]);
                harness.open.extend(letters(world.sent()));
            }
            if !troubled && harness.open.is_empty() && waiting(&world) == 0 {
                break;
            }
        }
        for name in ["ses_x", "ses_y"] {
            let wanted: Vec<String> = records
                .iter()
                .filter(|record| record.content.on().unwrap().session == name)
                .map(delivery::letters::id)
                .collect();
            assert_eq!(harness.has.remove(name).unwrap_or_default(), wanted, "seed {seed}, {name}");
        }
    }
}

/// Which rules reach whom is the plugin's part: `tests/live`.
#[test]
fn only_rules_that_the_user_accepted_are_handed_on_while_they_are_on() {
    let project = Project { name: "Lighthouse".into(), directory: HOME.into(), state: ProjectState::Active };
    let rule = |revision, id: &str, project: Option<&str>, text: &str, state| {
        let from = on("ses_a", "msg_1");
        let fields = json!({ "from": from, "project": project, "state": state, "text": text });
        record(revision, id, Author::User, serde_json::from_value(json!({ "kind": "rule", "fields": fields })).unwrap())
    };
    let mut world = World::new(Settings::default());
    let kept = |world: &World| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(world.folder.join("rules.json")).unwrap()).unwrap()
    };
    assert_eq!(kept(&world), json!([]));
    world.record(record(1, "project_1", Author::User, Content::Project(project)));
    world.record(rule(2, "rule_1", None, "Say it short", RuleState::Suggested));
    assert_eq!(kept(&world), json!([]));
    world.record(rule(3, "rule_1", None, "Say it short", RuleState::On));
    world.record(rule(4, "rule_2", Some("project_1"), "Light it first", RuleState::On));
    let short = json!({ "project": null, "text": "Say it short" });
    let first = json!({ "project": HOME, "text": "Light it first" });
    assert_eq!(kept(&world), json!([short, first]));
    world.record(rule(5, "rule_1", None, "Say it short", RuleState::Off));
    assert_eq!(kept(&world), json!([first]));
    world.tracker(News::Changed { revision: 6, id: "rule_2".into(), record: None });
    assert_eq!(kept(&world), json!([]));
}
