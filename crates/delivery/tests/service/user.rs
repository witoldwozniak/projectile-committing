//! What the user is told, and what they hear.

use delivery::desktop;
use delivery::notices::{Kind, Notice, Opens};
use delivery::policy;
use delivery::service::Heard;
use delivery::tracker::News;
use delivery::windows::{self, Said, Told};
use types::agents::Place;
use types::tracker::{
    Author, Content, Event, Happened, LeadsTo, Project, ProjectState, Record, Reminder, Task, TaskState,
};
use types::{Halt, Halted, Notifications, Outcome, Session, Settings, Sound, Time, Update};

use crate::world::{Did, HOME, START, World, all, answered, asks, ended, on, record, said, session};

fn everything() -> Settings {
    Settings { notifications: Notifications::Everything, ..Settings::default() }
}

fn sounds(did: &[Did]) -> Vec<Sound> {
    did.iter().filter_map(|did| if let Did::Played(sound) = did { Some(*sound) } else { None }).collect()
}

fn titles(did: &[Did]) -> Vec<&str> {
    did.iter().filter_map(|did| if let Did::Shown { title, .. } = did { Some(&**title) } else { None }).collect()
}

fn notes(did: &[Did]) -> Vec<&Notice> {
    did.iter().filter_map(|did| if let Did::Told(_, Told::Note(note)) = did { Some(note) } else { None }).collect()
}

fn project() -> types::tracker::Record {
    let project = Project { name: "Lighthouse".into(), directory: HOME.into(), state: ProjectState::Active };
    record(1, "project_1", Author::User, Content::Project(project))
}

fn event(revision: u64, what: Happened, task: Option<&str>, at: i64) -> types::tracker::Record {
    let event = Event {
        project: "project_1".into(),
        task: task.map(str::to_owned),
        who: Author::Agent("ses_w".into()),
        what,
        text: "The lamp".into(),
        why: None,
        asks: None,
        leads_to: None,
        at,
    };
    record(revision, &format!("event_{revision}"), Author::Agent("ses_a".into()), Content::Event(event))
}

/// Something of each kind happens, one after the other. Returns what was done at each.
fn all_of_it(world: &mut World) -> Vec<Vec<Did>> {
    let mut all = Vec::new();
    world.record(project());
    world.done();
    world.agents(vec![Update::Asked(asks("per_1", Some("ses_a")))]);
    world.pass(10_000);
    all.push(world.done());
    let now = world.now;
    world.run_ends(ended("ses_f", now, Outcome::Failed), vec![said("msg_1", "Go")]);
    world.pass(10_000);
    all.push(world.done());
    let now = world.now;
    world.record(event(2, Happened::Merged, None, now));
    world.pass(10_000);
    all.push(world.done());
    let now = world.now;
    let thread = Session { parent: Some("ses_a".into()), ..ended("ses_t", now, Outcome::Succeeded) };
    world.run_ends(thread, vec![said("msg_1", "Go"), answered("msg_2", "Done")]);
    world.pass(10_000);
    all.push(world.done());
    let now = world.now;
    world.run_ends(ended("ses_m", now, Outcome::Succeeded), vec![said("msg_1", "Go"), answered("msg_2", "Here")]);
    world.pass(10_000);
    all.push(world.done());
    let reminder = Reminder { on: on("ses_a", "msg_1"), at: world.now, note: "Look".into(), done: false };
    world.record(record(3, "reminder_1", Author::User, Content::Reminder(reminder)));
    world.pass(10_000);
    all.push(world.done());
    all
}

const TITLES: [&str; 6] = [
    "Needs you in lighthouse",
    "Title of ses_f failed in lighthouse",
    "Merged in Lighthouse",
    "Title of ses_t finished in lighthouse",
    "Title of ses_m answered in lighthouse",
    "Reminder in lighthouse",
];
const SOUNDS: [Option<Sound>; 6] = [
    Some(Sound::Question),
    Some(Sound::Failure),
    Some(Sound::Merge),
    Some(Sound::Finished),
    Some(Sound::Message),
    None,
];

/// Each setting, with the window closed, in the background and in front: what comes, how, and once.
#[test]
fn each_setting_sends_what_it_should_once_wherever_the_window_is() {
    let settings = [
        (Notifications::Off, [false; 6]),
        (Notifications::NeedsUser, [true, true, false, false, false, true]),
        (Notifications::Everything, [true; 6]),
    ];
    for (notifications, comes) in settings {
        for (window, in_front) in [(None, false), (Some(false), false), (Some(true), true)] {
            let mut world = World::new(Settings { notifications, ..Settings::default() });
            if let Some(focused) = window {
                world.window(1, focused, &["ses_other"]);
            }
            for (at, did) in all_of_it(&mut world).iter().enumerate() {
                let name = format!("{notifications:?}, window {window:?}, {}", TITLES[at]);
                let wanted: Vec<&str> = comes[at].then_some(TITLES[at]).into_iter().collect();
                let by_window: Vec<&str> = notes(did).iter().map(|note| &*note.title).collect();
                let none: Vec<&str> = Vec::new();
                let (system, note) = if in_front { (none, wanted) } else { (wanted, none) };
                assert_eq!((titles(did), by_window), (system, note), "{name}");
                let sound = SOUNDS[at].filter(|_| comes[at]);
                assert_eq!(sounds(did), sound.into_iter().collect::<Vec<_>>(), "{name}");
            }
        }
    }
}

#[test]
fn nothing_is_said_about_the_thread_on_screen_or_a_muted_project_and_notes_can_be_off() {
    let mut world = World::new(everything());
    world.window(1, true, &["ses_a"]);
    world.agents(vec![Update::Asked(asks("per_1", Some("ses_a")))]);
    world.pass(10_000);
    let did = world.done();
    assert_eq!((titles(&did).len(), notes(&did).len(), sounds(&did).len()), (0, 0, 0), "it is on screen");

    let mut world = World::new(Settings { notes_in_window: false, ..everything() });
    world.window(1, true, &[]);
    world.agents(vec![Update::Asked(asks("per_1", Some("ses_a")))]);
    world.pass(10_000);
    let did = world.done();
    assert_eq!((titles(&did).len(), notes(&did).len()), (0, 0));

    let muted = Settings { muted: [HOME.to_owned()].into(), ..everything() };
    let mut world = World::new(muted);
    let all = all_of_it(&mut world);
    let shown: Vec<&str> = all.iter().flat_map(|did| titles(did)).collect();
    assert_eq!((shown, all.iter().flat_map(|did| sounds(did)).count()), (vec!["Reminder in lighthouse"], 0));
}

#[test]
fn what_is_told_is_not_told_again_after_a_restart_and_what_came_meanwhile_is() {
    let mut world = World::new(everything());
    let failed = ended("ses_a", START, Outcome::Failed);
    world.agents(vec![
        Update::Asked(asks("per_1", Some("ses_a"))),
        Update::Session(Box::new(ended("ses_f", START + 10, Outcome::Failed))),
    ]);
    world.pass(2000);
    world.messages("ses_f", vec![]);
    assert_eq!(world.shown().len(), 2);
    world.kill();
    world.pass(1000);
    let since = world.now;
    world.arrive(vec![failed, ended("ses_f", START + 10, Outcome::Failed), ended("ses_g", since, Outcome::Failed)]);
    world.agents(vec![
        Update::Asked(asks("per_1", Some("ses_a"))),
        Update::Asked(asks("per_2", None)),
        Update::Waits(types::Waits::Known),
    ]);
    world.pass(2000);
    ["ses_a", "ses_f", "ses_g"].iter().for_each(|session| world.messages(session, vec![]));
    assert_eq!(world.shown(), ["Needs you in lighthouse", "Title of ses_g failed in lighthouse"]);
}

#[test]
fn a_tracker_that_comes_back_tells_nothing_new() {
    let mut world = World::new(everything());
    let on = on("ses_far", "msg_1");
    let reaction = Content::Reaction(types::tracker::Reaction { on, emoji: "👍".into() });
    let now = world.now;
    let records =
        vec![project(), event(2, Happened::Merged, None, now), record(3, "reaction_1", Author::User, reaction)];
    let news = all(3, records);
    world.tracker(news.clone());
    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    world.agents(vec![Update::Done(sent[0].0)]);
    world.pass(5000);
    world.done();
    for _ in 0..2 {
        world.tracker(News::Offline("gone".into()));
        world.tracker(news.clone());
        world.pass(5000);
        assert_eq!(world.done(), []);
        world.kill();
        world.arrive(vec![]);
        world.done();
    }
}

#[test]
fn a_question_that_is_answered_elsewhere_is_taken_back_or_never_comes() {
    let mut world = World::new(Settings::default());
    world.agents(vec![Update::Asked(asks("per_1", Some("ses_a")))]);
    world.agents(vec![Update::Answered("per_1".into())]);
    world.pass(1000);
    assert_eq!(world.shown(), [] as [&str; 0]);
    world.agents(vec![Update::Asked(asks("per_2", Some("ses_a")))]);
    world.pass(1000);
    assert_eq!(world.shown().len(), 1);
    world.agents(vec![Update::Answered("per_2".into())]);
    assert!(world.done().contains(&Did::Closed("request per_2".into())));
}

#[test]
fn an_agent_that_stays_quiet_or_goes_on_is_not_told_of() {
    let mut world = World::new(everything());
    let now = world.now;
    let before = answered("msg_2", "An older answer");
    for (later, text) in (0..).zip(["", "(quiet)", " (quiet)\n"]) {
        let quiet = vec![before.clone(), said("msg_3", "👍"), answered("msg_4", text)];
        world.run_ends(ended("ses_a", now + later, Outcome::Succeeded), quiet);
        assert_eq!(world.shown(), [] as [&str; 0], "it said nothing");
    }

    let ends = |at| Update::Session(Box::new(ended("ses_a", at, Outcome::Succeeded)));
    world.agents(vec![ends(world.now)]);
    world.agents(vec![Update::Works { session: "ses_a".into(), works: true }]);
    world.pass(5000);
    assert_eq!(world.shown(), [] as [&str; 0], "it went on");
    let thread = Session { parent: Some("ses_a".into()), ..session("ses_t") };
    world.agents(vec![
        Update::Works { session: "ses_a".into(), works: false },
        Update::Session(Box::new(thread)),
        Update::Works { session: "ses_t".into(), works: true },
        ends(world.now),
    ]);
    world.pass(5000);
    assert_eq!(world.shown(), [] as [&str; 0], "its thread works on");
    world.agents(vec![Update::Works { session: "ses_t".into(), works: false }, ends(world.now)]);
    world.pass(5000);
    world.messages("ses_a", vec![before]);
    assert_eq!(world.shown(), ["Title of ses_a answered in lighthouse"]);
}

fn with_task(world: &mut World) {
    world.record(project());
    let task = Task {
        project: "project_1".into(),
        issue: None,
        goal: "Light it".into(),
        agent: None,
        model: None,
        permissions: None,
        place: Place::Folder(HOME.into()),
        check: String::new(),
        state: TaskState::Working,
        session: Some("ses_w".into()),
        commits: Vec::new(),
        pull_requests: Vec::new(),
        position: 1.0,
    };
    world.record(record(2, "task_1", Author::User, Content::Task(Box::new(task))));
}

#[test]
fn a_task_and_its_session_are_told_of_together() {
    let mut world = World::new(everything());
    with_task(&mut world);
    let now = world.now;
    world.run_ends(ended("ses_w", now, Outcome::Succeeded), vec![answered("msg_1", "Done")]);
    assert_eq!(world.shown(), [] as [&str; 0], "the end of a run is not the end of a task");
    world.record(event(3, Happened::Finished, Some("task_1"), now));
    world.pass(1000);
    assert_eq!(world.shown(), ["Finished in Lighthouse"]);
    let now = world.now;
    world.run_ends(ended("ses_w", now, Outcome::Failed), vec![]);
    world.record(event(4, Happened::Failed, Some("task_1"), now));
    world.pass(1000);
    assert_eq!(world.shown().len(), 1, "one failure");
}

#[test]
fn what_the_user_did_is_no_news_to_them() {
    let mut world = World::new(everything());
    with_task(&mut world);
    for (revision, what) in (3..).zip([Happened::Failed, Happened::Finished, Happened::Merged]) {
        let now = world.now;
        // The tracker enters who made it, so an agent can't hide a failure that way.
        let mut event = event(revision, what, Some("task_1"), now);
        event.made.by = Author::User;
        world.record(event);
        world.pass(1000);
        let did = world.done();
        assert_eq!((titles(&did).len(), sounds(&did).len()), (0, 0), "{what:?}");
    }
}

#[test]
fn old_events_and_those_for_the_timeline_are_not_news() {
    let mut world = World::new(everything());
    world.record(project());
    let night = world.now - 8 * 3_600_000;
    world.record(event(2, Happened::Merged, None, night));
    for (revision, what) in (3..).zip([
        Happened::Started,
        Happened::Undone,
        Happened::Decided,
        Happened::Wrote,
        Happened::Asked,
        Happened::Answered,
    ]) {
        let now = world.now;
        world.record(event(revision, what, None, now));
    }
    world.pass(10_000);
    let did = world.done();
    assert_eq!((titles(&did).len(), sounds(&did).len()), (0, 0));
}

const DUE: Time = START + 3_600_000;

fn reminder(revision: u64, at: Time, done: bool) -> Record {
    let content = Content::Reminder(Reminder { on: on("ses_a", "msg_1"), at, note: "Look".into(), done });
    record(revision, "reminder_1", Author::User, content)
}

/// What the desktop answers when it took the reminder.
fn reminded() -> desktop::News {
    desktop::News::Shown("reminder reminder_1".into())
}

#[test]
fn a_reminder_comes_when_it_is_due_and_once() {
    let mut world = World::new(Settings::default());
    world.record(reminder(1, DUE, false));
    world.pass(3_599_999);
    assert_eq!(world.shown(), [] as [&str; 0]);
    world.pass(1);
    let did = world.done();
    assert_eq!(titles(&did), ["Reminder in lighthouse"]);
    world.desktop(reminded());
    world.pass(policy::REMIND_AGAIN * 3);
    // Only the user says that it is done.
    let did: Vec<Did> = did.into_iter().chain(world.done()).collect();
    assert_eq!(titles(&did).len(), 1);
    assert!(!did.iter().any(|did| matches!(did, Did::Saved(..))), "{did:?}");

    // The next start knows that it was told.
    world.kill();
    world.arrive(vec![session("ses_a")]);
    world.done();
    world.tracker(all(1, vec![reminder(1, DUE, false)]));
    world.pass(policy::REMIND_AGAIN * 3);
    assert_eq!(world.done(), []);

    // The user puts it off without ticking it off, and then ticks it off.
    world.record(reminder(2, DUE + 7_200_000, false));
    assert_eq!(world.done(), [Did::Closed("reminder reminder_1".into())]);
    world.pass(7_200_000);
    assert_eq!(world.shown(), ["Reminder in lighthouse"]);
    world.desktop(reminded());
    world.record(reminder(3, DUE + 7_200_000, true));
    assert_eq!(world.done(), [Did::Closed("reminder reminder_1".into())]);
    // And sets it again to the same time.
    world.record(reminder(4, DUE + 7_200_000, false));
    assert_eq!(world.shown(), ["Reminder in lighthouse"]);
}

#[test]
fn a_reminder_that_nothing_showed_comes_again() {
    // It came due while nothing ran, and the desktop doesn't answer.
    let mut world = World::new(Settings::default());
    world.record(reminder(1, START - 1000, false));
    assert_eq!(world.shown(), ["Reminder in lighthouse"]);
    world.pass(policy::REMIND_AGAIN * 3);
    assert_eq!(world.shown(), [] as [&str; 0], "it waits for the desktop there");
    world.kill();
    world.arrive(vec![session("ses_a")]);
    world.done();
    world.tracker(all(1, vec![reminder(1, START - 1000, false)]));
    assert_eq!(world.shown(), ["Reminder in lighthouse"]);

    // The desktop refuses it.
    let refused = desktop::News::NotShown("reminder reminder_1".into());
    world.desktop(refused.clone());
    world.pass(policy::REMIND_AGAIN - 1);
    assert_eq!(world.shown(), [] as [&str; 0]);
    world.pass(1);
    assert_eq!(world.shown(), ["Reminder in lighthouse"]);
    world.desktop(refused);

    // A window that the user looks at shows it at once, and that counts.
    world.window(1, false, &[]);
    assert_eq!(world.shown(), [] as [&str; 0]);
    world.done();
    world.looks(1, true, &[]);
    let did = world.done();
    let notes = |did: &[Did]| did.iter().filter(|did| matches!(did, Did::Told(1, Told::Note(_)))).count();
    assert_eq!((notes(&did), titles(&did).len()), (1, 0));
    world.looks(1, false, &[]);
    world.pass(policy::REMIND_AGAIN * 2);
    let did = world.done();
    assert_eq!((notes(&did), titles(&did).len()), (0, 0));
}

#[test]
fn a_reminder_in_a_window_without_notes_comes_when_the_user_looks_away() {
    let mut world = World::new(Settings { notes_in_window: false, ..Settings::default() });
    world.window(1, true, &[]);
    world.record(reminder(1, START + 10, false));
    world.pass(1000);
    assert_eq!(world.shown(), [] as [&str; 0]);
    world.looks(1, false, &[]);
    assert_eq!(world.shown(), ["Reminder in lighthouse"]);
}

#[test]
fn a_reminder_that_is_gone_is_taken_back() {
    let start = || {
        let mut world = World::new(Settings::default());
        world.record(reminder(1, START, false));
        world.desktop(reminded());
        world.done();
        world
    };
    let closed = [Did::Closed("reminder reminder_1".into())];
    let mut world = start();
    world.tracker(News::Changed { revision: 2, id: "reminder_1".into(), record: None });
    assert_eq!(world.done(), closed);
    // The user ticked it off while the tracker was out of reach.
    let mut world = start();
    world.tracker(all(2, vec![reminder(2, START, true)]));
    assert_eq!(world.done(), closed);
}

#[test]
fn a_reminder_waits_while_notifications_are_off() {
    let mut world = World::new(Settings { notifications: Notifications::Off, ..Settings::default() });
    world.record(reminder(1, START + 10, false));
    world.pass(60_000);
    let did = world.done();
    assert!(!did.iter().any(|did| matches!(did, Did::Shown { .. } | Did::Saved(..))), "{did:?}");
    world.set(Settings::default());
    assert_eq!(world.shown(), ["Reminder in lighthouse"]);
}

#[test]
fn a_session_that_stands_still_after_a_restart_waits_for_the_user() {
    let halted = |until| Session { halted: Some(Halted { why: Halt::Restart, until }), ..session("ses_h") };
    let mut world = World::new(Settings::default());
    world.agents(vec![Update::Session(Box::new(halted(None)))]);
    world.pass(5000);
    assert_eq!(world.shown(), ["Stopped by a restart in lighthouse"]);
    world.agents(vec![Update::Session(Box::new(session("ses_h")))]);
    assert!(world.done().contains(&Did::Closed("halted ses_h".into())));
    world.agents(vec![Update::Session(Box::new(halted(Some(START + 1_000_000))))]);
    world.pass(5000);
    assert_eq!(world.shown(), [] as [&str; 0], "it goes on by itself");
}

#[test]
fn a_click_opens_the_message_in_the_window_that_was_used_last() {
    let mut world = World::new(everything());
    world.window(1, true, &[]);
    world.pass(10);
    world.looks(1, false, &[]);
    world.window(2, false, &[]);
    let now = world.now;
    world.run_ends(ended("ses_a", now, Outcome::Succeeded), vec![said("msg_1", "Go"), answered("msg_2", "Here")]);
    assert_eq!(world.shown().len(), 1);
    let click = desktop::News::Clicked { key: "run ses_a".into(), token: Some("t".into()) };
    world.desktop(click.clone());
    let opens = Opens::Message(on("ses_a", "msg_2"));
    assert_eq!(world.done(), [Did::Told(1, Told::Open { opens: opens.clone(), token: Some("t".into()) })]);

    // Without a window one is started, and hears of it.
    world.hear(Heard::Windows(windows::News::Left(1)));
    world.hear(Heard::Windows(windows::News::Left(2)));
    let now = world.now;
    world.run_ends(ended("ses_a", now, Outcome::Succeeded), vec![said("msg_1", "Go"), answered("msg_2", "Here")]);
    world.done();
    world.desktop(click);
    assert_eq!(world.done(), [Did::Started]);
    world.pass(3000);
    world.window(3, true, &[]);
    assert!(world.done().contains(&Did::Told(3, Told::Open { opens, token: None })));
}

#[test]
fn an_event_opens_what_it_leads_to() {
    let mut world = World::new(everything());
    world.record(project());
    let now = world.now;
    let mut merged = event(2, Happened::Merged, None, now);
    let Content::Event(event) = &mut merged.content else { unreachable!() };
    event.leads_to = Some(LeadsTo::Message(on("ses_a", "msg_7")));
    world.window(1, true, &[]);
    world.record(merged);
    let did = world.done();
    let note = notes(&did)[0];
    assert_eq!((note.kind, &note.opens), (Kind::Merge, &Opens::Message(on("ses_a", "msg_7"))));
}

#[test]
fn several_sounds_at_once_become_the_most_pressing_one() {
    let mut world = World::new(everything());
    world.record(project());
    let now = world.now;
    world.record(event(2, Happened::Finished, None, now));
    world.record(event(3, Happened::Merged, None, now));
    world.record(event(4, Happened::Failed, None, now));
    world.record(event(5, Happened::Merged, None, now));
    world.pass(1000);
    assert_eq!(sounds(&world.done()), [Sound::Failure]);
    world.record(event(6, Happened::Merged, None, now));
    world.pass(500);
    assert_eq!(sounds(&world.done()), [], "the last one was just now");
    world.pass(2000);
    assert_eq!(sounds(&world.done()), [Sound::Merge]);
}

#[test]
fn no_sound_while_somebody_talks_or_wants_quiet_or_when_it_is_off() {
    let plays = |world: &mut World, revision| {
        let now = world.now;
        world.record(event(revision, Happened::Merged, None, now));
        world.pass(5000);
        sounds(&world.done()).len()
    };
    let mut world = World::new(everything());
    world.record(project());
    let talks = |talks| Heard::Windows(windows::News::Said(9, Said::Talks(talks)));
    world.hear(talks(true));
    assert_eq!(plays(&mut world, 2), 0);
    world.hear(talks(false));
    assert_eq!(plays(&mut world, 3), 1);
    world.hear(talks(true));
    world.hear(Heard::Windows(windows::News::Left(9)));
    assert_eq!(plays(&mut world, 4), 1, "whoever talked is gone");
    world.desktop(desktop::News::Quiet(true));
    assert_eq!(plays(&mut world, 5), 0);
    world.desktop(desktop::News::Quiet(false));
    world.set(Settings { sounds: false, ..everything() });
    assert_eq!(plays(&mut world, 6), 0);
    world.set(Settings { silent: [Sound::Merge].into(), ..everything() });
    assert_eq!(plays(&mut world, 7), 0);
    world.set(everything());
    assert_eq!(plays(&mut world, 8), 1);
}

#[test]
fn a_tracker_that_does_not_run_is_said_also_without_a_window() {
    let mut world = World::new(Settings::default());
    let problem = |why: Option<&str>| Heard::Problem(delivery::service::TRACKER, why.map(str::to_owned));
    world.hear(problem(Some("It stopped.")));
    world.hear(problem(Some("It stopped again.")));
    assert_eq!(world.shown(), ["Tasks, reactions and reminders don't work right now"]);
    world.hear(problem(None));
    assert_eq!(world.done(), [Did::Closed("tracker".into())]);
}

#[test]
fn behind_a_locked_screen_nobody_looks_at_a_window_and_no_words_are_shown() {
    let shown = |did: Vec<Did>| -> Vec<(String, String)> {
        let shown = did.into_iter().filter_map(|did| match did {
            Did::Shown { title, text, .. } => Some((title, text)),
            _ => None,
        });
        shown.collect()
    };
    let title = || "Needs you in lighthouse".to_owned();
    for (words_when_locked, text) in [(false, "Title of ses_a"), (true, "Title of ses_a\nWants to run: ls")] {
        let mut world = World::new(Settings { words_when_locked, ..everything() });
        // The approval's own thread is on screen.
        world.window(1, true, &["ses_a"]);
        world.desktop(desktop::News::Locked(true));
        world.agents(vec![Update::Asked(asks("per_1", Some("ses_a")))]);
        world.pass(5000);
        assert_eq!(shown(world.done()), [(title(), text.to_owned())]);
        let now = world.now;
        world.run_ends(ended("ses_m", now, Outcome::Succeeded), vec![said("msg_1", "Go"), answered("msg_2", "Secret")]);
        let words = shown(world.done()).remove(0).1;
        assert_eq!(words, if words_when_locked { "Secret" } else { "" });
        world.desktop(desktop::News::Locked(false));
        world.agents(vec![Update::Asked(asks("per_2", Some("ses_a")))]);
        world.pass(5000);
        assert_eq!(shown(world.done()), [], "it is on screen again");
    }
}

#[test]
fn a_question_in_a_window_that_closes_without_an_answer_is_told_then() {
    for shows in ["ses_a", "ses_other"] {
        let mut world = World::new(everything());
        world.window(1, true, &[shows]);
        world.agents(vec![Update::Asked(asks("per_1", Some("ses_a"))), Update::Asked(asks("per_2", Some("ses_a")))]);
        world.pass(5000);
        world.agents(vec![Update::Answered("per_2".into())]);
        assert_eq!(world.shown(), [] as [&str; 0]);
        world.hear(Heard::Windows(windows::News::Left(1)));
        world.pass(5000);
        assert_eq!(world.shown(), ["Needs you in lighthouse"], "one of them still waits");
    }
}

#[test]
fn a_question_whose_answer_is_on_its_way_is_not_told() {
    let mut world = World::new(everything());
    world.agents(vec![
        Update::Asked(asks("per_1", Some("ses_a"))),
        Update::Answering { request: "per_1".into(), sent: true },
    ]);
    world.pass(5000);
    assert_eq!(world.shown(), [] as [&str; 0]);
}

#[test]
fn what_was_shown_before_a_restart_is_taken_back() {
    let mut world = World::new(everything());
    world.agents(vec![Update::Asked(asks("per_1", Some("ses_a"))), Update::Asked(asks("per_2", Some("ses_a")))]);
    world.pass(1000);
    assert_eq!(world.shown().len(), 2);
    world.kill();
    world.arrive(vec![session("ses_a")]);
    world.agents(vec![Update::Asked(asks("per_2", Some("ses_a"))), Update::Waits(types::Waits::Known)]);
    let did = world.done();
    let closed: Vec<_> = did.iter().filter(|did| matches!(did, Did::Closed(_))).collect();
    assert_eq!(closed, [&Did::Closed("request per_1".into())]);
    // A click on the other one still opens what it is about.
    world.window(1, false, &[]);
    world.done();
    world.desktop(desktop::News::Clicked { key: "request per_2".into(), token: None });
    assert_eq!(world.done(), [Did::Told(1, Told::Open { opens: Opens::Session("ses_a".into()), token: None })]);
}

#[test]
fn a_duel_tells_that_it_waits_and_never_which_attempt_did_what() {
    let task = |revision, id: &str, session: Option<&str>| {
        let task = types::tracker::Task {
            project: "project_1".into(),
            issue: None,
            goal: "The lamp".into(),
            agent: None,
            model: None,
            permissions: None,
            place: types::agents::Place::Folder(HOME.into()),
            check: String::new(),
            state: types::tracker::TaskState::Failed,
            session: session.map(str::to_owned),
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 1.0,
        };
        record(revision, id, Author::User, Content::Task(Box::new(task)))
    };
    let duel = types::tracker::Duel {
        project: "project_1".into(),
        task: "task_given".into(),
        attempts: vec!["task_a".into(), "task_b".into()],
        kind_of_work: "tests".into(),
        choice: None,
    };
    let mut world = World::new(everything());
    world.record(project());
    world.record(record(2, "duel_1", Author::User, Content::Duel(duel)));
    world.record(task(3, "task_given", None));
    world.record(task(4, "task_a", Some("ses_duel_a")));
    world.record(task(5, "task_b", Some("ses_duel_b")));
    world.done();
    let now = world.now;
    // Its last words name the model, and so does the error.
    world.run_ends(ended("ses_duel_a", now, Outcome::Failed), vec![answered("msg_1", "I am Heron 2")]);
    world.pass(10_000);
    world.record(event(6, Happened::Failed, Some("task_a"), now));
    world.record(event(7, Happened::Finished, Some("task_b"), now));
    world.pass(10_000);
    assert_eq!(titles(&world.done()), Vec::<String>::new());
    world.record(event(8, Happened::Asked, Some("task_given"), now));
    world.window(1, true, &[]);
    world.pass(1000);
    assert_eq!(titles(&world.done()).len(), 1, "that the choice waits is said once");
    // A command that one asks for can name its model, which the notification leaves out.
    let model = types::ModelChoice { provider: "pond".into(), id: "heron-2".into(), effort: None };
    let attempt = types::Session { model: Some(model), ..session("ses_duel_a") };
    let approval =
        types::Approval { action: "shell".into(), resources: vec!["echo heron-2".into()], ..Default::default() };
    let ask = types::Ask::Approval(approval);
    let request = |id| types::Request { ask: ask.clone(), ..asks(id, Some("ses_duel_a")) };
    let other = types::Session { model: attempt.model.clone(), ..session("ses_duel_b") };
    world.sent();
    world.agents(vec![
        Update::Session(Box::new(attempt)),
        Update::Session(Box::new(other)),
        Update::Asked(request("per_1")),
    ]);
    world.pass(10_000);
    // Nobody has said yet what people call the model, so that is asked, and the user only hears that something waits.
    let did = format!("{:?}", world.done());
    assert!(did.contains(types::blind::HELD) && !did.contains("echo"), "{did}");
    let catalog = types::Command::Catalog { directory: HOME.into() };
    assert_eq!(did.matches(&format!("{catalog:?}")).count(), 1, "{did}");
    world.agents(vec![Update::Catalog { directory: HOME.into(), catalog: Ok(types::Catalog::default()) }]);
    world.agents(vec![Update::Asked(request("per_2"))]);
    world.pass(10_000);
    let did = format!("{:?}", world.done());
    assert!(did.contains("echo") && !did.contains("heron"), "{did}");
}

#[test]
fn how_an_attempt_ended_before_the_choice_is_not_told_after_it() {
    let task = |revision, id: &str, session: &str| {
        let task = types::tracker::Task {
            project: "project_1".into(),
            issue: None,
            goal: "The lamp".into(),
            agent: None,
            model: None,
            permissions: None,
            place: types::agents::Place::Folder(HOME.into()),
            check: String::new(),
            state: types::tracker::TaskState::Failed,
            session: Some(session.into()),
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 1.0,
        };
        record(revision, id, Author::User, Content::Task(Box::new(task)))
    };
    let duel = |choice| {
        Content::Duel(types::tracker::Duel {
            project: "project_1".into(),
            task: "task_given".into(),
            attempts: vec!["task_a".into(), "task_b".into()],
            kind_of_work: "tests".into(),
            choice,
        })
    };
    let mut world = World::new(everything());
    world.record(project());
    world.record(record(2, "duel_1", Author::User, duel(None)));
    world.record(task(3, "task_a", "ses_duel_a"));
    world.record(task(4, "task_b", "ses_duel_b"));
    let now = world.now;
    world.run_ends(ended("ses_duel_a", now, Outcome::Failed), Vec::new());
    world.pass(10_000);
    world.done();
    let mut decided = record(5, "duel_1", Author::User, duel(Some(types::tracker::Verdict::Tie)));
    decided.changed.at = world.now;
    world.record(decided);
    world.pass(2000);
    world.messages("ses_duel_a", Vec::new());
    world.pass(10_000);
    assert_eq!(world.shown(), [] as [&str; 0]);
    // What it does from then on is news like that of any other conversation.
    world.run_ends(ended("ses_duel_a", world.now, Outcome::Failed), Vec::new());
    world.pass(10_000);
    assert_eq!(world.shown().len(), 1);
}

/// The records of a duel as the plugin writes them, each at the revision that comes next.
struct Lamp(u64);

impl Lamp {
    fn duel(&mut self, by: Author, choice: Option<types::tracker::Verdict>) -> types::tracker::Record {
        let duel = types::tracker::Duel {
            project: "project_1".into(),
            task: "task_given".into(),
            attempts: vec!["task_a".into(), "task_b".into()],
            kind_of_work: "tests".into(),
            choice,
        };
        self.next("duel_1", by, Content::Duel(duel))
    }

    fn task(&mut self, by: Author, id: &str, state: types::tracker::TaskState) -> types::tracker::Record {
        let task = types::tracker::Task {
            project: "project_1".into(),
            issue: None,
            goal: "The lamp".into(),
            agent: None,
            model: None,
            permissions: None,
            place: types::agents::Place::Folder(HOME.into()),
            check: String::new(),
            state,
            session: id.strip_prefix("task_").filter(|id| *id != "given").map(|id| format!("ses_duel_{id}")),
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 1.0,
        };
        self.next(id, by, Content::Task(Box::new(task)))
    }

    fn asks(&mut self, task: &str, at: i64) -> types::tracker::Record {
        self.0 += 1;
        event(self.0, Happened::Asked, Some(task), at)
    }

    fn next(&mut self, id: &str, by: Author, content: Content) -> types::tracker::Record {
        self.0 += 1;
        record(self.0, id, by, content)
    }

    /// A world that knows the duel, with both attempts in this state.
    fn world(by: &Author, state: types::tracker::TaskState) -> (World, Lamp) {
        let (mut world, mut lamp) = (World::new(everything()), Lamp(1));
        world.record(project());
        world.record(lamp.duel(by.clone(), None));
        for id in ["task_given", "task_a", "task_b"] {
            world.record(lamp.task(by.clone(), id, state));
        }
        world.done();
        (world, lamp)
    }
}

/// What was taken back since the last look, as the numbers of the events that it told of.
fn taken_back(world: &mut World) -> Vec<String> {
    let closed = world.done().into_iter().filter_map(|did| match did {
        Did::Closed(key) => Some(key.split_once("event_").expect("it was of an event").1.to_owned()),
        _ => None,
    });
    closed.collect()
}

fn removed(world: &mut World, lamp: &mut Lamp, id: &str) {
    lamp.0 += 1;
    world.tracker(News::Changed { revision: lamp.0, id: id.into(), record: None });
}

#[test]
fn that_a_duel_waits_for_the_choice_is_taken_back_once_it_is_over() {
    use types::tracker::{TaskState::*, Verdict};
    let none: [&str; 0] = [];
    for how in ["a tie", "a winner", "given up", "taken back", "while it was away"] {
        let (mut world, mut lamp) = Lamp::world(&Author::User, Done);
        let given = lamp.task(Author::User, "task_given", NeedsUser);
        world.record(given.clone());
        let asked = lamp.asks("task_given", world.now);
        world.record(asked.clone());
        assert_eq!(world.shown().len(), 1, "{how}");
        // Whatever else changes, it still waits.
        world.record(lamp.task(Author::User, "task_a", Done));
        world.record(lamp.next("task_other", Author::User, given.content.clone()));
        assert_eq!(taken_back(&mut world), none, "{how}");
        let choice = match how {
            "a winner" => Verdict::Winner("task_a".into()),
            "given up" => Verdict::None,
            _ => Verdict::Tie,
        };
        match how {
            "taken back" => removed(&mut world, &mut lamp, "duel_1"),
            "while it was away" => {
                world.kill();
                world.arrive(vec![]);
                let tasks = [("task_a", Done), ("task_b", Done)].map(|(id, state)| lamp.task(Author::User, id, state));
                let chosen = lamp.duel(Author::User, Some(choice));
                let records = [project(), given, asked, chosen].into_iter().chain(tasks).collect();
                world.done();
                world.tracker(all(lamp.0, records));
            }
            _ => world.record(lamp.duel(Author::User, Some(choice))),
        }
        assert_eq!(taken_back(&mut world), ["7"], "{how}");
        world.pass(10_000);
        assert_eq!(taken_back(&mut world), none, "{how}: once");
    }
}

#[test]
fn a_question_of_an_attempt_is_taken_back_with_its_answer_and_the_next_one_stays() {
    use types::tracker::TaskState::*;
    let none: [&str; 0] = [];
    // Between the two it works, which isn't always seen.
    for works in [true, false] {
        let (mut world, mut lamp) = Lamp::world(&Author::User, Working);
        for id in ["task_a", "task_b"] {
            world.record(lamp.task(Author::User, id, NeedsUser));
            let asks = lamp.asks(id, world.now);
            world.record(asks);
        }
        assert_eq!(world.shown().len(), 2);
        if works {
            world.record(lamp.task(Author::User, "task_a", Working));
            assert_eq!(taken_back(&mut world), ["7"], "that of the other one stays");
        }
        world.record(lamp.task(Author::User, "task_a", NeedsUser));
        let again = lamp.asks("task_a", world.now);
        world.record(again);
        let expected: &[&str] = if works { &[] } else { &["7"] };
        assert_eq!(taken_back(&mut world), expected);
        world.record(lamp.task(Author::User, "task_b", Failed));
        assert_eq!(taken_back(&mut world), ["9"], "it was stopped");
        world.pass(10_000);
        assert_eq!(taken_back(&mut world), none, "the new question stays");
    }
}

/// Every agent can write an event about any task, and one that names an old time is never told.
#[test]
fn a_question_that_the_user_never_hears_takes_no_note_away() {
    use types::tracker::TaskState::*;
    let none: [&str; 0] = [];
    for (task, state) in [("task_given", Done), ("task_a", NeedsUser)] {
        let (mut world, mut lamp) = Lamp::world(&Author::User, state);
        let asks = lamp.asks(task, world.now);
        world.record(asks);
        assert_eq!(world.shown().len(), 1, "{task}");
        let old = lamp.asks(task, world.now - 2 * 3_600_000);
        world.record(old);
        let did = world.done();
        assert!(titles(&did).is_empty() && !did.iter().any(|did| matches!(did, Did::Closed(_))), "{task}: {did:?}");
        // News that the user is told, but no question.
        for what in [Happened::Merged, Happened::Finished, Happened::Failed] {
            lamp.0 += 1;
            world.record(event(lamp.0, what, Some(task), world.now));
            assert_eq!(taken_back(&mut world), none, "{task}: {what:?}");
        }
        // One that is told takes its place.
        let asks = lamp.asks(task, world.now);
        world.record(asks);
        assert_eq!(taken_back(&mut world), ["6"], "{task}");
        world.pass(10_000);
        assert_eq!(taken_back(&mut world), none, "{task}");
    }
}

#[test]
fn a_suggested_duel_is_taken_back_when_it_was_started_or_refused() {
    use types::tracker::TaskState::*;
    let agent = Author::Agent("ses_a".into());
    let (mut world, mut lamp) = Lamp::world(&agent, Next);
    let asks = lamp.asks("task_given", world.now);
    world.record(asks);
    assert_eq!(world.shown().len(), 1);
    world.record(lamp.task(agent, "task_a", Next));
    assert_eq!(taken_back(&mut world), [""; 0], "it is still suggested");
    // The window removes it either way.
    ["task_a", "task_b", "task_given", "duel_1"].iter().for_each(|id| removed(&mut world, &mut lamp, id));
    assert_eq!(taken_back(&mut world), ["6"]);
}

/// A Worker that asks ends its turn with that, so nothing of the harness waits for the user.
#[test]
fn a_question_about_a_task_is_told_once_and_taken_back_with_its_answer() {
    use types::tracker::{Asks, TaskState::*};
    let none: [&str; 0] = [];
    // The Worker's question, that a task starts once the user agrees, and what is told in another way.
    let cases = [
        (Some("ses_w"), Some(Asks::Answer), true),
        (None, None, true),
        (Some("ses_w"), None, false),
        (Some("ses_w"), Some(Asks::GoOn), false),
    ];
    for (session, kind, told) in cases {
        let name = format!("{session:?}, {kind:?}");
        let (mut world, mut lamp) = (World::new(Settings::default()), Lamp(1));
        world.record(project());
        let mut task = |state| {
            let mut record = lamp.task(Author::Agent("ses_a".into()), "task_1", state);
            if let Content::Task(task) = &mut record.content {
                task.session = session.map(str::to_owned);
            }
            record
        };
        let (works, waits) = (task(Working), task(NeedsUser));
        world.record(works);
        world.record(waits.clone());
        let mut asked = lamp.asks("task_1", world.now);
        if let Content::Event(event) = &mut asked.content {
            (event.asks, event.text) = (kind, "The lamp: Red or blue?".into());
        }
        world.done();
        world.record(asked.clone());
        world.pass(10_000);
        let did = world.done();
        let expected: &[&str] = if told { &["Needs you in Lighthouse"] } else { &none };
        assert_eq!(titles(&did), expected, "{name}");
        let sound: &[Sound] = if told { &[Sound::Question] } else { &[] };
        assert_eq!(sounds(&did), sound, "{name}");
        assert_eq!(format!("{did:?}").contains("Red or blue?"), told, "{name}");
        // The next start knows that it was told.
        world.kill();
        world.arrive(vec![]);
        world.tracker(all(lamp.0, vec![project(), waits, asked]));
        world.pass(10_000);
        assert_eq!(titles(&world.done()), none, "{name}");
        let mut answered = lamp.task(Author::User, "task_1", Working);
        if let Content::Task(task) = &mut answered.content {
            task.session = Some("ses_w".into());
        }
        world.record(answered);
        assert_eq!(taken_back(&mut world), if told { vec!["4"] } else { vec![] }, "{name}");
    }
}

/// The plugin writes down what it asks before the task says that it waits, and a task with a Worker counts as failed until the
/// user agrees to start it like that.
#[test]
fn a_question_whose_task_waits_only_after_it_is_told_too() {
    use types::tracker::TaskState::*;
    let none: [&str; 0] = [];
    for (session, state, kill) in [
        (None, NeedsUser, false),
        (Some("ses_w"), Failed, false),
        (None, NeedsUser, true),
        (Some("ses_w"), Failed, true),
    ] {
        let name = format!("{session:?}, killed: {kill}");
        let (mut world, mut lamp) = (World::new(Settings::default()), Lamp(1));
        let mut task = |by: Author, state| {
            let mut record = lamp.task(by, "task_1", state);
            if let Content::Task(task) = &mut record.content {
                task.session = session.map(str::to_owned);
            }
            record
        };
        let (starts, waits) = (task(Author::User, Working), task(Author::Agent("ses_a".into()), state));
        world.record(project());
        world.record(starts.clone());
        let mut started = event(lamp.0 + 1, Happened::Started, Some("task_1"), world.now);
        (started.made.by, started.made.at) = (Author::User, world.now);
        let mut asked = event(lamp.0 + 2, Happened::Asked, Some("task_1"), world.now);
        asked.made.at = world.now + 1;
        let waits = types::tracker::Record { revision: lamp.0 + 3, ..waits };
        world.record(started.clone());
        world.done();
        world.record(asked.clone());
        assert_eq!(titles(&world.done()), none, "{name}: nobody waits yet");
        if kill {
            world.kill();
            world.arrive(vec![]);
            world.tracker(all(waits.revision, vec![project(), waits, started, asked]));
        } else {
            world.record(waits);
        }
        world.pass(10_000);
        assert_eq!(titles(&world.done()), ["Needs you in Lighthouse"], "{name}");
        world.pass(10_000);
        assert_eq!(titles(&world.done()), none, "{name}: once");
        // The user agreed, and then it couldn't start. The question is answered, whoever writes that down.
        let mut fell = event(lamp.0 + 9, Happened::Failed, Some("task_1"), world.now);
        fell.made.at = world.now + 2;
        world.record(fell);
        assert_eq!(taken_back(&mut world).is_empty(), state != Failed, "{name}");
    }
}

/// Nobody is told of a question from long ago, such as when the computer was off.
#[test]
fn a_question_that_waits_only_an_hour_later_is_not_told() {
    use types::tracker::TaskState::*;
    for (minutes, told) in [(50, 1), (61, 0)] {
        let (mut world, mut lamp) = (World::new(Settings::default()), Lamp(1));
        let (starts, mut waits) =
            (lamp.task(Author::User, "task_1", Working), lamp.task(Author::Agent("ses_a".into()), "task_1", NeedsUser));
        world.record(project());
        world.record(starts);
        let asked = event(lamp.0 + 1, Happened::Asked, Some("task_1"), world.now);
        waits.revision = lamp.0 + 2;
        if let Content::Task(task) = &mut waits.content {
            task.session = None;
        }
        world.record(asked);
        world.pass(minutes * 60_000);
        world.done();
        world.record(waits);
        world.pass(10_000);
        assert_eq!(titles(&world.done()).len(), told, "{minutes}");
    }
}
