//! What happens while agents work.

use delivery::desktop::News;
use delivery::policy;
use delivery::service::Heard;
use delivery::windows::{self, About, Problem, Said, Server, Told};
use types::{Command, Message, Part, Reply, Session, Settings, Step, StepState, Ticket, Update, Versions};

use crate::world::{Did, World, all, asks, session};

fn works(session: &str, works: bool) -> Update {
    Update::Works { session: session.into(), works }
}

fn awake(world: &mut World) -> Vec<bool> {
    world.done().iter().filter_map(|did| if let Did::Awake(awake) = did { Some(*awake) } else { None }).collect()
}

#[test]
fn the_computer_stays_awake_while_an_agent_works_and_for_a_minute() {
    let mut world = World::new(Settings::default());
    world.pass(1000);
    assert_eq!(awake(&mut world), [false; 0]);
    world.agents(vec![works("ses_a", true)]);
    world.pass(3_600_000);
    assert_eq!(awake(&mut world), [true]);
    world.agents(vec![works("ses_a", false)]);
    world.pass(59_000);
    assert_eq!(awake(&mut world), [false; 0]);
    world.agents(vec![works("ses_a", true)]);
    world.agents(vec![works("ses_a", false)]);
    world.pass(59_999);
    assert_eq!(awake(&mut world), [false; 0], "a minute from the last one on");
    world.pass(1);
    assert_eq!(awake(&mut world), [false]);
}

/// What an agent does now: a tool that runs, by the thread that it started, or by itself.
fn runs(threads: &[Option<&str>]) -> Message {
    let step = |thread: &Option<&str>| {
        let thread = thread.map(str::to_owned);
        Part::Step(Box::new(Step { state: StepState::Running, thread, ..Step::default() }))
    };
    Message::Reply(Box::new(Reply {
        id: "msg_2".into(),
        parts: threads.iter().map(step).collect(),
        ..Reply::default()
    }))
}

#[test]
fn an_agent_that_waits_for_the_user_does_not_keep_it_awake() {
    let mut world = World::new(Settings::default());
    let thread = Session { parent: Some("ses_a".into()), ..session("ses_t") };
    world.agents(vec![Update::Session(Box::new(thread)), works("ses_a", true), works("ses_t", true)]);
    assert_eq!(awake(&mut world), [true]);
    world.agents(vec![Update::Asked(asks("per_1", Some("ses_t")))]);
    assert!(
        commands(&mut world)
            .iter()
            .any(|command| matches!(command, Command::Open { session, .. } if session == "ses_a"))
    );
    world.messages("ses_a", vec![runs(&[Some("ses_t")])]);
    world.pass(61_000);
    assert_eq!(awake(&mut world), [false], "neither the thread nor the one that waits for it");
    // It goes on with something else beside the thread.
    world.messages("ses_a", vec![runs(&[Some("ses_t"), None])]);
    world.pass(600_000);
    assert_eq!(awake(&mut world), [true]);
    world.messages("ses_a", vec![runs(&[Some("ses_t")])]);
    world.pass(61_000);
    assert_eq!(awake(&mut world), [false]);
    world.agents(vec![Update::Answered("per_1".into())]);
    let did = world.done();
    assert!(did.contains(&Did::Awake(true)));
    assert!(did.iter().any(|did| matches!(did, Did::Sent(_, Command::Close { session }) if session == "ses_a")));
    world.agents(vec![Update::Offline("gone".into())]);
    world.pass(61_000);
    assert_eq!(awake(&mut world), [false], "nobody knows whether it still works");
}

#[test]
fn the_switch_lets_the_computer_sleep() {
    let off = Settings { stay_awake: false, ..Settings::default() };
    let mut world = World::new(off.clone());
    world.agents(vec![works("ses_a", true)]);
    world.pass(120_000);
    assert_eq!(awake(&mut world), [false; 0]);
    world.set(Settings::default());
    assert_eq!(awake(&mut world), [true]);
    world.set(off);
    assert_eq!(awake(&mut world), [false]);
}

fn commands(world: &mut World) -> Vec<Command> {
    world.sent().into_iter().map(|(_, command)| command).collect()
}

#[test]
fn whether_threads_go_on_after_a_restart_is_said_to_the_harness_each_time() {
    for go_on in [true, false] {
        let mut world = World::silent(Settings { go_on, ..Settings::default() });
        world.pass(1000);
        assert_eq!(commands(&mut world), []);
        world.arrive(vec![]);
        assert!(commands(&mut world).contains(&Command::GoOnAfterRestart(go_on)));
        world.set(Settings { go_on: !go_on, ..Settings::default() });
        assert_eq!(commands(&mut world), [Command::GoOnAfterRestart(!go_on)]);
        world.agents(vec![Update::Offline("gone".into()), Update::Connected]);
        assert_eq!(commands(&mut world), [Command::GoOnAfterRestart(!go_on)], "it may be another one");
    }
}

const DAY: i64 = 24 * 3_600_000;

#[test]
fn new_versions_are_looked_for_and_said_to_the_windows_unless_that_is_off() {
    let count = |world: &mut World| commands(world).iter().filter(|command| **command == Command::Versions).count();
    let mut world = World::silent(Settings::default());
    world.arrive(vec![]);
    assert_eq!(count(&mut world), 1);
    world.pass(DAY);
    assert_eq!(count(&mut world), 2);
    world.window(1, false, &[]);
    world.done();
    let versions = Versions::default();
    world.agents(vec![Update::Versions(versions.clone())]);
    assert_eq!(world.done(), [Did::Told(1, Told::Versions(versions.clone()))]);
    world.window(2, false, &[]);
    assert!(world.done().contains(&Did::Told(2, Told::Versions(versions))), "one that opens later hears of it too");
    world.set(Settings { look_for_updates: false, ..Settings::default() });
    world.pass(7 * DAY);
    assert_eq!(count(&mut world), 0);
}

#[test]
fn nothing_that_can_wait_is_looked_for_while_the_screen_is_locked_or_power_is_saved() {
    let looks = |world: &mut World| {
        let all = commands(world);
        let of = |wanted: Command| all.iter().filter(|command| **command == wanted).count();
        (of(Command::Limits) > 0, of(Command::Versions) > 0)
    };
    for (rests, wakes) in [(News::Locked(true), News::Locked(false)), (News::SavesPower(true), News::SavesPower(false))]
    {
        let mut world = World::new(Settings::default());
        world.window(1, false, &[]);
        world.desktop(rests.clone());
        assert!(world.done().contains(&Did::Told(1, Told::Rests(true))));
        world.agents(vec![works("ses_a", true)]);
        world.pass(DAY);
        let did = world.done();
        assert!(did.contains(&Did::Awake(true)) && !did.contains(&Did::Awake(false)), "agents go on");
        assert!(!did.iter().any(|did| matches!(did, Did::Sent(..))), "{did:?}");
        world.desktop(wakes);
        assert_eq!(looks(&mut world), (true, true), "it makes up for it");

        world.set(Settings { rest_when_locked: false, ..Settings::default() });
        world.desktop(rests);
        world.pass(DAY);
        assert_eq!(looks(&mut world), (true, true), "the switch is off");
    }
}

#[test]
fn what_is_wrong_is_said_to_every_window_until_it_is_well_again() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    world.done();
    world.hear(delivery::service::Heard::Settings(Err("a mistake".into())));
    world.hear(delivery::service::Heard::Settings(Err("a mistake".into())));
    let wrong = |about, words: &str| Told::Wrong(vec![Problem { about, words: words.into() }]);
    // Once with the words alone, for a window from before the other.
    let both = [Told::Problems(vec!["a mistake".into()]), wrong(About::Other, "a mistake")];
    assert_eq!(world.done(), both.map(|told| Did::Told(1, told)));
    world.window(2, true, &[]);
    assert!(world.done().contains(&Did::Told(2, Told::Problems(vec!["a mistake".into()]))));
    world.set(Settings::default());
    assert!(world.done().contains(&Did::Told(1, Told::Problems(vec![]))));
    let unreadable = delivery::tracker::News::Unreadable { id: "post_1".into(), why: "broken".into() };
    let last = |world: &mut World| -> Option<Vec<String>> {
        let mut told = world.done().into_iter().filter_map(|did| match did {
            Did::Told(1, Told::Problems(problems)) => Some(problems),
            _ => None,
        });
        told.next_back()
    };
    world.tracker(unreadable.clone());
    assert_eq!(last(&mut world), Some(vec!["broken".into()]));
    world.tracker(delivery::tracker::News::Offline("gone".into()));
    world.pass(2000);
    world.tracker(unreadable);
    world.tracker(all(1, vec![]));
    assert_eq!(last(&mut world), Some(vec!["broken".into()]), "it is still there");
    world.tracker(delivery::tracker::News::Offline("gone".into()));
    world.tracker(all(1, vec![]));
    assert_eq!(last(&mut world), Some(vec![]));
    // A refusal that a person can't do anything about is no problem.
    let why = types::Refusal::NotSupported("not yet".into());
    world.agents(vec![Update::Refused { ticket: Ticket(1), why }]);
    assert_eq!(world.done(), []);
}

#[test]
fn a_tracker_that_is_out_of_reach_for_a_moment_is_not_mentioned() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    world.done();
    let gone = |why: &str| delivery::tracker::News::Offline(why.into());
    let problems = |world: &mut World| -> Vec<Vec<String>> {
        let did = world.done().into_iter().filter_map(|did| match did {
            Did::Told(1, Told::Problems(problems)) => Some(problems),
            _ => None,
        });
        did.collect()
    };
    world.tracker(gone("no proof"));
    world.pass(1000);
    world.tracker(all(1, vec![]));
    world.pass(10_000);
    assert_eq!(problems(&mut world), [] as [Vec<String>; 0]);
    for why in ["first", "second"] {
        world.tracker(gone(why));
        world.pass(1000);
    }
    assert_eq!(problems(&mut world), [["second"]]);
    world.tracker(gone("third"));
    world.tracker(all(1, vec![]));
    assert_eq!(problems(&mut world), [vec!["third".to_owned()], vec![]]);
}

#[test]
fn a_window_gets_a_sign_of_life_every_ten_seconds() {
    let mut world = World::new(Settings::default());
    world.pass(60_000);
    assert_eq!(world.signs(), 0, "nobody listens");
    world.window(1, true, &[]);
    world.pass(60_000);
    assert!((6..=7).contains(&world.signs()));
    // Also when nothing else happens and the harness is away.
    world.agents(vec![Update::Offline("gone".into())]);
    world.signs();
    world.pass(600_000);
    assert_eq!(world.signs(), 60);
}

#[test]
fn a_server_that_ended_is_said_in_one_line_until_a_while_after_the_next_one_runs() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    let last = |world: &mut World| {
        let told = world.done().into_iter().rev().find_map(|did| match did {
            Did::Told(1, Told::Wrong(problems)) => Some(problems),
            _ => None,
        });
        told.map(|problems| problems.into_iter().map(|problem| problem.about).collect::<Vec<_>>())
    };
    let says = |world: &mut World, server| world.hear(Heard::Windows(windows::News::Said(7, Said::Server(server))));
    last(&mut world);
    world.agents(vec![Update::Offline("connection refused".into())]);
    assert_eq!(last(&mut world), Some(vec![About::Agents]));
    says(&mut world, Server::Ended);
    assert_eq!(last(&mut world), Some(vec![About::NoServer]));
    says(&mut world, Server::Back);
    // Nobody has reached the new one yet.
    assert_eq!(last(&mut world), Some(vec![About::Agents, About::NewServer]));
    says(&mut world, Server::Ended);
    world.pass(policy::SERVER_SAID);
    assert_eq!(last(&mut world), Some(vec![About::NoServer]));
    world.done();
    says(&mut world, Server::GivenUp);
    // The user decides, in each window, also in one that comes later.
    let note = |did: &[Did], who| {
        did.iter().any(|did| matches!(did, Did::Told(to, Told::Note(note)) if *to == who && note.choices.len() == 2))
    };
    assert!(note(&world.done(), 1));
    world.window(2, false, &[]);
    assert!(note(&world.done(), 2));
    for (choice, why) in [("why", true), ("again", false)] {
        world.hear(Heard::Windows(windows::News::Said(
            2,
            Said::Chose { key: "no server".into(), choice: choice.into() },
        )));
        let did = world.done();
        // It can be answered again after "More".
        assert_eq!((did.contains(&Did::Server { why }), note(&did, 2)), (true, why));
    }
    says(&mut world, Server::Ended);
    assert!(world.done().contains(&Did::Told(2, Told::NoteGone("no server".into()))));
    says(&mut world, Server::Fails);
    says(&mut world, Server::Back);
    world.window(3, false, &[]);
    assert!(!note(&world.done(), 3));
    world.arrive(Vec::new());
    world.pass(policy::SERVER_SAID - 1);
    assert_eq!(last(&mut world), Some(vec![About::NewServer]));
    world.pass(1);
    assert_eq!(last(&mut world), Some(Vec::new()));
}

#[test]
fn each_problem_says_what_it_is_about() {
    let mut world = World::new(Settings::default());
    world.window(1, true, &[]);
    let hear = |world: &mut World, part| world.hear(Heard::Problem(part, Some(format!("{part} is broken"))));
    ["sounds", "awake", delivery::service::TRACKER].into_iter().for_each(|part| hear(&mut world, part));
    world.hear(Heard::Desktop(News::Problem(Some("no notifications".into()))));
    world.agents(vec![Update::Offline("not connected".into())]);
    // One bad record keeps nothing else from the agents.
    world.tracker(delivery::tracker::News::Unreadable { id: "post_1".into(), why: "a bad record".into() });
    let last = world.done().into_iter().rev().find_map(|did| match did {
        Did::Told(1, Told::Wrong(problems)) => Some(problems),
        _ => None,
    });
    let mut told: Vec<(String, About)> =
        last.unwrap().into_iter().map(|problem| (problem.words, problem.about)).collect();
    told.sort_by(|one, other| one.0.cmp(&other.0));
    let expected = [
        ("a bad record", About::Other),
        ("awake is broken", About::Sleep),
        ("keeper is broken", About::NoTracker),
        ("no notifications", About::Notifications),
        ("not connected", About::Agents),
        ("sounds is broken", About::Sounds),
    ];
    assert_eq!(told, expected.map(|(words, about)| (words.to_owned(), about)));
}
