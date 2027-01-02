use host::{click, draw as drawn, words};
use look::Look;
use rune::Runtime;

use crate::scenes::{NOW, Window, draw, example, tell, window};
use crate::{Ask, EVERY, SOONER, Tell, breaks, due, hear, look, stands};

fn open(home: bool, tells: &[&str]) -> Runtime<Window> {
    drawn(window(Look::dark(), home, tells), (640.0, 900.0), draw)
}

fn build() -> Ask {
    serde_json::from_value(example("asks", "build")).unwrap()
}

#[test]
fn the_lines_are_those_of_the_format() {
    for name in ["newer", "waits", "failed", "code", "step", "ended", "ended_with_a_problem"] {
        assert_eq!(serde_json::to_value(tell(name)).unwrap(), example("tells", name), "{name}");
    }
    for (name, ask) in [("stands", Ask::Stands), ("look", Ask::Look), ("build", build()), ("stop", Ask::Stop)] {
        assert_eq!(serde_json::to_value(ask).unwrap(), example("asks", name), "{name}");
    }
}

#[test]
fn a_click_builds_what_was_shown_and_it_can_be_stopped() {
    let mut s = open(true, &["newer"]);
    let said = words(&mut s);
    assert!(said.contains("• A file with changes says what they are") && said.contains("and 3 more"), "{said}");
    assert!(said.contains("15 minutes to an hour") && said.contains("runs on its battery"), "{said}");
    click(&mut s, "update-build");
    s.frame(0.1);
    assert!(s.find("update-build").is_none(), "one build at a time");
    s.update(|s, _| {
        s.now += 2 * 60_000;
        hear(s, tell("step"));
    });
    s.frame(0.2);
    let said = words(&mut s);
    assert!(said.contains("Step 2 of 4") && said.contains("311 of 1204, 2 minutes so far"), "{said}");
    click(&mut s, "update-stop");
    click(&mut s, "update-stop");
    assert_eq!(s.state.asked, [build(), Ask::Stop]);
    s.update(|s, _| hear(s, tell("ended_with_a_problem")));
    s.frame(0.3);
    let said = words(&mut s);
    assert!(said.contains("What was built is kept") && said.contains("Try again"), "{said}");
    click(&mut s, "update-build");
    assert_eq!(s.state.asked[2], build());
}

#[test]
fn a_built_version_waits_for_a_click_or_the_next_start() {
    let mut s = open(true, &["waits"]);
    assert!(words(&mut s).contains("Nothing restarts by itself"));
    assert_eq!(s.state.restarts, 0);
    click(&mut s, "update-restart");
    assert_eq!(s.state.restarts, 1);
}

#[test]
fn later_puts_the_card_away_for_a_day_but_not_the_end_of_a_build() {
    let mut s = open(true, &["newer"]);
    click(&mut s, "update-later");
    s.frame(0.1);
    assert!(!words(&mut s).contains("update"));
    assert_eq!(s.state.kept, [NOW + EVERY]);
    s.update(|s, _| {
        s.home = false;
    });
    s.frame(0.2);
    // The settings still have it.
    click(&mut s, "update-build");
    s.update(|s, _| s.home = true);
    s.frame(0.3);
    assert!(words(&mut s).contains("being built"));
    s.update(|s, _| {
        hear(s, tell("waits"));
        hear(s, tell("ended"));
    });
    s.frame(0.4);
    assert!(words(&mut s).contains("Restart to finish"));
    click(&mut s, "update-later");
    s.update(|s, _| s.now += EVERY);
    s.frame(0.5);
    assert!(words(&mut s).contains("Restart to finish"), "a day later it is there again");
}

#[test]
fn a_version_that_did_not_start_says_so_and_so_does_a_look_that_failed() {
    let mut s = open(false, &["failed"]);
    let said = words(&mut s);
    for each in [
        "didn't start: Its window stopped",
        "GitHub can't be reached",
        "with changes of its own",
        "isn't in the app's repository",
        "aren't on this computer yet",
    ] {
        assert!(said.contains(each), "{each}: {said}");
    }
}

#[test]
fn what_a_build_needs_comes_before_the_build() {
    let mut s = open(true, &["failed"]);
    assert!(s.find("update-build").is_none());
    click(&mut s, "update-set-up");
    assert_eq!((s.state.set_up, s.state.asked.len()), (1, 0));
}

#[test]
fn the_details_say_why_newer_commits_are_not_offered() {
    let mut s = open(false, &["newer"]);
    assert!(!words(&mut s).contains("33333333"));
    click(&mut s, "update-details");
    s.frame(0.1);
    let said = words(&mut s);
    assert!(said.contains("33333333: its checks still run (Check).") && said.contains("15 minutes ago"), "{said}");
}

#[test]
fn an_app_that_runs_from_its_code_offers_nothing_and_never_looks() {
    let mut s = open(false, &["code"]);
    assert!(words(&mut s).contains("git pull"));
    assert!(s.find("update-look").is_none());
    assert_eq!(due(&s.state), None);
}

#[test]
fn it_looks_once_a_day_and_sooner_after_a_look_that_failed() {
    let mut s = window(Look::dark(), true, &[]);
    assert_eq!(due(&s), None, "nobody knows yet when it looked last");
    hear(&mut s, tell("newer"));
    let looked = NOW - 15 * 60_000;
    assert_eq!(due(&s), Some(looked + EVERY));
    s.now = looked + EVERY;
    look(&mut s);
    look(&mut s);
    assert_eq!(s.asked, [Ask::Look], "one look at a time");
    // It failed, so what was known is as old as before.
    hear(&mut s, tell("newer"));
    assert_eq!(due(&s), Some(s.now + SOONER));
    // The clock was wrong then.
    s.now = looked - 1;
    assert_eq!(due(&s), Some(0));
}

#[test]
fn a_program_that_ends_ends_the_build_too() {
    let mut s = open(false, &["newer"]);
    click(&mut s, "update-build");
    s.update(|s, _| breaks(s, "What updates the app has ended.".into()));
    s.frame(0.1);
    assert!(words(&mut s).contains("has ended") && !s.state.state.is_busy());
    s.update(|s, _| hear(s, Tell::Ended { problem: None }));
}

#[test]
fn why_a_look_failed_stays_until_somebody_has_looked_again() {
    let mut s = window(Look::dark(), false, &["failed"]);
    let Tell::Stands(failed) = tell("failed") else { panic!("the example says what stands") };
    // What stands is read again, and that answer never names a reason.
    let mut again = *failed.clone();
    again.problem = None;
    stands(&mut s, again.clone());
    assert_eq!(s.state.stands.as_ref().unwrap().problem, failed.problem);
    assert!(words(&mut drawn(s, (640.0, 900.0), draw)).contains("GitHub can't be reached"));
    // The same after a build, which says what stands without having looked.
    let mut s = window(Look::dark(), false, &["failed"]);
    hear(&mut s, Tell::Stands(Box::new(again.clone())));
    assert_eq!(s.state.stands.as_ref().unwrap().problem, failed.problem);
    // Somebody looked since, here or in another window, and it worked.
    again.looked = again.looked.map(|at| at + 1);
    stands(&mut s, again);
    assert_eq!(s.state.stands.as_ref().unwrap().problem, None);
}

#[test]
fn the_answer_to_what_stands_is_no_answer_to_a_look() {
    let mut s = window(Look::dark(), true, &["newer"]);
    s.now = NOW + EVERY;
    look(&mut s);
    let Tell::Stands(now) = tell("newer") else { panic!("the example says what stands") };
    stands(&mut s, *now);
    assert!(s.state.is_busy(), "the look still goes on");
    hear(&mut s, tell("newer"));
    assert!(!s.state.is_busy());
}
