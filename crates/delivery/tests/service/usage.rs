//! Limits and banked resets.

use types::{BankedReset, Command, Halt, Halted, Limit, Notifications, Plan, Session, Settings, Sound, Update, UsedUp};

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
    assert_eq!(text, "3 threads wait for you to say how to go on. A banked reset could be used.");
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
    let title = "Stand-in Max: a banked reset ends soon".to_owned();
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
    let words = "Stand-in Max: a banked reset ends soon. ";
    assert!(said.len() == 1 && said[0].1.starts_with(words) && said[0].1.contains("hours left"), "{said:?}");

    // Two at once are one announcement each time, and one that ends on another day is its own.
    let all = [reset(8 * DAY), reset(8 * DAY), reset(20 * DAY)];
    let said = days(Settings::default(), &all, 21);
    assert_eq!(said.iter().map(|(day, _)| *day).collect::<Vec<_>>(), [1, 7, 13, 19]);
    assert!(said[0].1.starts_with("Stand-in Max: 2 banked resets end soon. 7 days left"), "{said:?}");

    let off = Settings { notifications: Notifications::Off, ..Settings::default() };
    assert_eq!(days(off, &all, 21), []);
}
