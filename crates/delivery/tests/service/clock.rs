//! The time of day can be set to anything while the program runs, and between two starts.

use types::tracker::{Author, Content, Reaction};
use types::{Command, Outcome, Settings, Update};

use crate::world::{Did, World, asks, ended, on, record, unsure};

const DAY: i64 = 24 * 3_600_000;

#[test]
fn nothing_stands_still_when_the_clock_goes_back() {
    let mut world = World::new(Settings::default());
    world.agents(vec![Update::Works { session: "ses_a".into(), works: true }]);
    let reaction = Content::Reaction(Reaction { on: on("ses_far", "msg_1"), emoji: "👍".into() });
    world.record(record(1, "reaction_1", Author::User, reaction));
    let tells = |did: &[Did]| -> Vec<types::Ticket> {
        let tells = did.iter().filter_map(|did| match did {
            Did::Sent(ticket, Command::Tell { .. }) => Some(*ticket),
            _ => None,
        });
        tells.collect()
    };
    let ticket = tells(&world.done())[0];
    world.agents(vec![
        Update::Refused { ticket, why: unsure() },
        Update::Works { session: "ses_a".into(), works: false },
        Update::Asked(asks("per_1", Some("ses_a"))),
    ]);
    world.off = -DAY;
    world.pass(61_000);
    let did = world.done();
    assert!(!tells(&did).is_empty(), "the next try");
    assert!(did.contains(&Did::Awake(false)), "the computer may sleep");
    assert!(
        did.iter().any(|did| matches!(did, Did::Shown { .. })) && did.iter().any(|did| matches!(did, Did::Played(_)))
    );
}

#[test]
fn a_failure_is_told_after_the_clock_went_back_also_after_a_restart() {
    for restart in [false, true] {
        let mut world = World::silent(Settings::default());
        world.off = 30 * DAY;
        let ahead = world.now + world.off;
        world.arrive(vec![ended("ses_a", ahead, Outcome::Succeeded)]);
        world.pass(5000);
        world.off = 0;
        world.pass(1000);
        if restart {
            world.kill();
            world.arrive(vec![]);
        }
        world.pass(1000);
        let now = world.now;
        world.run_ends(ended("ses_a", now, Outcome::Failed), vec![]);
        assert_eq!(world.shown(), ["Title of ses_a failed in lighthouse"], "restart: {restart}");
    }
}
