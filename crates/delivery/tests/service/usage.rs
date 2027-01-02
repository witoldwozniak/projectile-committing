//! Limits and banked resets.

use std::collections::HashSet;

use delivery::desktop::News as Desk;
use delivery::policy;
use delivery::service::Heard;
use delivery::windows::{Looked, News, Said, Told, Who};
use types::{
    BankedReset, Command, Halt, Halted, Limit, Notifications, Plan, Refusal, Session, Settings, Sound, Ticket, Update,
    UsedUp,
};

use crate::world::{Did, START, World, session};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

fn plan(percent: f64, used_up: bool, resets: Option<Vec<BankedReset>>) -> Update {
    let limit = Limit { name: "Week".into(), percent: Some(percent), used_up, ..Limit::default() };
    Update::Limits(vec![Plan { provider: "standin".into(), name: "Stand-in Max".into(), limits: vec![limit], resets }])
}

fn texts(world: &mut World) -> Vec<(String, String)> {
    let shown = world.done().into_iter().filter_map(|did| match did {
        Did::Shown { title, text, .. } => Some((title, text)),
        _ => None,
    });
    shown.collect()
}

#[test]
fn a_limit_that_is_nearly_used_up_is_said_once_until_it_has_room_again() {
    let mut world = World::new(Settings::default());
    for percent in [50.0, 89.9] {
        world.agents(vec![plan(percent, false, None)]);
        assert_eq!(texts(&mut world), []);
    }
    world.agents(vec![plan(90.0, false, None)]);
    let title = "Stand-in Max: the limit \"Week\" is nearly used up".to_owned();
    assert_eq!(texts(&mut world), [(title, "90% is used.".into())]);
    world.agents(vec![plan(95.0, false, None)]);
    world.kill();
    world.arrive(vec![]);
    world.agents(vec![plan(97.0, false, None), plan(100.0, true, None)]);
    assert_eq!(texts(&mut world), []);
    world.agents(vec![plan(2.0, false, None)]);
    world.agents(vec![plan(91.0, false, None)]);
    assert_eq!(texts(&mut world).len(), 1);
}

fn stopped(id: &str) -> Session {
    let used_up = UsedUp { provider: "standin".into(), limit: Some("Week".into()), renews: None };
    Session { halted: Some(Halted { why: Halt::UsedUp(used_up), until: None }), ..session(id) }
}

#[test]
fn a_limit_that_is_used_up_asks_once_for_all_threads() {
    let mut world = World::new(Settings::default());
    let reset = BankedReset { until: START + 60 * DAY };
    world.agents(vec![plan(100.0, true, Some(vec![reset]))]);
    assert_eq!(texts(&mut world), []);
    let all = ["ses_a", "ses_b", "ses_c"].map(|id| Update::Session(Box::new(stopped(id))));
    world.agents(all.to_vec());
    let did = world.done();
    let shown: Vec<&Did> = did.iter().filter(|did| matches!(did, Did::Shown { .. })).collect();
    let [Did::Shown { title, text, .. }] = &shown[..] else { panic!("{did:?}") };
    assert_eq!(title, "Stand-in Max: the limit \"Week\" is used up");
    assert_eq!(text, "3 threads stopped. Say how to continue. You have a saved reset for it.");
    world.pass(1000);
    assert!(world.done().contains(&Did::Played(Sound::Question)));
    world.agents(vec![Update::Session(Box::new(stopped("ses_d")))]);
    world.pass(HOUR);
    assert_eq!(texts(&mut world), []);
    world.kill();
    world.arrive(["ses_a", "ses_b"].map(stopped).to_vec());
    world.pass(HOUR);
    assert_eq!(texts(&mut world), [], "also after a restart");
    let goes_on = ["ses_a", "ses_b"].map(|id| Update::Session(Box::new(session(id))));
    world.agents(goes_on.to_vec());
    world.agents(vec![Update::Session(Box::new(stopped("ses_a")))]);
    assert_eq!(texts(&mut world).len(), 1, "it is another time");
}

#[test]
fn a_banked_reset_is_announced_a_week_and_a_day_before_it_ends_and_never_used() {
    let resets = vec![BankedReset { until: START + 10 * DAY }];
    let mut world = World::silent(Settings::default());
    let (mut said, mut sent) = (Vec::new(), Vec::new());
    for day in 0..12 {
        // The harness tells of its plans again after each start.
        world.arrive(vec![]);
        world.agents(vec![plan(10.0, false, Some(resets.clone()))]);
        for wait in [DAY - 1, 1] {
            let mut done = world.done();
            world.pass(wait);
            done.extend(world.done());
            let day = if wait == 1 { day + 1 } else { day };
            for did in done {
                match did {
                    Did::Shown { title, text, .. } => said.push((day, title, text)),
                    Did::Sent(_, command) => sent.push(command),
                    _ => {}
                }
            }
        }
        world.kill();
    }
    let title = "Stand-in Max: a saved reset ends soon".to_owned();
    let text = |left: &str| format!("{left} left to use it. The app never uses one by itself.");
    assert_eq!(said, [(3, title.clone(), text("7 days")), (9, title, text("24 hours"))]);
    let harmless =
        |command: &Command| matches!(command, Command::Limits | Command::Versions | Command::GoOnAfterRestart(true));
    assert!(sent.iter().all(harmless), "{sent:?}");
}

/// Lets the days pass while a provider tells `resets`, and returns on which of them something was said. The program is killed
/// every day.
fn days(settings: Settings, resets: &[BankedReset], days: i64) -> Vec<(i64, String)> {
    let mut world = World::silent(settings);
    let mut said = Vec::new();
    for day in 0..days {
        world.arrive(vec![]);
        world.agents(vec![plan(10.0, false, Some(resets.to_vec()))]);
        for hour in 1..=24 {
            said.extend(
                texts(&mut world).into_iter().map(|(title, text)| (day + hour / 24, format!("{title}. {text}"))),
            );
            world.pass(HOUR);
        }
        said.extend(texts(&mut world).into_iter().map(|(title, text)| (day + 1, format!("{title}. {text}"))));
        world.kill();
    }
    said
}

#[test]
fn only_what_is_left_to_say_of_a_banked_reset_is_said() {
    let reset = |after: i64| BankedReset { until: START + after };
    // Half a day before its end the week is long over.
    let said = days(Settings::default(), &[reset(12 * HOUR)], 2);
    let words = "Stand-in Max: a saved reset ends soon. ";
    assert!(said.len() == 1 && said[0].1.starts_with(words) && said[0].1.contains("hours left"), "{said:?}");

    // Two at once are one announcement each time, and one that ends on another day is its own.
    let all = [reset(8 * DAY), reset(8 * DAY), reset(20 * DAY)];
    let said = days(Settings::default(), &all, 21);
    assert_eq!(said.iter().map(|(day, _)| *day).collect::<Vec<_>>(), [1, 7, 13, 19]);
    assert!(said[0].1.starts_with("Stand-in Max: 2 saved resets end soon. 7 days left"), "{said:?}");

    let off = Settings { notifications: Notifications::Off, ..Settings::default() };
    assert_eq!(days(off, &all, 21), []);
}

/// Who asks for the limits, such as the plugin of the Coordinator.
const ASKS: Who = 7;

fn want(world: &mut World, who: Who) {
    world.hear(Heard::Windows(News::Came(who)));
    world.hear(Heard::Windows(News::Said(who, Said::Limits)));
}

/// How often the harness was asked for the limits since the last call, with what the last time, and who was told what.
fn looked(world: &mut World) -> (Vec<Ticket>, Vec<(Who, Looked)>) {
    let (mut asked, mut told) = (Vec::new(), Vec::new());
    for did in world.done() {
        match did {
            Did::Sent(ticket, Command::Limits) => asked.push(ticket),
            Did::Told(who, Told::Looked(looked)) => told.push((who, looked)),
            _ => {}
        }
    }
    (asked, told)
}

fn refused(ticket: Ticket, why: &str) -> Update {
    Update::Refused { ticket, why: Refusal::Failed(why.into()) }
}

/// The harness and its first look at the limits, which everybody causes by being there.
fn world() -> (World, Ticket) {
    let mut world = World::silent(Settings::default());
    world.arrive(vec![]);
    let (asked, _) = looked(&mut world);
    let [ticket] = asked[..] else { panic!("{asked:?}") };
    (world, ticket)
}

#[test]
fn who_wants_the_limits_gets_what_was_read_last_and_how_old_it_is() {
    let (mut world, first) = world();
    // Both come while the harness is still at it, and nobody is told half of it.
    want(&mut world, ASKS);
    want(&mut world, ASKS + 1);
    assert_eq!(looked(&mut world), (vec![], vec![]), "it was asked already");
    world.agents(vec![plan(41.5, false, None)]);
    assert_eq!(looked(&mut world), (vec![], vec![]), "why some are missing may follow");
    world.agents(vec![refused(first, "claude didn't answer in time.")]);
    let Update::Limits(plans) = plan(41.5, false, None) else { unreachable!() };
    let missing = Some("claude didn't answer in time.".to_owned());
    let (asked, told) = looked(&mut world);
    assert!(asked.is_empty());
    assert_eq!(told.iter().map(|(who, _)| *who).collect::<HashSet<_>>(), HashSet::from([ASKS, ASKS + 1]));
    let all = Looked { plans: Some(plans), age: Some(0), missing, refused: None };
    assert!(told.iter().all(|(_, looked)| *looked == all), "{told:?}");

    world.pass(policy::LIMITS_KEPT - 1);
    want(&mut world, ASKS);
    let kept = Looked { age: Some(policy::LIMITS_KEPT - 1), ..all };
    assert_eq!(looked(&mut world), (vec![], vec![(ASKS, kept)]), "the programs aren't asked again so soon");
}

#[test]
fn limits_that_are_old_are_read_again_and_stay_old_when_that_fails() {
    let (mut world, _) = world();
    world.agents(vec![plan(41.5, false, None)]);
    // Nothing looks for them by itself then.
    world.desktop(Desk::Locked(true));
    world.pass(2 * HOUR);
    looked(&mut world);
    want(&mut world, ASKS);
    want(&mut world, ASKS + 1);
    let (asked, told) = looked(&mut world);
    assert!(told.is_empty() && asked.len() == 1, "one look for both: {asked:?} {told:?}");
    world.pass(1000);
    world.agents(vec![refused(asked[0], "The agents aren't there yet.")]);
    let (_, told) = looked(&mut world);
    assert_eq!(told.len(), 2);
    let (_, old) = &told[0];
    assert_eq!((old.age, old.missing.as_deref()), (Some(2 * HOUR + 1000), None));
    assert_eq!(old.refused.as_deref(), Some("The agents aren't there yet."));

    want(&mut world, ASKS);
    let (asked, told) = looked(&mut world);
    assert!(asked.is_empty() && told.len() == 1, "a failure is kept as long");
    world.pass(policy::LIMITS_KEPT);
    want(&mut world, ASKS);
    assert_eq!(looked(&mut world).0.len(), 1);
    world.agents(vec![plan(50.0, false, None)]);
    world.pass(policy::LIMITS_WHY);
    let (_, told) = looked(&mut world);
    assert!(matches!(&told[..], [(ASKS, Looked { refused: None, missing: None, .. })]), "{told:?}");
}

#[test]
fn limits_that_were_never_read_have_no_numbers_and_no_age() {
    let (mut world, first) = world();
    want(&mut world, ASKS);
    world.agents(vec![refused(first, "No.")]);
    let never = Looked { refused: Some("No.".into()), ..Looked::default() };
    assert_eq!(looked(&mut world).1, [(ASKS, never)]);
}

#[test]
fn an_answer_that_never_comes_is_not_waited_for_without_end() {
    let (mut world, _) = world();
    world.pass(policy::LIMITS_TAKE);
    want(&mut world, ASKS);
    assert_eq!(looked(&mut world).0.len(), 1);
    // Nobody is there to be told any more.
    world.hear(Heard::Windows(News::Left(ASKS)));
    world.agents(vec![plan(1.0, false, None)]);
    world.pass(HOUR);
    assert!(looked(&mut world).1.is_empty());
}
