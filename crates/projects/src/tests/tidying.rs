//! What stands in the list of threads, what stands behind the line for the done ones, and what goes to the archive by itself.

use tracker::TaskState;
use types::{Author, Message, Outcome, Session, Time, UserMessage};

use super::*;
use crate::bits::{DAY, HOUR, MINUTE};
use crate::scenes::busy;
use crate::tidy::Stands;

const ONE: &str = "ses_one";

/// The main channel with the thread [`ONE`], whose task got the state `state` just now.
fn with_one(role: &str, state: TaskState, pull: Option<usize>) -> Window {
    let mut stage = busy(Look::dark(), 0, false);
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    let at = stage.now;
    stage.hear(Update::Session(Box::new(rested(at))));
    for record in sample::tasked(ONE, role, state, at, pull.map(sample::pull)) {
        tell(&mut stage, record);
    }
    look(&mut stage);
    stage
}

/// The thread, whose last turn ended well at `at`.
fn rested(at: Time) -> Session {
    let ended = Some(at);
    Session { idle: ended, ..sample::thread(ONE, LIGHTHOUSE_COORDINATOR, "one", 0, Some(Outcome::Succeeded)) }
}

fn tell(stage: &mut Window, record: tracker::Record) {
    let update = tracker::Update::Record(Box::new(record));
    stage.hear_tracker(update.clone());
    hear_tracker(stage, &update, &mut Tx::default());
}

fn told(stage: &mut Window, update: Update) {
    stage.hear(update.clone());
    hear(stage, &update, &mut Tx::default());
}

fn merged(stage: &mut Window, pull: usize) {
    let (id, at) = (format!("event_merged_{pull}"), stage.now);
    let by = tracker::Author::Agent(LIGHTHOUSE_COORDINATOR.into());
    tell(stage, sample::about(&id, "task_other", by, tracker::Happened::Merged, &sample::pull(pull), at));
}

fn look(stage: &mut Window) {
    poll(stage, &mut Tx::default());
}

/// Time goes by, on both clocks.
fn later(stage: &mut Window, time: Time) {
    stage.now += time;
    stage.clock += time as f64 / 1000.0;
    look(stage);
}

fn standing(stage: &Window, id: &str) -> Stands {
    let all = channels::channels(stage, &folder("Lighthouse")).standing();
    all.into_iter().find(|(row, _)| row == id).unwrap_or_else(|| panic!("{id} is nowhere")).1
}

/// The user writes in the thread, and the harness says so.
fn user_writes(stage: &mut Window) {
    let message = UserMessage {
        id: format!("msg_{}", stage.now),
        created: Some(stage.now),
        text: "And at night?".into(),
        by: Author::User,
        ..UserMessage::default()
    };
    told(stage, Update::Message { session: ONE.into(), message: Box::new(Message::User(message)) });
}

#[test]
fn without_a_pull_request_it_goes_an_hour_after_its_task_is_done() {
    let mut stage = with_one("builder", TaskState::Done, None);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    later(&mut stage, HOUR - 1);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    later(&mut stage, 1);
    assert_eq!(standing(&stage, ONE), Stands::Away);
}

#[test]
fn a_builder_and_its_reviewer_go_when_the_pull_request_is_merged() {
    for role in ["builder", "reviewer"] {
        let mut stage = with_one(role, TaskState::Done, Some(7));
        later(&mut stage, 2 * HOUR);
        assert_eq!(standing(&stage, ONE), Stands::Done, "the pull request of the {role} waits");
        merged(&mut stage, 8);
        look(&mut stage);
        assert_eq!(standing(&stage, ONE), Stands::Done, "another one was merged");
        merged(&mut stage, 7);
        look(&mut stage);
        assert_eq!(standing(&stage, ONE), Stands::Away, "{role}");
    }
}

#[test]
fn one_of_two_pull_requests_that_still_waits_keeps_its_thread() {
    let mut stage = with_one("builder", TaskState::Done, Some(7));
    let mut record = stage.store.records.get("task_ses_one").unwrap().clone();
    let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
    task.pull_requests.push(sample::pull(8));
    record.revision += 1;
    tell(&mut stage, record);
    merged(&mut stage, 7);
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    merged(&mut stage, 8);
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Away);
}

/// The tracker doesn't know about one that was closed.
#[test]
fn a_pull_request_of_which_nobody_says_anything_keeps_its_thread_for_a_day() {
    let mut stage = with_one("builder", TaskState::Done, Some(7));
    later(&mut stage, DAY - 1);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    // A review says that it still goes on.
    let (by, at) = (tracker::Author::Agent("ses_reviewer".into()), stage.now);
    let what = tracker::Happened::Decided;
    tell(&mut stage, sample::about("event_late", "task_review", by, what, &sample::pull(7), at));
    later(&mut stage, DAY - 1);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    later(&mut stage, 1);
    assert_eq!(standing(&stage, ONE), Stands::Away);
}

#[test]
fn it_stays_while_it_works_failed_or_needs_the_user() {
    for (state, says) in [(TaskState::Failed, "failed"), (TaskState::NeedsUser, "needs you")] {
        let mut stage = with_one("builder", state, None);
        assert_eq!(doing::words(&stage, ONE).1, says);
        later(&mut stage, 9 * DAY);
        assert_eq!(standing(&stage, ONE), Stands::Listed, "{says}");
    }
    // Its agent rests while a command runs.
    let mut stage = with_one("builder", TaskState::Working, None);
    later(&mut stage, 2 * HOUR);
    assert_eq!((standing(&stage, ONE), doing::words(&stage, ONE).1), (Stands::Listed, "working"));

    let mut stage = with_one("builder", TaskState::Done, None);
    let asked = types::Request { id: "per_one".into(), session: Some(ONE.into()), ..types::recordings::approval() };
    told(&mut stage, Update::Asked(asked));
    later(&mut stage, 9 * DAY);
    assert_eq!(standing(&stage, ONE), Stands::Listed, "a request waits");
}

#[test]
fn it_stays_while_it_is_open() {
    let mut stage = with_one("builder", TaskState::Done, None);
    stage.place = Place::Session(ONE.into());
    look(&mut stage);
    later(&mut stage, 2 * DAY);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Away);
    // A look into the archive takes nothing out of it.
    stage.place = Place::Session(ONE.into());
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Away);
}

#[test]
fn it_stays_for_an_hour_after_the_user_wrote_there_and_until_they_read_the_reply() {
    let mut stage = with_one("builder", TaskState::Done, Some(7));
    merged(&mut stage, 7);
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Away);
    user_writes(&mut stage);
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Done, "the user wrote there just now");

    later(&mut stage, MINUTE);
    let replied = rested(stage.now);
    told(&mut stage, Update::Session(Box::new(replied)));
    look(&mut stage);
    assert_eq!((standing(&stage, ONE), doing::words(&stage, ONE).1), (Stands::Listed, "new reply"));
    later(&mut stage, 3 * DAY);
    assert_eq!(standing(&stage, ONE), Stands::Listed, "nobody read it yet");

    stage.place = Place::Session(ONE.into());
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Away);

    // Without a reply it goes after the hour.
    user_writes(&mut stage);
    later(&mut stage, HOUR - 1);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    later(&mut stage, 1);
    assert_eq!(standing(&stage, ONE), Stands::Away);
}

#[test]
fn one_that_works_again_comes_back_by_itself() {
    let mut stage = with_one("builder", TaskState::Done, None);
    later(&mut stage, HOUR);
    assert_eq!(standing(&stage, ONE), Stands::Away);
    told(&mut stage, Update::Works { session: ONE.into(), works: true });
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Listed);
    told(&mut stage, Update::Works { session: ONE.into(), works: false });
    let ended = rested(stage.now);
    told(&mut stage, Update::Session(Box::new(ended)));
    look(&mut stage);
    assert_eq!(standing(&stage, ONE), Stands::Done);
}

#[test]
fn what_went_by_itself_is_restored_with_a_click_and_stays() {
    let mut stage = with_one("builder", TaskState::Done, None);
    later(&mut stage, HOUR);
    keep(&mut stage, |kept| _ = kept.turned.insert("away".into()));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    click(&mut drawn, "put-ses_one");
    settle(&mut drawn);
    assert_eq!(standing(&drawn.state, ONE), Stands::Done);
    later(&mut drawn.state, 2 * DAY);
    assert_eq!(standing(&drawn.state, ONE), Stands::Done, "the user wants it there");
    assert!(
        drawn.state.done.iter().all(|done| !matches!(done, Done::Sent(Command::Delete { .. }))),
        "nothing is deleted"
    );
}

#[test]
fn the_line_opens_what_is_done_in_place_and_closes_it() {
    let line = format!("done-{LIGHTHOUSE_COORDINATOR}");
    let mut drawn = drawn(busy(Look::dark(), 17, false));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("17 done") && drawn.find("channel-ses_fog_bell").is_none(), "{said}");
    assert!(drawn.find("channel-ses_lamp_motor").is_some() && drawn.find("channel-ses_weather_mast").is_some());
    let at = drawn.find(&line).unwrap();
    click(&mut drawn, &line);
    settle(&mut drawn);
    assert_eq!(drawn.find(&line).unwrap(), at, "the line stays under the pointer");
    assert!(drawn.find("channel-ses_fog_bell").unwrap().1 > at.1);
    click(&mut drawn, &line);
    settle(&mut drawn);
    assert!(drawn.find("channel-ses_fog_bell").is_none());
}

#[test]
fn all_done_ones_are_archived_at_once_and_come_back_with_undo() {
    let mut drawn = drawn(busy(Look::dark(), 17, false));
    settle(&mut drawn);
    let done = channels::channels(&drawn.state, &folder("Lighthouse")).done[LIGHTHOUSE_COORDINATOR].clone();
    assert_eq!(done.len(), 17);
    click(&mut drawn, "archive-finished");
    settle(&mut drawn);
    assert_eq!(standing(&drawn.state, "ses_fog_bell"), Stands::Away);
    assert_eq!(standing(&drawn.state, "ses_weather_mast"), Stands::Listed, "what failed stays");
    click(&mut drawn, &format!("undo-archived-{}", done.join("-")));
    settle(&mut drawn);
    assert_eq!(standing(&drawn.state, "ses_fog_bell"), Stands::Done);
}

#[test]
fn nothing_moves_under_the_pointer_when_a_thread_finishes() {
    let mut drawn = drawn(busy(Look::dark(), 3, false));
    settle(&mut drawn);
    let rows = ["channel-ses_weather_mast", "channel-ses_lamp_motor", "channel-ses_stone_path"];
    let places = |drawn: &mut Runtime<Window>| rows.map(|row| drawn.find(row));
    let before = places(&mut drawn);
    let (x, y) = before[2].unwrap();
    drawn.pointer_move(x, y);
    drawn.frame(1.0 / 60.0);
    let at = drawn.state.now;
    for record in sample::tasked("ses_lamp_motor", "builder", TaskState::Done, at, None) {
        tell(&mut drawn.state, tracker::Record { revision: 2, ..record });
    }
    let ended = sample::thread("ses_lamp_motor", LIGHTHOUSE_COORDINATOR, "lamp-motor", 0, Some(Outcome::Succeeded));
    told(&mut drawn.state, Update::Works { session: "ses_lamp_motor".into(), works: false });
    told(&mut drawn.state, Update::Session(Box::new(ended)));
    settle(&mut drawn);
    assert_eq!(places(&mut drawn), before);
    assert_eq!(doing::words(&drawn.state, "ses_lamp_motor").1, "done", "it says so in its place");
    // It goes once the pointer has left.
    drawn.pointer_move(1200.0, 500.0);
    settle(&mut drawn);
    assert!(drawn.find(rows[1]).is_none());
    assert_eq!(standing(&drawn.state, "ses_lamp_motor"), Stands::Done);
}

#[test]
fn a_done_thread_is_no_brighter_than_one_that_works() {
    let stage = busy(Look::dark(), 3, true);
    assert!(doing::fresh(&stage, "ses_fog_bell"), "nobody has looked at it");
    let brighter = ["ses_weather_mast", "ses_lamp_motor", "ses_fog_bell"].map(|id| channels::stands_out(&stage, id));
    assert_eq!(brighter, [true, false, false], "only what failed");
}

/// Everything arrives anew: the sessions first, and the tasks a moment later.
#[test]
fn after_a_restart_what_was_done_long_ago_is_away_at_once() {
    let mut stage = busy(Look::dark(), 17, false);
    (0..9).for_each(|pull| merged(&mut stage, pull));
    let (sessions, records): (Vec<Session>, Vec<tracker::Record>) =
        (stage.store.sessions().cloned().collect(), stage.store.records.iter().cloned().collect());
    let mut next = Window { place: stage.place.clone(), now: stage.now + 2 * HOUR, ..start(Look::dark()) };
    next.part.kept = stage.part.kept.clone();
    sessions.into_iter().for_each(|info| told(&mut next, Update::Session(Box::new(info))));
    look(&mut next);
    let all = tracker::Update::All(records);
    next.hear_tracker(all.clone());
    hear_tracker(&mut next, &all, &mut Tx::default());
    look(&mut next);
    let found = channels::channels(&next, &folder("Lighthouse"));
    assert!(found.done.is_empty(), "{:?}", found.done);
    assert!(found.workers.contains(&"ses_weather_mast".to_owned()), "{:?}", found.workers);
    assert_eq!(standing(&next, "ses_signal_flags_review"), Stands::Away);
}

#[test]
fn a_clock_that_jumps_leaves_no_trace() {
    let mut stage = with_one("builder", TaskState::Done, None);
    let right = stage.now;
    for (jump, stands) in [(-3 * DAY, Stands::Done), (3 * DAY, Stands::Away), (0, Stands::Done)] {
        stage.now = right + jump;
        stage.clock += 1.0;
        look(&mut stage);
        assert_eq!(standing(&stage, ONE), stands, "{jump}");
    }
    assert!(stage.part.kept.settled.is_empty(), "nothing of it is written down");
    later(&mut stage, HOUR);
    assert_eq!(standing(&stage, ONE), Stands::Away);
}
