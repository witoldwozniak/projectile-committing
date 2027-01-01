//! What stands in the list of threads, what stands behind the line for the done ones, and what goes to the archive by itself.

use tracker::TaskState;
use types::{Author, Message, Outcome, Session, Time, UserMessage};

use super::*;
use crate::bits::{DAY, HOUR, MINUTE};
use crate::scenes::many_threads;
use crate::tidy::Stands;

const ONE: &str = "ses_one";

/// The main channel with the thread [`ONE`], whose task got the state `state` just now.
fn with_one(role: &str, state: TaskState, pull: Option<usize>) -> Window {
    let mut stage = many_threads(Look::dark(), 0, false);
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

/// The tracker doesn't know about one that was closed either.
#[test]
fn a_pull_request_that_waits_keeps_its_builder_and_its_reviewer_however_long_it_takes() {
    for role in ["builder", "reviewer"] {
        let mut stage = with_one(role, TaskState::Done, Some(7));
        later(&mut stage, 30 * DAY);
        assert_eq!(standing(&stage, ONE), Stands::Done, "{role}");
    }
}

#[test]
fn an_attempt_stays_until_the_user_has_chosen_in_its_duel() {
    let mut stage = with_one("builder", TaskState::Done, None);
    let duel = |revision, choice| {
        let duel = tracker::Duel {
            project: "project_lighthouse".into(),
            task: "task_given".into(),
            attempts: vec!["task_ses_one".into(), "task_ses_two".into()],
            kind_of_work: "interface".into(),
            choice,
        };
        let by = tracker::Author::User;
        tracker::Record { revision, ..tracker::sample("duel_one", by, 0, tracker::Content::Duel(duel)) }
    };
    // The attempts of a duel are made in the name of the user.
    let mut record = stage.store.records.get("task_ses_one").unwrap().clone();
    (record.made.by, record.revision) = (tracker::Author::User, 2);
    tell(&mut stage, record);
    tell(&mut stage, duel(1, None));
    later(&mut stage, 30 * DAY);
    assert_eq!(standing(&stage, ONE), Stands::Done);
    tell(&mut stage, duel(2, Some(tracker::Verdict::Tie)));
    look(&mut stage);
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
    later(&mut stage, 9 * DAY);
    assert_eq!((standing(&stage, ONE), doing::words(&stage, ONE).1), (Stands::Listed, "working"));
    assert!(!doing::fresh(&stage, ONE), "a rest is no news");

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
    let mut drawn = drawn(many_threads(Look::dark(), 17, false));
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
    let mut drawn = drawn(many_threads(Look::dark(), 17, false));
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
    let mut drawn = drawn(many_threads(Look::dark(), 3, false));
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
    let stage = many_threads(Look::dark(), 3, true);
    let brighter = ["ses_weather_mast", "ses_lamp_motor", "ses_fog_bell"].map(|id| doing::fresh(&stage, id));
    assert_eq!(brighter, [true, false, false], "only what failed");
}

/// Everything arrives anew: the sessions first, and the tasks a moment later.
#[test]
fn after_a_restart_what_was_done_long_ago_is_away_at_once() {
    let mut stage = many_threads(Look::dark(), 17, false);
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

#[test]
fn a_done_thread_puts_no_dot_on_its_project_and_a_reply_does() {
    let mut stage = with_one("builder", TaskState::Done, Some(7));
    told(&mut stage, Update::Gone("ses_weather_mast".into()));
    let sum = |stage: &Window| doing::sums(stage, &doing::goings(stage))[&folder("Lighthouse")];
    let before = sum(&stage);
    // The Coordinator has a reply of its own.
    assert_eq!(doing::Sum { works: 0, replies: 0, ..before }, doing::Sum::default());
    user_writes(&mut stage);
    later(&mut stage, MINUTE);
    let replied = rested(stage.now);
    told(&mut stage, Update::Session(Box::new(replied)));
    look(&mut stage);
    assert_eq!(sum(&stage), doing::Sum { replies: before.replies + 1, ..before });
}

#[test]
fn the_keyboard_goes_from_a_done_thread_that_is_open_to_its_neighbors() {
    for back in [true, false] {
        let mut stage = many_threads(Look::dark(), 3, false);
        // Something below it, in the archive.
        keep(&mut stage, |kept| _ = kept.turned.insert("away".into()));
        stage.place = Place::Session("ses_tide_clock".into());
        look(&mut stage);
        let all = channels::on_screen(&stage, &folder("Lighthouse"));
        let at = all.iter().position(|id| id == "ses_tide_clock").expect("its row is on screen");
        let to = if back { "ses_stone_path" } else { &all[at + 1] };
        assert!(!all.contains(&"ses_fog_bell".to_owned()), "the line is folded");
        next_channel(&mut stage, back, &mut Tx::default());
        assert_eq!(stage.place, Place::Session(to.into()));
    }
}

#[test]
fn one_that_was_opened_out_of_the_archive_and_works_again_stays_while_it_is_open() {
    // Its run can be over before the window looks.
    for looks in [true, false] {
        let mut stage = with_one("builder", TaskState::Done, Some(7));
        merged(&mut stage, 7);
        look(&mut stage);
        stage.place = Place::Session(ONE.into());
        look(&mut stage);
        assert_eq!(standing(&stage, ONE), Stands::Away);
        told(&mut stage, Update::Works { session: ONE.into(), works: true });
        if looks {
            look(&mut stage);
        }
        told(&mut stage, Update::Works { session: ONE.into(), works: false });
        let ended = rested(stage.now + 1);
        told(&mut stage, Update::Session(Box::new(ended)));
        later(&mut stage, 2 * HOUR);
        assert_eq!(standing(&stage, ONE), Stands::Done);
        stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
        look(&mut stage);
        assert_eq!(standing(&stage, ONE), Stands::Away);
    }
}

#[test]
fn a_new_thread_moves_neither_the_others_nor_the_line_under_the_pointer() {
    let mut drawn = drawn(many_threads(Look::dark(), 3, false));
    settle(&mut drawn);
    let line = format!("done-{LIGHTHOUSE_COORDINATOR}");
    let rows = ["channel-ses_weather_mast", "channel-ses_lamp_motor", "channel-ses_stone_path", &line];
    let places = |drawn: &mut Runtime<Window>| rows.map(|row| drawn.find(row).unwrap());
    let before = places(&mut drawn);
    drawn.pointer_move(before[3].0, before[3].1);
    drawn.frame(1.0 / 60.0);
    drawn.update(|stage, _| {
        told(stage, Update::Session(Box::new(sample::thread(ONE, LIGHTHOUSE_COORDINATOR, "one", 0, None))));
        told(stage, Update::Works { session: ONE.into(), works: true });
    });
    settle(&mut drawn);
    assert_eq!(places(&mut drawn), before);
    assert!(drawn.find("channel-ses_one").unwrap().1 > before[3].1, "it is there, below the line");
    drawn.pointer_move(1200.0, 500.0);
    settle(&mut drawn);
    assert!(drawn.find("channel-ses_one").unwrap().1 < drawn.find(&line).unwrap().1);
}

/// Otherwise its line for what is done would stand below another channel, or nowhere.
#[test]
fn a_quiet_channel_stays_while_one_of_its_threads_does() {
    let mut stage = with_one("builder", TaskState::Done, Some(7));
    let old = stage.now - 9 * DAY;
    let coordinator = stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone();
    let channel = Session {
        id: "ses_boats".into(),
        title: "boats".into(),
        agent: None,
        created: old,
        idle: Some(old),
        viewed: Some(old),
        ..coordinator
    };
    told(&mut stage, Update::Session(Box::new(channel)));
    look(&mut stage);
    assert_eq!(standing(&stage, "ses_boats"), Stands::Away);
    let thread = Session { parent: Some("ses_boats".into()), ..rested(stage.now) };
    told(&mut stage, Update::Gone(ONE.into()));
    let mut record = stage.store.records.get("task_ses_one").unwrap().clone();
    let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
    task.session = Some("ses_hull".into());
    record.revision += 1;
    tell(&mut stage, record);
    told(&mut stage, Update::Session(Box::new(Session { id: "ses_hull".into(), ..thread })));
    look(&mut stage);
    assert_eq!((standing(&stage, "ses_boats"), standing(&stage, "ses_hull")), (Stands::Listed, Stands::Done));
}

#[test]
fn one_that_was_opened_out_of_the_archive_stays_once_the_user_wrote_there() {
    let mut stage = with_one("builder", TaskState::Done, Some(7));
    merged(&mut stage, 7);
    look(&mut stage);
    stage.place = Place::Session(ONE.into());
    look(&mut stage);
    user_writes(&mut stage);
    look(&mut stage);
    later(&mut stage, 2 * HOUR);
    assert_eq!(standing(&stage, ONE), Stands::Done, "it is still open");
}
