//! The window used like a person uses it: with the pointer and the keyboard.

use host::{Done, click, words};
use look::Look;
use rune::{AppSpec, Env, KeyEvent, Mods, Runtime};
use types::Command;
use types::recordings::LIGHTHOUSE_COORDINATOR;

use super::*;
use crate::kept::{Dragged, Item, Target};
use crate::sample::{self, folder};
use crate::scenes::{Window, draw, project, start, usage};
use crate::shelf::List;

mod late;
mod listing;
mod tidying;

const SIZE: (f32, f32) = (1600.0, 900.0);

fn drawn(stage: Window) -> Runtime<Window> {
    drawn_in(stage, SIZE)
}

/// The keys that nothing with the focus takes come to [`key`], as in the window.
fn drawn_in(stage: Window, size: (f32, f32)) -> Runtime<Window> {
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        on_key: Some(key),
        poll: Some(|s: &mut Window, now, tx: &mut Tx| {
            s.clock = now;
            poll(s, tx)
        }),
        ..AppSpec::new("test", size, || unreachable!("the state is made below"), draw)
    };
    let mut drawn = spec.with_state(stage).headless_runtime(size, Env::new(true, 1.0));
    drawn.frame(0.0);
    drawn
}

/// The sample with the threads that are done in sight.
fn with_done(look: Look) -> Window {
    let mut stage = project(look);
    keep(&mut stage, |kept| _ = kept.turned.insert(format!("done-{LIGHTHOUSE_COORDINATOR}")));
    stage
}

/// The window with one of the lists behind Home open.
fn list(list: List, stage: Window) -> Runtime<Window> {
    list_in(list, stage, SIZE)
}

fn list_in(list: List, stage: Window, size: (f32, f32)) -> Runtime<Window> {
    drawn_in(crate::scenes::on(stage, list), size)
}

/// The rows of all tasks show what they give.
fn all_open(mut stage: Window) -> Window {
    let tasks = stage.store.records.iter().filter(|record| matches!(record.content, tracker::Content::Task(_)));
    let tasks: Vec<String> = tasks.map(|record| record.id.clone()).collect();
    tasks.iter().for_each(|id| task::show_all(&mut stage, id, true));
    stage
}

/// Draws until nothing moves any more.
fn settle(drawn: &mut Runtime<Window>) {
    (0..120).for_each(|_| _ = drawn.frame(1.0 / 60.0));
}

fn press(drawn: &mut Runtime<Window>, key: Key, mods: Mods) {
    drawn.key(KeyEvent { key, mods });
    drawn.frame(1.0 / 60.0);
}

fn write(drawn: &mut Runtime<Window>, words: &str) {
    press(drawn, Key::Text(words.into()), Mods::NONE);
}

fn ctrl(drawn: &mut Runtime<Window>, letter: char) {
    press(drawn, Key::Command(letter), Mods { cmd: true, ctrl: true, ..Mods::NONE });
}

/// The strip in a line: `Li(GaHa)Or` has two projects in a folder.
fn strip_of(s: &Window) -> String {
    let short = |home: &String| look::letters(s.store.projects.name(home));
    let spots = s.part.kept.shown(s.store.projects.order());
    let one = |spot: &Item| match spot {
        Item::Project(home) => short(home),
        Item::Folder(folder) => format!("({})", folder.projects.iter().map(short).collect::<String>()),
    };
    spots.iter().map(one).collect()
}

fn drag(drawn: &mut Runtime<Window>, from: &str, to: &str, down: f32) {
    let (x, y) = drawn.find(from).unwrap();
    let (to_x, to_y) = drawn.find(to).unwrap();
    drawn.pointer_down(x, y);
    for step in 1..=8 {
        let part = step as f32 / 8.0;
        drawn.pointer_move(x + (to_x - x) * part, y + (to_y + down - y) * part);
        drawn.frame(1.0 / 60.0);
    }
    drawn.pointer_up(to_x, to_y + down);
    settle(drawn);
}

#[test]
fn an_icon_dropped_on_another_makes_a_folder_and_beside_it_moves() {
    let mut drawn = drawn(project(Look::dark()));
    assert_eq!(strip_of(&drawn.state), "Li(GaHa)OrMu");
    drag(&mut drawn, "project-/work/museum", "project-/work/orchard", 0.0);
    assert_eq!(strip_of(&drawn.state), "Li(GaHa)(OrMu)");
    drag(&mut drawn, "project-/work/garden", "project-/work/lighthouse", -18.0);
    assert_eq!(strip_of(&drawn.state), "GaLi(Ha)(OrMu)");
    drag(&mut drawn, "project-/work/lighthouse", "to-home", 0.0);
    assert_eq!(strip_of(&drawn.state), "LiGa(Ha)(OrMu)", "whatever is above the first one means the top");
    drag(&mut drawn, "project-/work/garden", "project-/work/lighthouse", -6.0);
    assert_eq!(strip_of(&drawn.state), "GaLi(Ha)(OrMu)");
    assert!(drawn.state.part.drag.is_none(), "nothing is dragged any more");
    // It is there in the next window.
    let kept: Kept = serde_json::from_value(drawn.state.kept[kept::PART].clone()).unwrap();
    assert_eq!(
        (kept.places, kept.folders),
        (drawn.state.part.kept.places.clone(), drawn.state.part.kept.folders.clone())
    );
    assert!(drawn.state.done.is_empty(), "a drag isn't a click: {:?}", drawn.state.done);
}

#[test]
fn a_folder_opens_closes_and_still_says_that_something_is_new() {
    let mut drawn = drawn(project(Look::dark()));
    click(&mut drawn, "folder-1");
    settle(&mut drawn);
    assert!(drawn.find("project-/work/garden").is_none());
    let said = words(&mut drawn);
    assert!(said.contains("Outside: 2 new replies"), "{said}");
    click(&mut drawn, "folder-1");
    settle(&mut drawn);
    assert!(drawn.find("project-/work/garden").is_some());
}

/// Types a letter. Before the next frame takes it in, `change` happens.
fn letter_then(drawn: &mut Runtime<Window>, change: impl FnOnce(&mut Window)) {
    drawn.key(KeyEvent { key: Key::Text("q".into()), mods: Mods::NONE });
    // `Runtime::update` would draw before the letter is taken in.
    change(&mut drawn.state);
    drawn.frame(1.0 / 60.0);
}

/// It was typed before the field was gone from the screen, and comes after.
#[test]
fn a_letter_that_comes_too_late_goes_nowhere() {
    let mut finds = drawn(project(Look::dark()));
    finds.update(|s, tx| finder::open(s, Mode::Search, tx));
    settle(&mut finds);
    letter_then(&mut finds, |_| ());
    assert_eq!(finds.state.part.finder.as_ref().unwrap().query.text, "q", "the field has the keyboard");
    letter_then(&mut finds, |s| s.part.finder = None);
    // Both keys are pressed within one frame.
    finds.update(|s, tx| finder::open(s, Mode::Search, tx));
    settle(&mut finds);
    finds.key(KeyEvent { key: Key::Escape, mods: Mods::NONE });
    letter_then(&mut finds, |_| ());
    assert!(finds.state.part.finder.is_none());

    let mut stage = project(Look::dark());
    stage.place = Place::Session("ses_garden".into());
    let mut names = drawn(stage);
    for key in ["project-menu", "menu-folder", "menu-name"] {
        click(&mut names, key);
        settle(&mut names);
    }
    let name = |names: &Runtime<Window>| names.state.part.menu.as_ref().unwrap().name.text.clone();
    let before = name(&names);
    letter_then(&mut names, |_| ());
    let after = name(&names);
    assert_ne!(after, before, "the field has the keyboard");
    letter_then(&mut names, |s| s.part.menu.as_mut().unwrap().of = menu::Of::Project("/work/garden".into()));
    assert_eq!(name(&names), after, "another menu is open");

    let mut stage = project(Look::dark());
    stage.place = Place::Session("ses_garden".into());
    let mut names = drawn(stage);
    for key in ["project-menu", "menu-folder", "menu-name"] {
        click(&mut names, key);
        settle(&mut names);
    }
    letter_then(&mut names, |s| s.part.menu = None);
}

#[test]
fn a_folder_is_named_and_taken_apart_without_the_other_mouse_button() {
    let mut stage = project(Look::dark());
    stage.place = Place::Session("ses_garden".into());
    let mut drawn = drawn(stage);
    let to_folder = |drawn: &mut Runtime<Window>| {
        click(drawn, "project-menu");
        settle(drawn);
        click(drawn, "menu-folder");
        settle(drawn);
    };
    to_folder(&mut drawn);
    click(&mut drawn, "menu-name");
    write(&mut drawn, " and water");
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert!(words(&mut drawn).contains("and water"), "{}", words(&mut drawn));
    assert!(drawn.state.part.menu.is_none());
    to_folder(&mut drawn);
    click(&mut drawn, "menu-apart");
    assert_eq!(strip_of(&drawn.state), "LiGaHaOrMu");
}

#[test]
fn the_coordinator_stands_on_top_and_a_click_opens_a_channel() {
    let stage = project(Look::dark());
    let found = channels::channels(&stage, &folder("Lighthouse"));
    assert_eq!(found.main.as_deref(), Some(LIGHTHOUSE_COORDINATOR));
    assert_eq!((found.workers.len(), found.others.len(), found.away.len()), (4, 0, 12));
    assert_eq!(found.done[LIGHTHOUSE_COORDINATOR], [GUIDE]);
    let mut drawn = drawn(stage);
    let (_, main) = drawn.find(&format!("channel-{LIGHTHOUSE_COORDINATOR}")).unwrap();
    let (_, worker) = drawn.find("channel-ses_land").unwrap();
    assert!(main < worker);
    click(&mut drawn, "channel-ses_land");
    assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_land".into()))]);
}

/// The conversation `id` of the project "Lighthouse" with another agent than the Coordinator.
fn beside(id: &str, created: types::Time) -> types::Session {
    let (directory, agent) = (folder("Lighthouse"), Some("build".to_owned()));
    types::Session { id: id.into(), title: id.into(), directory, agent, created, ..Default::default() }
}

#[test]
fn the_channels_have_a_heading_that_folds_them_and_begins_a_new_one() {
    let home = folder("Lighthouse");
    let mut stage = project(Look::dark());
    let now = stage.now;
    for (id, created) in [("ses_early", now - 2), ("ses_late", now - 1)] {
        stage.hear(Update::Session(Box::new(beside(id, created))));
    }
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let main = format!("channel-{LIGHTHOUSE_COORDINATOR}");
    let from_top =
        ["section-channels", &*main, "channel-ses_late", "channel-ses_early", "section-workers", "channel-ses_land"];
    let places = |drawn: &Runtime<Window>| from_top.map(|key| drawn.find(key).map(|(_, y)| y));
    let there = places(&drawn);
    assert!(there.iter().all(Option::is_some) && there.is_sorted_by(|a, b| a < b), "{there:?}");
    click(&mut drawn, "section-channels");
    settle(&mut drawn);
    // The open one stays in sight.
    let shown = places(&drawn).map(|at| at.is_some());
    assert_eq!(shown, [true, true, false, false, true, true]);
    assert_eq!(channels::in_order(&drawn.state, &home)[0], "ses_first_room");
    drawn.state.done.clear();
    click(&mut drawn, "new-channel");
    assert_eq!(drawn.state.done, [Done::Went(Place::New(home))]);
}

#[test]
fn the_old_main_channel_gets_a_name_that_is_free_and_an_archived_one_keeps_its_threads_in_sight() {
    let mut stage = project(Look::dark());
    let old = stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone();
    let name = general::until(&stage, &old);
    assert_eq!(name, format!("{}, until {}", old.title, bits::long_date(stage.now)));
    for (id, title) in [("ses_one", name.clone()), ("ses_two", format!("{name} (2)"))] {
        stage.hear(Update::Session(Box::new(types::Session { title, ..beside(id, 1) })));
    }
    assert_eq!(general::until(&stage, &old), format!("{name} (3)"));
    // Another project has names of its own, and the first one has none of its own here.
    let harbor = stage.store.session("ses_harbor").unwrap().clone();
    let harbor = types::Session { title: old.title.clone(), ..harbor };
    assert_eq!(general::until(&stage, &harbor), name);
    let nameless = types::Session { title: String::new(), ..harbor };
    assert!(general::until(&stage, &nameless).starts_with("general, until "));
    // It was put away in an earlier version, which had no effect while it was the main one.
    channels::put(&mut stage, LIGHTHOUSE_COORDINATOR, true, &mut Tx::default());
    let found = channels::channels(&stage, &folder("Lighthouse"));
    assert!(found.main.as_deref() == Some(LIGHTHOUSE_COORDINATOR) && found.done[LIGHTHOUSE_COORDINATOR] == [GUIDE]);
}

/// The user is mostly at one of the places already that its buttons lead to.
#[test]
fn the_note_about_what_still_needs_the_main_channel_stays_wherever_the_user_is() {
    let mut stage = project(Look::dark());
    stage.place = Place::Session("ses_first_room".into());
    assert!(!general::may_begin_afresh(&mut stage, &folder("Lighthouse"), &mut Tx::default()));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let key = format!("way-1-afresh-{LIGHTHOUSE_COORDINATOR}");
    assert!(drawn.find(&key).is_some());
    click(&mut drawn, &key);
    settle(&mut drawn);
    assert_eq!(drawn.state.place, Place::Session("ses_land".into()));
    assert!(drawn.find(&key).is_none(), "it goes with the click");
}

#[test]
fn a_click_on_start_or_stop_leaves_the_keyboard_where_it_was() {
    let mut drawn = drawn_in(crate::scenes::work(Look::dark()), (1300.0, 3000.0));
    settle(&mut drawn);
    let keys = drawn.elements().into_iter().filter_map(|element| element.key);
    let keys: Vec<String> = keys.filter(|key| key.starts_with("start-task") || key.starts_with("stop-task")).collect();
    assert!(keys.iter().any(|key| key.starts_with("start")) && keys.iter().any(|key| key.starts_with("stop")));
    for key in keys {
        let before = has_keyboard(&drawn);
        if drawn.find(&key).is_some() {
            click(&mut drawn, &key);
        }
        assert_eq!(has_keyboard(&drawn), before, "{key}");
    }
}

/// It goes on by itself once the limit renews, and tells the old channel what it found.
#[test]
fn a_thread_that_waits_for_a_limit_still_needs_the_main_channel() {
    let home = folder("Lighthouse");
    for halted in [false, true] {
        let mut stage = project(Look::dark());
        for id in ["ses_land", "ses_night_sky"] {
            stage.hear(Update::Works { session: id.into(), works: false });
        }
        let asked: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
        asked.into_iter().for_each(|id| stage.hear(Update::Answered(id)));
        let guide = stage.store.session(GUIDE).unwrap().clone();
        let halted_by = halted.then(|| types::Halted { why: types::Halt::Restart, until: Some(stage.now + bits::DAY) });
        stage.hear(Update::Session(Box::new(types::Session { halted: halted_by, ..guide })));
        assert_eq!(general::may_begin_afresh(&mut stage, &home, &mut Tx::default()), !halted);
    }
}

/// The first channel stands on top when there is no main one, and it goes like the others.
#[test]
fn whatever_is_archived_goes_at_once_and_the_main_channel_can_only_begin_afresh() {
    let home = folder("Lighthouse");
    let menu_of = |stage: Window, session: &str| {
        let mut drawn = drawn(stage);
        settle(&mut drawn);
        let (x, y) = drawn.find(&format!("channel-{session}")).unwrap();
        drawn.secondary_down(x, y);
        drawn.secondary_up(x, y);
        settle(&mut drawn);
        drawn
    };
    let mut drawn = menu_of(project(Look::dark()), LIGHTHOUSE_COORDINATOR);
    assert!(drawn.find("menu-put").is_none());
    click(&mut drawn, "menu-afresh");
    assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::Afresh(home.clone()))));
    // The menu of the project and the palette have it too, with its name.
    drawn.state.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    let name = drawn.state.store.session(LIGHTHOUSE_COORDINATOR).unwrap().title.clone();
    let titles = |s: &Window, words: &str| {
        let found = finder::found(s, Mode::Commands, words).into_iter();
        found.map(|one| (one.title, one.note)).collect::<Vec<_>>()
    };
    assert!(titles(&drawn.state, "afresh").contains(&(format!("Start #{name} afresh"), "/clear".to_owned())));
    assert!(titles(&drawn.state, "new channel").contains(&("New channel".to_owned(), String::new())));

    let mut stage = project(Look::dark());
    let now = stage.now;
    let main = stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone();
    stage.hear(Update::Session(Box::new(types::Session { agent: Some("build".into()), ..main })));
    stage.hear(Update::Session(Box::new(beside("ses_late", now))));
    let main = |s: &Window| channels::channels(s, &home).main;
    assert_eq!(main(&stage).as_deref(), Some("ses_late"));
    let mut drawn = menu_of(stage, "ses_late");
    assert!(drawn.find("menu-afresh").is_none());
    click(&mut drawn, "menu-put");
    settle(&mut drawn);
    assert_eq!(main(&drawn.state).as_deref(), Some(LIGHTHOUSE_COORDINATOR));
    assert!(channels::channels(&drawn.state, &home).away.contains(&"ses_late".to_owned()));
}

/// An agent can make as many as it likes, and a question of another one must stay in sight.
#[test]
fn many_tasks_that_one_agent_proposes_stand_in_one_row_below_what_somebody_waits_for() {
    let number = |drawn: &Runtime<Window>| {
        let digits = says(drawn, "Home:").concat().chars().filter(char::is_ascii_digit).collect::<String>();
        digits.parse::<usize>().unwrap()
    };
    let mut few = drawn_in(start(Look::dark()), (1300.0, 3000.0));
    settle(&mut few);
    let before = number(&few);
    for (count, rows) in [(3, 3), (4, 1), (100, 1)] {
        let mut stage = start(Look::dark());
        crate::scenes::proposes(&mut stage, count);
        let all = waits::all(&stage);
        assert_eq!(all.len(), before + rows, "{count}");
        assert!(matches!(all.last(), Some(waits::Waiting::Proposals(..))) == (rows == 1), "{count}");
        assert!(matches!(all.first(), Some(waits::Waiting::Request(_))), "{count}");
        let mut drawn = drawn_in(stage, (1300.0, 3000.0));
        settle(&mut drawn);
        assert_eq!(number(&drawn), before + rows, "{count}");
        // They aren't in the list of tasks a second time, also when somebody unfolds the row.
        let row = drawn.elements().into_iter().find_map(|one| one.key.filter(|key| key.starts_with("proposals-")));
        assert_eq!(row.is_some(), rows == 1, "{count}");
        if let Some(row) = row {
            click(&mut drawn, &row);
            settle(&mut drawn);
        }
        assert!(drawn.find("start-task_proposed_000").is_some(), "{count}");
        for at in 0..count.min(4) {
            assert!(drawn.find(&format!("task-task_proposed_{at:03}")).is_none(), "{at} of {count}");
        }
    }
}

#[test]
fn what_an_agent_proposes_comes_last_and_counts_for_its_project() {
    // What the user wrote in a conversation that was deleted is listed behind the tasks.
    let mut stage = start(Look::dark());
    stage.drafts.push(types::Draft {
        session: "ses_instead".into(),
        directory: folder("Garden"),
        words: Some("Plant the roses".into()),
        unsent: false,
        was_in: Some(types::Deleted { name: Some("rose-bed".into()) }),
        replaces: true,
        afresh: false,
    });
    crate::scenes::proposes(&mut stage, 2);
    let all = waits::all(&stage);
    assert!(matches!(all[all.len() - 2..], [waits::Waiting::Word(..), waits::Waiting::Word(..)]));

    // The same agent proposes for two projects.
    let mut stage = start(Look::dark());
    let needs = |s: &Window, home: &str| doing::sums(s, &doing::goings(s))[&folder(home)].waits;
    let before = ["Lighthouse", "Garden"].map(|home| needs(&stage, home));
    crate::scenes::proposes(&mut stage, 8);
    let garden = stage.store.records.iter().find_map(|record| match &record.content {
        tracker::Content::Project(project) if project.directory == folder("Garden") => Some(record.id.clone()),
        _ => None,
    });
    for at in 4..8 {
        let mut record = stage.store.records.get(&format!("task_proposed_{at:03}")).unwrap().clone();
        let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is one") };
        task.project = garden.clone().unwrap();
        (record.revision, record.changed_from) = (2, Some(1));
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
    let all = waits::all(&stage).into_iter();
    let groups: Vec<usize> = all
        .filter_map(|one| match one {
            waits::Waiting::Proposals(_, tasks) => Some(tasks.len()),
            _ => None,
        })
        .collect();
    assert_eq!(groups, [4, 4]);
    assert_eq!(["Lighthouse", "Garden"].map(|home| needs(&stage, home)), before.map(|count| count + 1));
}

#[test]
fn all_that_one_agent_proposes_is_rejected_at_once_and_nothing_that_is_gone() {
    let mut stage = start(Look::dark());
    crate::scenes::proposes(&mut stage, 5);
    let mut drawn = drawn_in(stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let words = words(&mut drawn);
    assert!(words.contains("#land proposes 5 tasks") && words.contains("Paint the door, part 1"), "{words}");
    let row = drawn.elements().into_iter().find_map(|one| one.key.filter(|key| key.starts_with("proposals-"))).unwrap();
    assert!(drawn.find("start-task_proposed_000").is_none());
    click(&mut drawn, &row);
    settle(&mut drawn);
    assert!((0..5).all(|at| drawn.find(&format!("start-task_proposed_00{at}")).is_some()));
    drawn.state.done.clear();
    // One is deleted between the last picture and the click.
    let gone = tracker::Update::Removed { id: "task_proposed_002".into(), revision: 7 };
    drawn.state.store.records.apply(gone);
    click(&mut drawn, &format!("reject-{row}"));
    let stopped = drawn.state.done.iter().filter_map(|done| match done {
        Done::Saved(tracker::Change::Save { id, content: tracker::Content::Task(task), .. }) => {
            Some((id.clone(), task.state))
        }
        _ => None,
    });
    let wanted = [0, 1, 3, 4].map(|at| (format!("task_proposed_00{at}"), tracker::TaskState::Failed));
    assert_eq!(stopped.collect::<Vec<_>>(), wanted);
    let by_user = |done: &&Done| matches!(done, Done::Saved(tracker::Change::Save { content: tracker::Content::Event(event), .. }) if event.what == tracker::Happened::Failed && event.who == tracker::Author::User);
    assert_eq!(drawn.state.done.iter().filter(by_user).count(), 4, "the plugin for tasks goes by these");
}

/// Within each kind the newest stays first.
#[test]
fn threads_stand_in_the_order_of_what_needs_the_user_most() {
    let mut stage = project(Look::dark());
    let names = |s: &Window| channels::channels(s, &folder("Lighthouse")).workers;
    let order = ["ses_first_room", "ses_stairs", "ses_land", "ses_night_sky"];
    assert_eq!(names(&stage), order);
    stage.hear(Update::Works { session: "ses_stairs".into(), works: true });
    let working = names(&stage)[1..].to_vec();
    assert!(working.len() == 3 && working.contains(&"ses_stairs".to_owned()), "{working:?}");
}

#[test]
fn all_finished_threads_go_to_the_archive_with_one_click_and_come_back_with_another() {
    let home = folder("Lighthouse");
    let mut stage = project(Look::dark());
    let guide = stage.store.session(GUIDE).unwrap().clone();
    let more = |id: &str, outcome| types::Session { id: id.into(), title: id.into(), outcome, ..guide.clone() };
    let [done, stopped] = [("ses_done", types::Outcome::Succeeded), ("ses_stopped", types::Outcome::Stopped)];
    let mut only_one = drawn(project(Look::dark()));
    settle(&mut only_one);
    assert!(only_one.find("archive-finished").is_none(), "its row has a button");
    for (id, outcome) in [done, stopped] {
        stage.hear(Update::Session(Box::new(more(id, Some(outcome)))));
    }
    // The open one goes too, and then the channel that it belongs to is there.
    stage.place = Place::Session(GUIDE.into());
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let workers = |drawn: &Runtime<Window>| channels::channels(&drawn.state, &home).workers;
    let (all, before) = (workers(&drawn), drawn.state.part.kept.settled.clone());
    click(&mut drawn, "archive-finished");
    settle(&mut drawn);
    let left: Vec<String> = all.iter().filter(|id| ![GUIDE, "ses_done"].contains(&&***id)).cloned().collect();
    assert_eq!((workers(&drawn), left.len()), (left, 5));
    assert_eq!(drawn.state.place, Place::Session(LIGHTHOUSE_COORDINATOR.into()));
    assert!(words(&mut drawn).contains("2 finished threads are in the archive"));
    let undo = undo_archived(&drawn).pop().unwrap();
    click(&mut drawn, &undo);
    settle(&mut drawn);
    assert_eq!((workers(&drawn), &drawn.state.part.kept.settled), (all, &before));
}

/// The buttons that take an archiving back, in their order on screen.
fn undo_archived(drawn: &Runtime<Window>) -> Vec<String> {
    let keys = drawn.elements().into_iter().filter_map(|element| element.key);
    keys.filter(|key| key.starts_with("undo-archived")).collect()
}

/// The task of `session` ends in `state`, and its last turn ended well.
fn task_ended(stage: &mut Window, id: &str, session: &str, state: tracker::TaskState) {
    let mut record = stage.store.records.get("task_next_0").unwrap().clone();
    let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
    (task.state, task.session) = (state, Some(session.into()));
    (record.id, record.made.at, record.changed.at) = (id.into(), stage.now, stage.now);
    stage.hear_tracker(tracker::Update::Record(Box::new(record)));
}

/// "Ended without a result" is a good end of the last turn, and still no good end of the task.
#[test]
fn a_thread_whose_task_failed_or_was_stopped_is_not_finished() {
    use tracker::TaskState::{Done as Finished, Failed};
    let home = folder("Lighthouse");
    let mut stage = Window { place: Place::Session(LIGHTHOUSE_COORDINATOR.into()), ..start(Look::dark()) };
    let guide = stage.store.session(GUIDE).unwrap().clone();
    for (id, state) in [
        ("ses_good", Finished),
        ("ses_fine", Finished),
        ("ses_failed", Failed),
        ("ses_stopped", Failed),
        ("ses_again", Failed),
    ] {
        let outcome = Some(types::Outcome::Succeeded);
        let info = types::Session { id: id.into(), title: id.into(), outcome, ..guide.clone() };
        stage.hear(Update::Session(Box::new(info)));
        task_ended(&mut stage, &format!("task_{id}"), id, state);
    }
    // A later task of the same thread went well.
    stage.now += 1;
    task_ended(&mut stage, "task_a_later_one", "ses_again", Finished);
    stage.hear_tracker(tracker::Update::Record(Box::new(sample::stopped("task_ses_stopped"))));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let says = |id: &str| doing::words(&drawn.state, id).1;
    let said = ["ses_good", "ses_failed", "ses_stopped", "ses_again"].map(says);
    assert_eq!(said, ["done", "failed", "stopped", "done"]);
    let workers = |drawn: &Runtime<Window>| channels::channels(&drawn.state, &home).workers;
    let at = |id: &str| workers(&drawn).iter().position(|other| other == id).unwrap();
    assert!(at("ses_failed") < at("ses_land"), "before what is working: {:?}", workers(&drawn));
    assert!(at("ses_stopped") > at("ses_land"));
    click(&mut drawn, "archive-finished");
    settle(&mut drawn);
    let left = workers(&drawn);
    let left =
        ["ses_good", "ses_fine", "ses_again", "ses_failed", "ses_stopped"].map(|id| left.iter().any(|one| one == id));
    assert_eq!(left, [false, false, false, true, true]);
    // Written to again, it works, whatever became of its task.
    drawn.update(|s, _| s.hear(Update::Works { session: "ses_failed".into(), works: true }));
    settle(&mut drawn);
    assert_eq!(doing::words(&drawn.state, "ses_failed").1, "working");
    drawn.update(|s, _| s.hear(Update::Works { session: "ses_failed".into(), works: false }));
    settle(&mut drawn);
    assert_eq!(doing::words(&drawn.state, "ses_failed").1, "failed");
}

#[test]
fn each_archiving_can_be_taken_back_on_its_own() {
    let mut stage = with_done(Look::dark());
    let guide = stage.store.session(GUIDE).unwrap().clone();
    let other = types::Session { id: "ses_other".into(), title: "other".into(), ..guide };
    stage.hear(Update::Session(Box::new(other)));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let away = |drawn: &Runtime<Window>| {
        let away = channels::channels(&drawn.state, &folder("Lighthouse")).away;
        [GUIDE, "ses_other"].map(|id| away.iter().any(|one| one == id))
    };
    for id in [GUIDE, "ses_other"] {
        click(&mut drawn, &format!("put-{id}"));
        settle(&mut drawn);
    }
    assert_eq!((away(&drawn), undo_archived(&drawn).len()), ([true, true], 2));
    click(&mut drawn, &format!("undo-archived-{GUIDE}"));
    settle(&mut drawn);
    assert_eq!(away(&drawn), [false, true]);
}

/// The row is drawn anew with each frame, so what came a moment ago is among what the click is about.
#[test]
fn a_click_on_reject_all_leaves_what_has_just_come_or_changed() {
    let id = |at: usize| format!("task_proposed_{at:03}");
    for (comes, new) in [(true, 1), (false, 1), (true, 4), (false, 4)] {
        let mut stage = start(Look::dark());
        crate::scenes::proposes(&mut stage, 5 + new);
        let mut late: Vec<_> = (5..5 + new).map(|at| stage.store.records.get(&id(at)).unwrap().clone()).collect();
        for record in late.iter_mut() {
            if comes {
                stage.hear_tracker(tracker::Update::Removed { id: record.id.clone(), revision: 2 });
            }
            record.revision = 3;
            let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
            task.goal = "Tear the lighthouse down".into();
        }
        let mut drawn = drawn_in(stage, (1300.0, 3000.0));
        settle(&mut drawn);
        let mut keys = drawn.elements().into_iter().filter_map(|one| one.key);
        let button = keys.find(|key| key.starts_with("reject-proposals-")).unwrap();
        drawn.update(move |s, _| {
            late.into_iter().for_each(|record| s.hear_tracker(tracker::Update::Record(Box::new(record))));
        });
        drawn.frame(1.0 / 60.0);
        drawn.state.done.clear();
        click(&mut drawn, &button);
        let rejected = |s: &Window| {
            let tasks = s.done.iter().filter_map(|done| match done {
                Done::Saved(tracker::Change::Save { id, content: tracker::Content::Task(_), .. }) => Some(id.clone()),
                _ => None,
            });
            tasks.collect::<Vec<_>>()
        };
        assert_eq!(rejected(&drawn.state), (0..5).map(id).collect::<Vec<_>>(), "comes: {comes}, {new}");
        assert_eq!(drawn.state.done.len(), 2 * 5, "no word of the user about the new ones");
        if new == 1 {
            // It is alone now, and has a card of its own.
            assert!(drawn.find("start-task_proposed_005").is_some() && drawn.find(&button).is_none());
            continue;
        }
        assert!(words(&mut drawn).contains("it had just changed, click again"), "comes: {comes}");
        // Somebody read them by now.
        settle(&mut drawn);
        drawn.state.done.clear();
        click(&mut drawn, &button);
        assert_eq!(rejected(&drawn.state), (5..9).map(id).collect::<Vec<_>>(), "comes: {comes}");
    }
}

/// The user agreed to it once, and its Worker waits.
#[test]
fn a_task_that_somebody_works_on_is_not_among_the_proposals() {
    let mut stage = start(Look::dark());
    crate::scenes::proposes(&mut stage, 5);
    let mut held = stage.store.records.get("task_proposed_002").unwrap().clone();
    held.revision = 2;
    let tracker::Content::Task(task) = &mut held.content else { unreachable!("it is a task") };
    task.session = Some(GUIDE.into());
    let mut asks = sample::asks("task_proposed_002", GUIDE);
    asks.id = "event_held".into();
    let tracker::Content::Event(event) = &mut asks.content else { unreachable!("it is an event") };
    event.asks = Some(tracker::Asks::GoOn);
    for record in [held, asks] {
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
    let all = waits::all(&stage);
    let Some(waits::Waiting::Proposals(_, tasks)) = all.last() else { panic!("four are left") };
    assert_eq!(tasks.len(), 4);
    let alone =
        |one: &waits::Waiting| matches!(one, waits::Waiting::Word(record, _) if record.id == "task_proposed_002");
    assert!(all.iter().any(alone));
}

/// A request is often here before the lists are. No wrong name stands there then, and the row doesn't jump when the right one
/// comes.
#[test]
fn a_request_says_no_wrong_project_or_channel_while_they_are_not_known() {
    use crate::scenes::{EARLY, early};
    const ROW: &str = "waits-req_early";
    let row = |drawn: &mut Runtime<Window>| {
        let [_, y, _, height] = drawn.presented(ROW).unwrap().0;
        let label = drawn.elements().into_iter().find(|one| one.key.as_deref() == Some(ROW)).unwrap().label.unwrap();
        (label, y, height)
    };
    // Where the words of the rows stand.
    let stand = |drawn: &Runtime<Window>| {
        let words = drawn
            .elements()
            .into_iter()
            .filter(|one| one.text.as_deref() == Some("Wants to run: git push origin lamp"));
        words.map(|one| one.rect).collect::<Vec<_>>()
    };
    let wrong = |said: &str| said.contains("New channel") || said.contains("A project");
    let known = |stage: &Window| {
        let land = stage.store.session("ses_land").unwrap().clone();
        Update::Session(Box::new(types::Session { id: EARLY.into(), title: "lantern".into(), ..land }))
    };

    let mut drawn = drawn_in(early(Look::dark()), (1300.0, 3000.0));
    (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let (label, y, height) = row(&mut drawn);
    assert!(label.starts_with("Wants to run") && !label.contains('#'), "what it asks is there at once: {label}");
    let before = stand(&drawn);
    assert_eq!(before.len(), 2);
    let update = known(&drawn.state);
    drawn.update(move |s, _| s.hear(update));
    settle(&mut drawn);
    assert_eq!(row(&mut drawn), (format!("{label} Lighthouse  #lantern"), y, height));
    assert_eq!(stand(&drawn), before, "nothing jumps");

    // Nobody says it, so what is known stands there after a while, and nobody has to touch the window for that.
    let mut drawn = drawn_in(early(Look::dark()), (1300.0, 3000.0));
    (0..200).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert_eq!(row(&mut drawn), (label.clone(), y, height));
    let wakes = drawn.wake_deadline().expect("a resting window looks again");
    assert!(wakes <= drawn.state.clock + 1.0, "{wakes} {}", drawn.state.clock);
    (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert_eq!(row(&mut drawn), (format!("{label} Its project isn't known"), y, height));
    assert!(!wrong(&words(&mut drawn)));
    click(&mut drawn, ROW);
    assert_eq!(drawn.state.place, Place::Request("req_early".into()));
}

/// Only a request whose conversation is unknown waits for a name, from its first moment on.
#[test]
fn what_is_known_of_a_conversation_stands_there_at_once() {
    use crate::whence::{Whence, session};
    let mut stage = crate::scenes::early(Look::dark());
    assert!(matches!(session(&stage, crate::scenes::EARLY), Whence::Loading), "the window hasn't looked yet");
    let land = stage.store.session("ses_land").unwrap().clone();
    let checkout = types::Checkout::Unknown;
    let info = types::Session {
        id: "ses_copy".into(),
        title: "copy".into(),
        parent: None,
        checkout,
        directory: "/copy".into(),
        ..land
    };
    stage.hear(Update::Session(Box::new(info)));
    assert!(matches!(session(&stage, "ses_copy"), Whence::From(None, Some(name)) if name == "#copy"));
}

/// Neither a request without a conversation nor a duel takes a folder for a project while the projects aren't listed.
#[test]
fn a_folder_that_is_not_listed_waits_for_the_list() {
    use crate::whence::{Whence, folder};
    let mut stage = start(Look::dark());
    stage.part.unlisted = true;
    assert!(matches!(folder(&stage, Some("/elsewhere/deep"), None), Whence::Loading));
    let known = sample::folder("Lighthouse");
    assert!(matches!(folder(&stage, Some(&known), None), Whence::From(Some(_), None)));
    stage.part.unlisted = false;
    assert!(matches!(folder(&stage, Some("/elsewhere/deep"), None), Whence::From(Some("/elsewhere/deep"), None)));
}

/// The conversation of its agent isn't there, but the task says which project it belongs to.
#[test]
fn a_question_about_a_task_says_the_project_of_the_task() {
    use crate::whence::{Whence, task};
    let mut drawn = drawn_in(start(Look::dark()), (1300.0, 3000.0));
    let mut record = drawn.state.store.records.get("task_next_0").unwrap().clone();
    let tracker::Content::Task(of) = &mut record.content else { unreachable!("it is a task") };
    (of.state, of.session) = (tracker::TaskState::NeedsUser, Some("ses_nowhere".into()));
    record.revision += 1;
    let shown = record.clone();
    drawn.update(move |s, _| s.hear_tracker(tracker::Update::Record(Box::new(shown))));
    (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    assert!(matches!(task(&drawn.state, &record, "ses_nowhere"), Whence::Loading));
    (0..300).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    let home = folder("Lighthouse");
    assert!(matches!(task(&drawn.state, &record, "ses_nowhere"), Whence::From(Some(at), None) if at == home));
    let row = drawn.elements().into_iter().find(|one| one.key.as_deref() == Some("waits-task_next_0")).unwrap();
    assert!(row.label.unwrap().ends_with("Lighthouse"));
}

/// Before the projects are listed, a folder inside one looks like a project of its own.
#[test]
fn a_request_does_not_take_a_folder_for_a_project_before_the_projects_are_listed() {
    let label = |listed: bool, frames: usize| {
        let mut stage = start(Look::dark());
        let land = stage.store.session("ses_land").unwrap().clone();
        let directory = "/elsewhere/deep".to_owned();
        let info = types::Session {
            id: "ses_deep".into(),
            title: "deep".into(),
            parent: None,
            project: None,
            directory,
            checkout: types::Checkout::Own,
            ..land
        };
        stage.store.apply(Update::Session(Box::new(info)));
        stage.store.apply(Update::Asked(types::Request {
            id: "req_deep".into(),
            session: Some("ses_deep".into()),
            ..types::recordings::approval()
        }));
        stage.part.unlisted = !listed;
        let mut drawn = drawn_in(stage, (1300.0, 3000.0));
        (0..frames).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        let mut elements = drawn.elements().into_iter();
        elements.find(|one| one.key.as_deref() == Some("waits-req_deep")).unwrap().label.unwrap()
    };
    assert!(label(true, 1).ends_with("deep  #deep"), "{}", label(true, 1));
    assert!(!label(false, 60).contains("deep"));
    assert!(label(false, 300).ends_with("deep  #deep"));
}

#[test]
fn a_name_that_is_cut_is_whole_under_the_pointer() {
    let long = "Draw the stairs of the lighthouse again, with a rail on both sides";
    let mut stage = project(Look::dark());
    let renamed = titled(&stage, "ses_land", long);
    stage.hear(renamed);
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let help: Vec<String> = drawn.elements().into_iter().filter_map(|element| element.help).collect();
    assert!(help.iter().any(|words| words == long), "{help:?}");
    assert!(!help.iter().any(|words| words == "night-sky"), "it is whole already");
}

#[test]
fn a_finished_thread_is_archived_restored_and_returns_when_something_happens() {
    let home = folder("Lighthouse");
    let away = |s: &Window| channels::channels(s, &home).away.contains(&"ses_player_guide".to_owned());
    let mut drawn = drawn(with_done(Look::dark()));
    assert!(!away(&drawn.state));
    assert!(drawn.find("put-ses_land").is_none(), "one that is working can't be archived");
    // Undo also where the user never archived anything.
    click(&mut drawn, "put-ses_player_guide");
    settle(&mut drawn);
    assert!(away(&drawn.state));
    click(&mut drawn, "undo-archived-ses_player_guide");
    settle(&mut drawn);
    assert!(!away(&drawn.state) && drawn.state.part.kept.settled.is_empty());
    click(&mut drawn, "put-ses_player_guide");
    settle(&mut drawn);
    assert!(away(&drawn.state));
    assert!(drawn.find("channel-ses_player_guide").is_none());
    click(&mut drawn, "section-away");
    settle(&mut drawn);
    click(&mut drawn, "put-ses_player_guide");
    assert!(!away(&drawn.state));

    // Whoever hits it by mistake takes it back.
    settle(&mut drawn);
    let before = drawn.state.part.kept.settled.clone();
    click(&mut drawn, "put-ses_player_guide");
    settle(&mut drawn);
    assert!(away(&drawn.state) && words(&mut drawn).contains("#player-guide is in the archive"));
    click(&mut drawn, "undo-archived-ses_player_guide");
    settle(&mut drawn);
    assert!(!away(&drawn.state) && !words(&mut drawn).contains("is in the archive"));
    assert_eq!(drawn.state.part.kept.settled, before);

    // Archived again, it comes back by itself once it has worked.
    let mut stage = drawn.state;
    channels::put(&mut stage, "ses_player_guide", true, &mut Tx::default());
    assert!(away(&stage));
    let guide = stage.store.session("ses_player_guide").unwrap().clone();
    stage.hear(Update::Works { session: guide.id.clone(), works: true });
    assert!(!away(&stage));
    stage.hear(Update::Works { session: guide.id.clone(), works: false });
    stage.hear(Update::Session(Box::new(types::Session { idle: guide.idle.map(|idle| idle + 1), ..guide })));
    assert!(!away(&stage), "it has something new to say");
    // Nobody has to archive what has been quiet for long.
    stage.now += 2 * bits::DAY;
    poll(&mut stage, &mut Tx::default());
    stage.place = Place::Session("ses_player_guide".into());
    poll(&mut stage, &mut Tx::default());
    assert!(away(&stage), "it was read and is old");
}

#[test]
fn chat_and_display_swap_and_a_click_in_the_middle_turns_them_around() {
    for less in [false, true] {
        let mut drawn = drawn(project(Look::dark()));
        drawn.set_system_reduced_motion(less);
        settle(&mut drawn);
        let place = |drawn: &mut Runtime<Window>| {
            (drawn.find("chat-column").unwrap().0, drawn.find("display-column").unwrap().0)
        };
        let before = place(&mut drawn);
        assert!(before.0 < before.1);
        click(&mut drawn, "swap");
        (0..5).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        let middle = place(&mut drawn).0;
        // Less motion puts both there at once.
        assert!(middle > before.0 + 5.0 && (less || middle < before.1), "{middle}, with less motion: {less}");
        click(&mut drawn, "swap");
        assert!(!drawn.state.part.kept.swapped, "the button works while both glide");
        settle(&mut drawn);
        assert_eq!(place(&mut drawn), before);
        ctrl(&mut drawn, '\\');
        settle(&mut drawn);
        let after = place(&mut drawn);
        assert!(after.0 > after.1);
    }
}

#[test]
fn the_line_between_chat_and_display_can_be_moved() {
    let mut drawn = drawn(project(Look::dark()));
    let (x, y) = drawn.find("divider").unwrap();
    drawn.pointer_down(x, y);
    drawn.pointer_move(x + 60.0, y);
    drawn.pointer_move(x + 120.0, y);
    drawn.pointer_up(x + 120.0, y);
    settle(&mut drawn);
    assert!((drawn.find("divider").unwrap().0 - x - 120.0).abs() < 2.0);
    assert!(drawn.state.part.kept.share.is_some() && drawn.state.part.share.is_none());
}

#[test]
fn f6_goes_from_area_to_area_and_arrows_move_within() {
    let mut drawn = drawn(project(Look::dark()));
    let at = |drawn: &mut Runtime<Window>| {
        let mut at = String::new();
        drawn.update(|_, tx| at = tx.focused().unwrap_or_default().to_owned());
        at
    };
    let f6 = |drawn: &mut Runtime<Window>, shift| press(drawn, Key::Function(6), Mods { shift, ..Mods::NONE });
    f6(&mut drawn, false);
    assert!(at(&mut drawn).ends_with("project-/work/lighthouse"), "{}", at(&mut drawn));
    press(&mut drawn, Key::Down, Mods::NONE);
    assert!(at(&mut drawn).ends_with("folder-1"), "{}", at(&mut drawn));
    f6(&mut drawn, false);
    assert!(at(&mut drawn).ends_with(&format!("channel-{LIGHTHOUSE_COORDINATOR}")), "{}", at(&mut drawn));
    f6(&mut drawn, false);
    assert!(at(&mut drawn).ends_with("text-box"), "{}", at(&mut drawn));
    f6(&mut drawn, true);
    f6(&mut drawn, true);
    assert_eq!(at(&mut drawn), "folder-1", "the keyboard comes back to where it was");
    press(&mut drawn, Key::Down, Mods { alt: true, ..Mods::NONE });
    let next = channels::channels(&drawn.state, &folder("Lighthouse")).workers[0].clone();
    assert_eq!(drawn.state.done, [Done::Went(Place::Session(next))]);
}

#[test]
fn the_palette_runs_what_is_picked_with_the_keyboard() {
    let mut drawn = drawn(project(Look::dark()));
    ctrl(&mut drawn, 'k');
    write(&mut drawn, "swap");
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert!(drawn.state.part.kept.swapped && drawn.state.part.finder.is_none());
    ctrl(&mut drawn, 'k');
    write(&mut drawn, "garden");
    // The project comes first, because its name begins with the word, and its channel after it.
    press(&mut drawn, Key::Down, Mods::NONE);
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_garden".into()))], "the second, not the first");
    ctrl(&mut drawn, 'k');
    press(&mut drawn, Key::Escape, Mods::NONE);
    assert!(drawn.state.part.finder.is_none());
}

#[test]
fn every_command_does_what_its_button_does() {
    let mut stage = project(Look::dark());
    let here = LIGHTHOUSE_COORDINATOR.to_owned();
    let act = |s: &mut Window, words: &str| {
        let found = finder::found(s, Mode::Commands, words).remove(0);
        finder::run(s, found.act, &mut Tx::default());
        s.done.pop()
    };
    let ran = |id: &str| Some(Done::Inserted(here.clone(), host::Insert::Text(format!("/{id}"))));
    assert_eq!(act(&mut stage, "/compact"), ran("compact"));
    assert_eq!(act(&mut stage, "/model"), ran("model"));
    assert_eq!(act(&mut stage, "reviews changed"), ran("review"), "by what it does, too");
    assert_eq!(act(&mut stage, "/usage"), Some(Done::Went(Place::Usage)));
    let twice = finder::found(&stage, Mode::Commands, "/usage");
    assert_eq!(twice.iter().filter(|found| found.title != "Usage" && found.title == "/usage").count(), 0);
}

#[test]
fn the_search_finds_messages_channels_and_what_happened() {
    let mut stage = start(Look::dark());
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    stage.done.clear();
    let found = |s: &Window, words: &str| -> Vec<String> {
        finder::found(s, Mode::Search, words).into_iter().map(|found| found.title).collect()
    };
    assert!(found(&stage, "night-sky").contains(&"#night-sky".to_owned()));
    assert!(found(&stage, "gulls roof").contains(&"Let the gulls land on the roof".to_owned()));
    assert!(found(&stage, "nothing says this").is_empty());
    let mut drawn = drawn(stage);
    ctrl(&mut drawn, 'f');
    write(&mut drawn, "write a guide for the first");
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done, [Done::Went(Place::Message(sample::first_message()))]);
    assert_eq!(drawn.state.kept["marks"], "write a guide for the first", "it is marked there");
    // A message that was deleted isn't found, and a corrected one by its new words.
    let edit = |text: Option<&str>| {
        let edit = tracker::Edit { on: sample::first_message(), text: text.map(str::to_owned) };
        let record = tracker::sample("edit_1", tracker::Author::User, 1, tracker::Content::Edit(edit));
        tracker::Update::Record(Box::new(record))
    };
    let mut stage = drawn.state;
    stage.hear_tracker(edit(Some("Paint the boat")));
    assert_eq!(found(&stage, "paint the boat").len(), 1);
    let before = "Write a guide for the first room.".to_owned();
    assert!(!found(&stage, "write a guide").contains(&before));
    stage.hear_tracker(edit(None));
    assert!(found(&stage, "paint the boat").is_empty());
    // The agent gets the id of a thread, and the user reads its name.
    stage.hear_tracker(edit(Some("Ask #first-room (session ses_first_room) to paint")));
    assert_eq!(found(&stage, "first-room to paint"), ["Ask #first-room to paint"]);
    stage.place = Place::Home;
    let home = words(&mut list(List::Bookmarks, stage));
    assert!(home.contains("Ask #first-room to paint") && !home.contains("ses_first_room"), "{home}");
}

/// The list ends after some rows, so one of a thousand channels has to stand at its beginning.
#[test]
fn the_search_shows_the_channel_with_just_that_name_first() {
    let mut stage = start(Look::dark());
    let one = stage.store.session(LIGHTHOUSE_COORDINATOR).expect("the sample has it").clone();
    for at in 0..1_000 {
        let info = types::Session { id: format!("ses_old_{at}"), title: format!("Boat {at}"), ..one.clone() };
        stage.hear(Update::Session(Box::new(info)));
    }
    for words in ["boat 12", "#Boat 12"] {
        let found = finder::found(&stage, Mode::Commands, words);
        let titles: Vec<&str> = found.iter().map(|found| &*found.title).collect();
        assert_eq!(titles[0], "#Boat 12");
        assert!(titles[1..=10].iter().all(|title| title.starts_with("#Boat 12")), "{titles:?}");
    }
}

#[test]
fn a_folder_becomes_a_project_by_its_whole_path() {
    let mut drawn = drawn(project(Look::dark()));
    click(&mut drawn, "add-project");
    write(&mut drawn, "notes");
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert!(words(&mut drawn).contains("There is no folder"), "{}", words(&mut drawn));
    let mut drawn = self::drawn(drawn.state);
    let mut enter = |typed: String| {
        drawn.update(|s, tx| {
            finder::open(s, Mode::Folder, tx);
            finder::write(s, &typed);
        });
        drawn.frame(0.1);
        press(&mut drawn, Key::Enter, Mods::NONE);
        (words(&mut drawn), drawn.state.done.clone())
    };
    // One that isn't there would become a project in which nothing works.
    let here = env!("CARGO_MANIFEST_DIR");
    for (typed, why) in [("nope", "There is no folder"), ("Cargo.toml", "it isn't a folder")] {
        let (said, done) = enter(format!("{here}/{typed}"));
        assert!(said.contains(why) && done.is_empty(), "{said}");
    }
    let (_, done) = enter(format!("{here}/src/../src/"));
    assert_eq!(done, [Done::Went(Place::New(format!("{here}/src")))]);
}

fn nobody_knows(s: &Window, _: &mut rune::Cx<Window>) -> rune::El {
    view_page(s, Places::default()).w_full().h_full()
}

fn without_provider(s: &Window, _: &mut rune::Cx<Window>) -> rune::El {
    view_page(s, Places { provider: Provider::Missing, ..Places::default() }).w_full().h_full()
}

fn with_provider(s: &Window, _: &mut rune::Cx<Window>) -> rune::El {
    view_page(s, Places { provider: Provider::Connected, ..Places::default() }).w_full().h_full()
}

#[test]
fn home_shows_the_first_steps_until_somebody_wrote() {
    let begin = || {
        let mut stage: Window = host::Stage::new(State::default(), Look::dark(), &[], Place::Home);
        stage.store.waits = types::Waits::Known;
        stage
    };
    let mut drawn = drawn(begin());
    let said = words(&mut drawn);
    assert!(said.contains("First steps") && said.contains("Write to an agent"), "{said}");
    assert!(
        !said.contains("Loading") && !said.contains("Nothing needs you") && !said.contains("Looking for tasks"),
        "{said}"
    );
    assert!(drawn.find("first-conversation").is_none(), "there is no project yet");
    let (x, y) = drawn.find("first-folder").unwrap();
    drawn.pointer_down(x, y);
    drawn.frame(1.0 / 60.0);
    assert!(drawn.state.part.finder.is_some(), "it acts at the press, before the page can move");

    let mut stage = begin();
    stage.store.arrange(&["/work/lamp".into()]);
    let mut drawn = self::drawn(stage);
    assert!(drawn.find("first-folder").is_none());
    click(&mut drawn, "first-conversation");
    assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::New("/work/lamp".into()))));

    // Whatever is heard in the first seconds, that button stays where it is, and nothing slips away between its press and
    // the release.
    let place = |provider: fn(&Window, &mut rune::Cx<Window>) -> rune::El, offline: bool| {
        let mut stage = begin();
        stage.store.arrange(&["/work/lamp".into()]);
        stage.store.records.offline = offline.then(|| "It isn't running.".into());
        let mut drawn = host::draw(stage, (1300.0, 900.0), provider);
        let place = drawn.presented("first-conversation").unwrap().0;
        let [x, y, w, h] = place;
        drawn.pointer_down(x + w / 2.0, y + h / 2.0);
        drawn.frame(1.0 / 60.0);
        assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::New("/work/lamp".into()))));
        place
    };
    let all = [nobody_knows, without_provider, with_provider].map(|one| [place(one, false), place(one, true)]);
    let all = all.concat();
    assert!(all.iter().all(|one| *one == all[0]), "{all:?}");

    // Connecting comes first, until one is connected.
    for (view, connected) in [
        (nobody_knows as fn(&Window, &mut rune::Cx<Window>) -> rune::El, false),
        (without_provider, false),
        (with_provider, true),
    ] {
        let mut drawn = host::draw(begin(), (1300.0, 900.0), view);
        let said = words(&mut drawn);
        let at =
            ["Connect an AI provider", "Open a folder as a project", "Write to an agent"].map(|step| said.find(step));
        assert!(at.is_sorted() && at[0].is_some(), "{said}");
        assert_eq!((drawn.find("first-provider").is_none(), said.contains("Connected")), (connected, connected));
        if !connected {
            click(&mut drawn, "first-provider");
            assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::Accounts(None))));
        }
    }

    // Only a mouse does something at the press, and only here. A finger may be about to scroll, and later a row is as ever.
    let middle = |drawn: &Runtime<Window>, key: &str| {
        let [x, y, w, h] = drawn.presented(key).unwrap().0;
        (x + w / 2.0, y + h / 2.0)
    };
    for (key, first) in [("first-conversation", true), ("waits-per_waits", false)] {
        let made = || {
            let mut stage = if first { begin() } else { start(Look::dark()) };
            if first {
                stage.store.arrange(&["/work/lamp".into()]);
            }
            stage.done.clear();
            self::drawn(stage)
        };
        let went = |drawn: &Runtime<Window>| drawn.state.done.iter().any(|done| matches!(done, Done::Went(_)));
        let mut drawn = made();
        let (x, y) = middle(&drawn, key);
        drawn.touch(1, rune::TouchPhase::Started, x, y, 0.0);
        drawn.frame(1.0 / 60.0);
        for at in 1..=10_u8 {
            drawn.touch(1, rune::TouchPhase::Moved, x, y - 6.0 * f32::from(at), 0.02 * f64::from(at));
            drawn.frame(1.0 / 60.0);
        }
        drawn.touch(1, rune::TouchPhase::Ended, x, y - 60.0, 0.3);
        drawn.frame(1.0 / 60.0);
        assert!(!went(&drawn), "a finger that scrolls: {key}");
        let mut drawn = made();
        drawn.pointer_down(x, y);
        drawn.frame(1.0 / 60.0);
        assert_eq!(went(&drawn), first, "a mouse: {key}");
    }

    // Without the tracker a task may wait, which nobody knows. That is no reason to keep the steps from a new user.
    let mut stage = begin();
    stage.store.records.offline = Some("It isn't running.".into());
    let said = words(&mut self::drawn(stage));
    let (steps, may) = (said.find("Write to an agent"), said.find("A task may need you"));
    assert!(steps.is_some() && steps < may, "{said}");

    // What waits comes first, and later it is as ever.
    let mut stage = begin();
    stage.store.waits = types::Waits::Unsure;
    let mut drawn = self::drawn(stage);
    assert!(words(&mut drawn).contains("Something may need you"));
    assert!(drawn.find("to-tasks").is_none(), "no heading over nothing");
    assert!(self::drawn(start(Look::dark())).find("to-tasks").is_some());
    assert!(!words(&mut self::drawn(start(Look::dark()))).contains("First steps"));
}

#[test]
fn a_folder_with_everything_in_it_opens_only_when_the_user_means_it() {
    let mut drawn = drawn(project(Look::dark()));
    let mut enter = |typed: &str| {
        drawn.update(|s, tx| {
            finder::open(s, Mode::Folder, tx);
            finder::write(s, typed);
        });
        drawn.frame(0.1);
        press(&mut drawn, Key::Enter, Mods::NONE);
        assert_eq!(drawn.state.done, [], "{typed}");
        words(&mut drawn)
    };
    let home = std::env::home_dir().unwrap().canonicalize().unwrap().to_str().unwrap().to_owned();
    let name = home.rsplit('/').next().unwrap();
    for typed in [home.clone(), format!("{home}/../{name}/"), "~".into(), "~/".into()] {
        assert!(enter(&typed).contains("This is your home folder"), "{typed}");
    }
    // Such as /home, and what is above that.
    for above in std::path::Path::new(&home).ancestors().skip(1) {
        assert!(enter(above.to_str().unwrap()).contains("Your home folder is in there"), "{above:?}");
    }
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done, [Done::Went(Place::New("/".into()))]);
}

#[cfg(unix)]
#[test]
fn a_folder_that_is_picked_opens_under_its_own_name() {
    let home = std::env::temp_dir().join(format!("picked-{}", std::process::id()));
    let (folder, link) = (home.join("harbor"), home.join("link"));
    std::fs::create_dir_all(&folder).unwrap();
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    let folder = folder.canonicalize().unwrap().to_str().unwrap().to_owned();
    let picked = |answers: &[Option<std::path::PathBuf>]| {
        let mut drawn = drawn(project(Look::dark()));
        click(&mut drawn, "add-project");
        for answer in answers {
            click(&mut drawn, "pick-folder");
            assert_eq!(drawn.file_dialog().expect("the window is open").0, rune::FileDialogKind::Folder);
            drawn.resolve_file_dialog(answer.clone()).unwrap();
            drawn.frame(0.1);
            assert!(!drawn.state.part.picks);
        }
        drawn.state.done
    };
    assert_eq!(picked(&[None]), [], "it was closed again");
    assert_eq!(picked(&[None, Some(link)]), [Done::Went(Place::New(folder.clone()))]);

    let mut drawn = drawn(project(Look::dark()));
    click(&mut drawn, "add-project");
    drawn.update(|s, _| finder::write(s, &folder));
    drawn.frame(0.1);
    click(&mut drawn, "pick-folder");
    drawn.resolve_file_dialog(Some(home.join("gone"))).unwrap();
    drawn.frame(0.1);
    assert!(words(&mut drawn).contains("There is no folder"));
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done, [Done::Went(Place::New(folder))], "what was typed is still there");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_night_becomes_entries_below_a_count_and_above_the_line() {
    let night = sample::night();
    let events = night.iter().filter(|record| matches!(record.content, tracker::Content::Event(_)));
    assert_eq!(events.count(), sample::EVENTS);
    let stage = start(Look::dark());
    let entries = timeline::entries(&stage);
    assert_eq!(entries.iter().map(|entry| entry.events.len()).sum::<usize>(), sample::EVENTS);
    assert!(entries.len() < sample::EVENTS / 2, "a task is one entry");
    let line = stage.now - 12 * bits::HOUR;
    let said = timeline::summary(&stage, &entries, line);
    assert!(said.contains("merged") && said.contains("failed") && said.ends_with("2 need you"), "{said}");
    // All that is new comes before what is older.
    let mut drawn = list_in(List::Happened, stage, (1300.0, 6000.0));
    settle(&mut drawn);
    while drawn.find("more-new").is_some() {
        assert!(!words(&mut drawn).contains("Before your last visit"));
        click(&mut drawn, "more-new");
        settle(&mut drawn);
    }
    let said = words(&mut drawn);
    let (new, old) = said.split_once("Before your last visit").expect("the line is between them");
    let entries = timeline::entries(&drawn.state);
    let line = timeline::line(&drawn.state);
    let goals =
        |is_new: bool| entries.iter().filter(move |entry| (entry.events.last().unwrap().at > line) == is_new).count();
    assert!(goals(true) > 0 && goals(false) > 0 && new.contains("What happened") && !old.is_empty());
}

/// Whoever opens the list looks for something, so what is older is there at once. Home itself has nothing to say then.
#[test]
fn with_nothing_new_home_is_quiet_and_the_list_has_the_earlier_ones() {
    let seen = || {
        let mut stage = asks_alone();
        becomes(&mut stage, "task_next_0", tracker::TaskState::Done);
        let now = stage.now;
        keep(&mut stage, |kept| (kept.timeline.last, kept.timeline.line) = (now, now));
        stage
    };
    let mut home = drawn_in(seen(), (1300.0, 3000.0));
    settle(&mut home);
    assert!(!words(&mut home).contains("Since you left") && home.find("to-happened").is_some());
    let mut drawn = list_in(List::Happened, seen(), (1300.0, 3000.0));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("Nothing new since you looked") && said.contains("Before your last visit"), "{said}");
    assert!(drawn.find("entry-task_next_0").is_some());
}

/// A task that asks the user, whose Worker stands under no other conversation, because the user started it on Home.
fn asks_alone() -> Window {
    let mut stage = worked_on(tracker::TaskState::NeedsUser, vec![]);
    let info = types::Session { parent: None, ..stage.store.session("ses_first_room").unwrap().clone() };
    stage.hear(Update::Session(Box::new(info)));
    let waiting: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
    waiting.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
    for (at, what) in [tracker::Happened::Started, tracker::Happened::Asked].into_iter().enumerate() {
        let event = tracker::Event {
            project: "project_lighthouse".into(),
            task: Some("task_next_0".into()),
            who: tracker::Author::Agent("ses_first_room".into()),
            what,
            text: "Which cloth may I use?".into(),
            why: None,
            asks: None,
            leads_to: None,
            at: stage.now - 10 + at as i64,
        };
        let by = tracker::Author::Agent("ses_first_room".into());
        let event = tracker::sample(&format!("event_{at}"), by, stage.now, tracker::Content::Event(event));
        stage.hear_tracker(tracker::Update::Record(Box::new(event)));
    }
    stage
}

/// "Needs you" has its question already.
#[test]
fn a_task_that_asks_is_no_news_and_not_still_going() {
    let stage = asks_alone();
    let said = timeline::summary(&stage, &timeline::entries(&stage), 0);
    assert!(!said.contains("still going"), "{said}");
    let mut drawn = list_in(List::Happened, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    assert!(drawn.find("entry-task_next_0").is_none());
    click(&mut drawn, "narrow");
    settle(&mut drawn);
    assert!(drawn.find("entry-task_next_0").is_some() && words(&mut drawn).contains(", asked: Which cloth may I use?"));
}

/// Its last message can be just "I wait."
#[test]
fn a_worker_without_a_coordinator_shows_its_question_too() {
    let mut stage = asks_alone();
    stage.place = Place::Session("ses_first_room".into());
    let mut drawn = drawn_in(stage, (1300.0, 900.0));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(drawn.find("asked-here").is_some() && said.contains("Which cloth may I use?"), "{said}");
}

/// The title says the task, so the line below it says what came out, once.
#[test]
fn an_entry_says_the_result_and_not_the_task_again() {
    let stage = crate::scenes::morning(Look::dark());
    let entries = timeline::entries(&stage);
    let duels = entries.iter().filter(|entry| entry.events.iter().any(|event| event.text.contains("Attempt")));
    assert_eq!(duels.count(), 1, "a duel is one entry");
    let failed = entries.iter().filter(|entry| entry.events[0].at > stage.now - 10 * bits::MINUTE);
    let failed: Vec<_> = failed.collect();
    let line = stage.now - 10 * bits::MINUTE;
    let said = timeline::summary(&stage, &entries, line);
    assert!(said.contains("1 failed") && !failed.is_empty(), "attempts that lost didn't fail for the user: {said}");
    let shown = words(&mut list_in(List::Happened, stage, (1300.0, 6000.0)));
    let lamp = "The lamp is twice as bright now. I left the timer as it was, because it belongs to another file. \
                Checked: I ran the tests: 14 pass.";
    for wanted in [
        lamp,
        "The schedule comes from a program that isn't in this repository.",
        "A won: heron, against wagtail and osprey.",
    ] {
        assert!(shown.lines().any(|line| line.ends_with(&format!("ed: {wanted}"))), "{wanted}: {shown}");
    }
}

/// The user is on `place` for `long` and moves the pointer. `acts`: they click there too.
fn stay(s: &mut Window, place: Place, long: types::Time, acts: bool) {
    s.place = place;
    timeline::poll(s, &mut Tx::default());
    timeline::pointed(s, (0.0, 0.0));
    timeline::pointed(s, (9.0, 9.0));
    if acts {
        timeline::touch(s);
    }
    for _ in 0..2 {
        s.now += long / 2;
        s.clock += long as f64 / 2_000.0;
    }
    timeline::poll(s, &mut Tx::default());
}

#[test]
fn the_line_moves_only_when_the_user_was_really_there() {
    let mut stage = start(Look::dark());
    let kept::Looked { last: left, line: before, .. } = stage.part.kept.timeline;
    assert_eq!(timeline::line(&stage), left, "what is new since the user left");
    // Windows that open on the page and close again, or are left for another place at once, read nothing.
    for _ in 0..3 {
        let kept = stage.part.kept.clone();
        stage.part.timeline = Default::default();
        stay(&mut stage, Place::Home, 4_000, false);
        stay(&mut stage, Place::Settings, bits::HOUR, true);
        assert_eq!(stage.part.kept, kept);
    }
    // Nor does one that nobody is at.
    stage.part.away = true;
    stay(&mut stage, Place::Home, bits::HOUR, false);
    assert_eq!(stage.part.kept.timeline.last, left);
    stage.part.away = false;

    // Someone who looks long enough was there. The line stands where they left off, now and after a short absence.
    stay(&mut stage, Place::Home, 12_000, false);
    assert_eq!(timeline::line(&stage), left);
    stay(&mut stage, Place::Settings, bits::MINUTE, true);
    stay(&mut stage, Place::Home, 12_000, true);
    assert_eq!(timeline::line(&stage), left);
    // After a long one it stands where they left off then. One touch is enough.
    let was = stage.part.kept.timeline.last;
    stay(&mut stage, Place::Settings, bits::HOUR, true);
    stay(&mut stage, Place::Home, 2_000, true);
    assert_eq!(timeline::line(&stage), was);
    assert!(was > left);

    // The oldest line of the last day is one click away.
    let mut drawn = list_in(List::Happened, stage, (1300.0, 5000.0));
    let since = format!("Since {}", bits::when(drawn.state.now, before));
    assert!(words(&mut drawn).contains(&since), "{}", words(&mut drawn));
    click(&mut drawn, "earlier");
    assert_eq!(timeline::line(&drawn.state), before);
    click(&mut drawn, "earlier");
    assert_eq!(timeline::line(&drawn.state), was);
}

#[test]
fn a_time_that_is_still_to_come_hides_nothing() {
    let looked = |last, line, lines: [(i64, i64); 1]| kept::Looked { last, line, lines: lines.into() };
    let mut ahead = looked(900, 800, [(750, 700)]);
    timeline::mend(&mut ahead, 100);
    assert_eq!(ahead, kept::Looked { last: 100, line: 0, ..Default::default() });
    let mut fine = looked(90, 80, [(75, 70)]);
    timeline::mend(&mut fine, 100);
    assert_eq!(fine, looked(90, 80, [(75, 70)]));
}

#[test]
fn the_timeline_can_be_narrowed_and_an_entry_leads_to_its_message() {
    let mut stage = start(Look::dark());
    stage.part.timeline.show_all();
    let mut drawn = list_in(List::Happened, stage, (1300.0, 3000.0));
    let count = |drawn: &mut Runtime<Window>| {
        let said = words(drawn);
        said.lines().filter(|line| line.ends_with("steps") || line.starts_with("Told #coordinator")).count()
    };
    let all = count(&mut drawn);
    assert!(drawn.find("kind-Failures").is_none());
    click(&mut drawn, "narrow");
    settle(&mut drawn);
    click(&mut drawn, "kind-Failures");
    settle(&mut drawn);
    let failures = count(&mut drawn);
    assert!(failures > 0 && failures < all, "{failures} of {all}");
    click(&mut drawn, "kind-Failures");
    click(&mut drawn, "of-project_lighthouse");
    click(&mut drawn, "kind-Messages");
    settle(&mut drawn);
    let key = "entry-event_023";
    assert!(drawn.find(key).is_some() || words(&mut drawn).contains("Told #coordinator"));
    let mut stage = drawn.state;
    let on = tracker::MessageRef { session: LIGHTHOUSE_COORDINATOR.into(), message: "msg_1".into() };
    let entries = timeline::entries(&stage);
    let told = entries.iter().flat_map(|entry| &entry.events).find(|e| e.what == tracker::Happened::Wrote).unwrap();
    assert_eq!(timeline::place_of(&stage, told), Some(Place::Message(on)));
    stage.part.timeline.query = rune::TextEdit::new("no such words");
    let mut drawn = list(List::Happened, stage);
    assert!(words(&mut drawn).contains("Nothing found."));
}

#[test]
fn home_leads_to_what_waits_and_marks_a_reminder_done() {
    let mut drawn = drawn_in(start(Look::dark()), (1300.0, 3000.0));
    click(&mut drawn, "waits-per_waits");
    assert_eq!(drawn.state.done.pop(), Some(Done::Went(Place::Request("per_waits".into()))));
    let mut stage = start(Look::dark());
    // Without the night the page is short enough for one screen.
    let few = sample::night().into_iter().filter(|record| !matches!(record.content, tracker::Content::Event(_)));
    stage.hear_tracker(tracker::Update::All(few.collect()));
    let mut drawn = drawn_in(stage, (1300.0, 3000.0));
    settle(&mut drawn);
    // Each list is one click away, and the way back is one too.
    let goes = |drawn: &mut Runtime<Window>, list: &str| {
        click(drawn, &format!("to-{list}"));
        settle(drawn);
    };
    let said = words(&mut drawn);
    for title in ["Needs you", "Projects", "Tasks", "Reports", "Bookmarks", "Reminders"] {
        assert!(said.contains(title), "{title} is missing from:\n{said}");
    }
    assert!(!said.contains("What happened") && !said.contains("Since you left"), "an empty place has no line");
    assert!(!said.contains("Overview") && !said.contains("Duels"), "nor has what others don't draw");
    goes(&mut drawn, "bookmarks");
    click(&mut drawn, "unmark-bookmark_1");
    let removed = tracker::Change::Remove { id: "bookmark_1".into(), revision: 1 };
    assert_eq!(drawn.state.done.pop(), Some(Done::Saved(removed)));
    click(&mut drawn, "home-back");
    settle(&mut drawn);
    goes(&mut drawn, "reminders");
    click(&mut drawn, "done-reminder_1");
    let Some(Done::Saved(tracker::Change::Save { content, .. })) = drawn.state.done.pop() else { panic!("not saved") };
    assert!(matches!(content, tracker::Content::Reminder(reminder) if reminder.done));
}

/// The sections of the settings in the scenes, by their names.
const SECTIONS: [&str; 5] = ["general", "agents", "projects", "notifications", "versions"];

/// Opens the section `key` of the settings with its name in the list.
fn open_section(drawn: &mut Runtime<Window>, key: &str) {
    click(drawn, &format!("to-settings-of-{key}"));
    settle(drawn);
}

#[test]
fn every_switch_on_the_settings_page_changes_its_setting() {
    let mut stage = project(Look::dark());
    turn_to(&mut stage, Place::Settings);
    stage.place = Place::Settings;
    let mut drawn = drawn_in(stage, (1300.0, 900.0));
    settle(&mut drawn);
    let keys = [
        ("general", "colors-1"),
        ("general", "less-motion"),
        ("general", "enter-1"),
        ("general", "web-links-1"),
        ("general", "file-links-1"),
        ("general", "show-work"),
        ("notifications", "notifications-2"),
        ("notifications", "notes"),
        ("notifications", "all-sounds"),
        ("agents", "stay-awake"),
        ("agents", "go-on"),
        ("agents", "rest"),
        ("versions", "updates"),
        ("projects", "notifies-/work/garden"),
    ];
    for (section, key) in keys {
        open_section(&mut drawn, section);
        let before = drawn.state.settings.clone();
        click(&mut drawn, key);
        assert_ne!(drawn.state.settings, before, "{key}");
    }
    assert!(drawn.state.done.contains(&Done::Sent(Command::GoOnAfterRestart(false))));
    assert!(drawn.state.settings.muted.contains(&folder("Garden")));
    open_section(&mut drawn, "notifications");
    click(&mut drawn, "all-sounds");
    click(&mut drawn, "sound-Merge");
    assert!(drawn.state.settings.silent.contains(&types::Sound::Merge));
    // The size is one of a list that opens.
    open_section(&mut drawn, "general");
    click(&mut drawn, "size");
    settle(&mut drawn);
    click(&mut drawn, "menu-size-4");
    assert_eq!(drawn.state.settings.size, Some(125));
    assert!(drawn.state.part.menu.is_none());
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("125%"));
}

/// The names of the settings that the page shows.
fn shown(drawn: &Runtime<Window>) -> Vec<String> {
    let all = drawn.elements();
    let lines = all.iter().filter(|one| !one.exiting).filter_map(|one| one.key.as_deref());
    lines.filter_map(|key| key.strip_prefix("setting-")).map(str::to_owned).collect()
}

fn on_settings(size: (f32, f32)) -> Runtime<Window> {
    let mut drawn = drawn_in(crate::scenes::settings(Look::dark()), size);
    settle(&mut drawn);
    drawn
}

/// With words of the page, and with those that somebody has in mind who never saw it. What is found comes from every
/// section, whichever is open.
#[test]
fn the_settings_are_found_by_many_words() {
    let mut drawn = on_settings((1300.0, 900.0));
    let all = shown(&drawn);
    let general = ["colors", "size", "less-motion", "enter", "web-links", "file-links", "show-work"];
    assert_eq!(all, general, "one section at a time");
    ctrl(&mut drawn, 'f');
    assert!(drawn.state.part.finder.is_none(), "the field of the page has the keyboard");
    for (looks_for, finds) in [
        ("dark mode", vec!["colors"]),
        ("125%", vec!["size"]),
        ("ZOOM", vec!["size"]),
        ("shorter note", vec![]),
        ("sleep", vec!["stay-awake", "rest"]),
        ("api key", vec!["accounts"]),
        ("mcp", vec!["setup"]),
        ("awake computer", vec!["stay-awake"]),
        ("gárden /work", vec!["project-/work/garden"]),
        // By an explanation that the section doesn't show, and by the heading of a group.
        ("saves power", vec!["rest"]),
        ("fade", vec!["less-motion"]),
        ("writing", vec!["enter", "web-links", "file-links"]),
    ] {
        write(&mut drawn, looks_for);
        settle(&mut drawn);
        assert_eq!(shown(&drawn), finds, "{looks_for}");
        assert_eq!(drawn.find("settings-nothing").is_some(), finds.is_empty(), "{looks_for}");
        press(&mut drawn, Key::Escape, Mods::NONE);
        settle(&mut drawn);
        assert_eq!(shown(&drawn), all, "the first Escape empties it");
    }
    // What was found says all about itself.
    write(&mut drawn, "saves power");
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("It also rests while the computer saves power."));
    press(&mut drawn, Key::Escape, Mods::NONE);
    settle(&mut drawn);
    assert!(!words(&mut drawn).contains("saves power"));
    // Whoever names a section gets all of it.
    write(&mut drawn, "versions");
    settle(&mut drawn);
    assert!(shown(&drawn).contains(&"updates".to_owned()) && !shown(&drawn).contains(&"size".to_owned()));
    press(&mut drawn, Key::Escape, Mods::NONE);
    press(&mut drawn, Key::Escape, Mods::NONE);
    write(&mut drawn, "zoom");
    settle(&mut drawn);
    assert_eq!(shown(&drawn), all, "the second Escape leaves the field");
    // The page behind a line has it, and what is typed next takes the place of what was.
    for (looks_for, finds) in [("orchard", vec!["project-/work/orchard", "accounts"]), ("zoom", vec!["size"])] {
        ctrl(&mut drawn, 'f');
        write(&mut drawn, looks_for);
        settle(&mut drawn);
        let mut shown = shown(&drawn);
        shown.sort_by_key(|key| key == "accounts");
        assert_eq!(shown, finds, "{looks_for}");
    }
    // Another page opens.
    ctrl(&mut drawn, 'f');
    write(&mut drawn, "zoom");
    drawn.update(|s, _| {
        turn_to(s, Place::Usage);
        turn_to(s, Place::Settings);
    });
    settle(&mut drawn);
    assert_eq!(shown(&drawn), all);
    // Also one that opens without a word to this one.
    ctrl(&mut drawn, 'f');
    write(&mut drawn, "orchard");
    click(&mut drawn, "open-accounts");
    drawn.update(|s, tx| {
        s.place = Place::Accounts(None);
        poll(s, tx);
        s.place = Place::Settings;
    });
    settle(&mut drawn);
    assert_eq!(shown(&drawn), all);
}

/// Enter in the search, and the heading above what was found, open the section, and Enter at that line.
#[test]
fn what_the_search_found_opens_its_section_at_that_line() {
    for size in [(1300.0, 420.0), (460.0, 420.0)] {
        let mut drawn = on_settings(size);
        ctrl(&mut drawn, 'f');
        write(&mut drawn, "locked");
        settle(&mut drawn);
        assert_eq!(shown(&drawn), ["rest"]);
        press(&mut drawn, Key::Enter, Mods::NONE);
        settle(&mut drawn);
        assert!(shown(&drawn).contains(&"stay-awake".to_owned()), "{size:?}: all of the section");
        let (_, y) = drawn.find("setting-rest").expect("it is drawn");
        assert!((0.0..420.0).contains(&y), "{size:?}: {y}");
        // Whoever came with the keyboard goes on at that line.
        let mut has = String::new();
        drawn.update(|_, tx| has = tx.focused().unwrap_or_default().to_owned());
        assert_eq!(has, "rest", "{size:?}");
        ctrl(&mut drawn, 'f');
        write(&mut drawn, "merge");
        settle(&mut drawn);
        click(&mut drawn, "all-of-notifications");
        settle(&mut drawn);
        assert!(shown(&drawn).contains(&"notifications".to_owned()), "{size:?}");
        assert!(drawn.state.part.settings_query().is_empty());
    }
}

/// What the settings had before they showed one section at a time: the key of each line, its name, and words of its
/// explanation and its choices. None of it is lost, wherever it stands now.
const BEFORE: [(&str, &str, &str); 31] = [
    ("show-work", "Show the agents' work in every chat", "a right click on a message shows the work behind it."),
    ("colors", "Colors", "Lighter dark"),
    ("size", "Size", "Of everything in the window, not only its text. As the desktop 90% 200%"),
    ("less-motion", "Less motion", "Things fade instead of moving."),
    ("enter", "Enter, while an agent is working", "Ctrl+Enter does the other one. Sends now Sends when it's done"),
    ("web-links", "Web links open", "Ctrl and a click does the other one. On the display In my browser"),
    ("file-links", "File links open", "Over the window On the display"),
    ("model", "Model for new channels", "Each project can have its own."),
    ("notifications", "Notifications", "Reminders come unless this is off. When an agent needs me Everything"),
    ("notes", "Small notes in the window", "they take the place of the system's notifications."),
    ("all-sounds", "Sounds", "On Off"),
    ("sound-Merge", "A merge", ""),
    ("sound-Question", "A question", ""),
    ("sound-Failure", "A failure", ""),
    ("sound-Finished", "A finished task", ""),
    ("sound-Message", "A message from an agent", ""),
    ("accounts", "AI providers", "connected with an API key, a subscription or Claude Code."),
    ("setup", "Environment", "Tools, secrets, variables, commands and rules for agents. For all projects."),
    ("stay-awake", "Keep the computer awake", "and a minute longer. The screen may still turn off."),
    ("go-on", "Continue after a restart", "A command that was running can run twice. starts the Coordinator."),
    ("rest", "Rest while the screen is locked", "Agents continue, and what can wait waits."),
    ("sums-up", "Sum up projects by itself", "reports while Home is open. only when you click."),
    ("set-up", "Set up", "What the app needs from this computer, and what is missing."),
    ("project-/work/lighthouse", "Lighthouse", "/work/lighthouse"),
    ("project-/work/garden", "Garden", "/work/garden"),
    ("project-/work/orchard", "Orchard", "/work/orchard"),
    ("updates", "Look for updates", "Nothing is installed by itself."),
    ("look-now", "Programs and models", "Looked"),
    ("version-Claude Code", "Claude Code", "up to date"),
    ("version-OpenCode", "OpenCode", "is out"),
    ("new-models", "New models", ""),
];

#[test]
fn every_setting_of_before_is_still_there_and_found() {
    let mut drawn = on_settings((1300.0, 900.0));
    let hits = settings::hits(&drawn.state);
    // Each line is in one section.
    let mut all = Vec::new();
    for section in SECTIONS {
        open_section(&mut drawn, section);
        all.extend(shown(&drawn));
    }
    let twice: Vec<&String> = all.iter().filter(|key| all.iter().filter(|other| other == key).count() > 1).collect();
    assert!(twice.is_empty(), "{twice:?}");
    for (key, name, says) in BEFORE {
        assert!(all.iter().any(|shown| shown == key), "{key} is on the page");
        let hit = hits.iter().find(|hit| hit.key == format!("setting-{key}")).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(hit.words, name);
        for word in settings::sought(says) {
            assert!(hit.all.contains(&word), "{key} is found by {word}");
        }
        // The palette finds it by its name, and the search on the page too.
        let found = finder::found(&drawn.state, finder::Mode::Commands, name);
        assert!(found.iter().any(|found| found.title == name), "{name}");
        ctrl(&mut drawn, 'f');
        write(&mut drawn, name);
        settle(&mut drawn);
        assert!(shown(&drawn).iter().any(|shown| shown == key), "{name}");
        // And the palette opens its section at that line.
        let to = hit.key.clone();
        drawn.update(move |s, tx| {
            settings::show(s, to.clone());
            poll(s, tx);
        });
        settle(&mut drawn);
        let (_, y) = drawn.find(&hit.key).unwrap_or_else(|| panic!("{} is drawn", hit.key));
        assert!((0.0..900.0).contains(&y), "{}: {y}", hit.key);
    }
    // Nothing is on the page that the palette doesn't find, but for what brings its own words.
    // "Usage" is a page that the palette has already, once.
    let usage = finder::found(&drawn.state, finder::Mode::Commands, "usage");
    assert_eq!(usage.iter().filter(|found| found.title == "Usage").count(), 1);
    assert!(all.iter().any(|key| key == "usage"), "the line is on the page");
    for key in all.iter().filter(|key| !["versions-refused", "own-version", "usage"].contains(&key.as_str())) {
        assert!(hits.iter().any(|hit| hit.key == format!("setting-{key}")), "{key}");
    }
}

/// What a switch costs or does when the name doesn't say it stands in sight, also for a finger, without a search. The rest
/// comes with one quiet switch, which a finger and the keyboard reach.
#[test]
fn what_a_setting_costs_is_in_sight_and_the_rest_a_click_away() {
    let in_sight = [
        ("agents", "When off, a result that arrived just then waits until a message starts the Coordinator."),
        ("agents", "A command that was running can run twice."),
        ("agents", "Agents continue, and what can wait waits."),
        ("agents", "When off, only when you click."),
        ("notifications", "Reminders come unless this is off."),
        ("notifications", "they take the place of the system's notifications."),
        ("projects", "\"Same as all projects\" is OpenCode's default now."),
    ];
    for (touch, size) in [(true, (390.0, 2000.0)), (false, (1300.0, 900.0))] {
        for (section, says) in in_sight {
            let look = if touch { Look::dark().for_touch() } else { Look::dark() };
            let mut stage = crate::scenes::settings(look);
            settings::open_at(&mut stage, Some(section));
            let mut drawn = drawn_in(stage, size);
            settle(&mut drawn);
            assert!(words(&mut drawn).contains(says), "{touch}: {says}");
        }
        // The rest: not in sight at first, so that the page is calm.
        let look = if touch { Look::dark().for_touch() } else { Look::dark() };
        let mut stage = crate::scenes::settings(look);
        settings::open_at(&mut stage, Some("agents"));
        let mut drawn = drawn_in(stage, size);
        settle(&mut drawn);
        let rest = [
            "The screen may still turn off.",
            "It also rests while the computer saves power.",
            "Each project can have its own.",
        ];
        let said = words(&mut drawn);
        assert!(!rest.iter().any(|rest| said.contains(rest)), "{touch}");
        let high = drawn.presented("settings-explain").expect("it is there").0[3];
        assert!(!touch || high >= look::size::TOUCH, "{high} for a finger");
        click(&mut drawn, "settings-explain");
        settle(&mut drawn);
        let said = words(&mut drawn);
        assert!(rest.iter().all(|rest| said.contains(rest)) && said.contains("Hide explanations"), "{touch}: {said}");
        // It holds for the other sections, and the keyboard takes it back.
        drawn.update(|s, _| settings::open_at(s, Some("general")));
        settle(&mut drawn);
        assert!(words(&mut drawn).contains("Ctrl+Enter does the other one."), "{touch}");
        drawn.update(|_, tx| tx.focus("settings-explain", true));
        press(&mut drawn, Key::Text(" ".into()), Mods::NONE);
        settle(&mut drawn);
        assert!(!words(&mut drawn).contains("Ctrl+Enter does the other one."), "{touch}");
    }
}

/// A line that is only read has nothing for the keyboard: Enter in the search opens it and leaves the keyboard free,
/// instead of asking for an element that never comes. And every other line names an element that is there.
#[test]
fn enter_on_what_was_found_asks_only_for_what_is_there() {
    let mut stage = crate::scenes::settings(Look::dark());
    turn_to(&mut stage, Place::Settings);
    stage.place = Place::Settings;
    let mut drawn = drawn_in(stage, (1300.0, 900.0));
    settle(&mut drawn);
    for (sought, line, focus) in [
        ("3.1.0", "setting-version-Claude Code", ""),
        ("chatgpt/wide", "setting-new-models", ""),
        ("keep the computer awake", "setting-stay-awake", "stay-awake"),
        ("file links", "setting-file-links", "file-links-0"),
        ("work in every chat", "setting-show-work", "show-work"),
        ("model for new channels", "setting-model", "model"),
        ("ai providers", "setting-accounts", "open-accounts"),
        ("look now", "setting-look-now", "look-now"),
    ] {
        drawn.update(|s, tx| {
            settings::look_for(s, sought);
            settings::search(s, tx);
        });
        settle(&mut drawn);
        press(&mut drawn, Key::Enter, Mods::NONE);
        settle(&mut drawn);
        assert!(drawn.find(line).is_some(), "{sought}: its line is there");
        let mut has = String::new();
        drawn.update(|_, tx| has = tx.focused().unwrap_or_default().to_owned());
        assert_eq!(has, focus, "{sought}");
        // Nothing waits for an element to come: another page leaves the keyboard alone.
        assert!(focus.is_empty() || drawn.find(focus).is_some(), "{sought}: {focus} is an element");
    }
}

/// What a line leaves out is the description of its name and of its control for a screen reader, and never their name.
#[test]
fn an_explanation_under_the_pointer_is_no_name_for_a_screen_reader() {
    let mut stage = crate::scenes::settings(Look::dark());
    settings::open_at(&mut stage, Some("general"));
    let mut drawn = drawn_in(stage, (1300.0, 900.0));
    settle(&mut drawn);
    let tree = drawn.accessibility_tree();
    let more = ["Things fade instead of moving.", "Ctrl+Enter does the other one."];
    for more in more {
        let with: Vec<_> = tree.nodes.iter().filter(|(_, node)| node.description() == Some(more)).collect();
        assert_eq!(with.len(), 2, "{more}: the name and the control have it");
        assert!(tree.nodes.iter().all(|(_, node)| node.label() != Some(more)), "{more} is nobody's name");
    }
    let said =
        |words: &str| tree.nodes.iter().any(|(_, node)| node.value() == Some(words) && node.description().is_some());
    assert!(said("Less motion") && said("Enter, while an agent is working"), "the names are read as they stand");
}

/// Without room for long headings the table has short ones, so that a line says what its list and its switch are.
#[test]
fn the_narrow_table_of_projects_names_its_columns() {
    for (touch, width, heads) in [
        // A phone has no strip of projects, which takes 69 points here.
        (true, 459.0, ["Project", "Model"]),
        (false, 700.0, ["Project", "Model"]),
        (false, 1300.0, ["Project", "Model for new channels"]),
    ] {
        let look = if touch { Look::dark().for_touch() } else { Look::dark() };
        let mut stage = crate::scenes::settings(look);
        settings::open_at(&mut stage, Some("projects"));
        let mut drawn = drawn_in(stage, (width, 1200.0));
        settle(&mut drawn);
        let all = drawn.elements();
        let at = |words: &str| {
            // The list of the sections has such a word too, before the table.
            let one = all.iter().rfind(|one| !one.exiting && one.text.as_deref() == Some(words));
            one.unwrap_or_else(|| panic!("{width}: {words} is in sight")).rect
        };
        let [project, model] = heads.map(at);
        let key = |key: &str| all.iter().find(|one| one.key.as_deref() == Some(key)).expect("it is drawn").rect;
        // The word, or a bell where it has no room.
        let tells = key("notifies-head");
        let said = words(&mut drawn);
        assert!(said.contains("Notifications"), "{width}: {said}");
        let (list, switch) = (key("model-/work/garden"), key("notifies-/work/garden"));
        assert!((model[0] - list[0]).abs() < 1.0, "{width}: the heading stands over the list");
        assert!((tells[0] + tells[2] - switch[0] - switch[2]).abs() < 1.0, "{width}: and over the switch");
        assert!(project[0] >= 0.0 && tells[0] + tells[2] <= width && model[0] + model[2] <= tells[0], "{width}");
        // The name of a project isn't cut for it.
        let name = at("Lighthouse");
        assert!(name[0] + name[2] <= list[0] && name[2] > 80.0, "{width}: {name:?}");
    }
}

/// The page and the palette are made of one list, so whatever stands on the one is in the other.
#[test]
fn the_palette_finds_each_setting_and_leads_to_it() {
    let mut drawn = on_settings((1000.0, 420.0));
    assert!(!finder::found(&drawn.state, finder::Mode::Commands, "").iter().any(|found| found.note == "General"));
    let mut found = finder::found(&drawn.state, finder::Mode::Commands, "locked");
    assert_eq!((found.len(), &*found[0].title), (1, "Rest while the screen is locked"));
    // With and without the letters of other languages, as on the page.
    for looks_for in ["żoom", "Zoom", "sound off"] {
        let found = finder::found(&drawn.state, finder::Mode::Commands, looks_for);
        assert!(found.iter().any(|found| ["Size", "Sounds"].contains(&&*found.title)), "{looks_for}");
    }
    let act = found.remove(0).act;
    let in_sight = |drawn: &Runtime<Window>| drawn.find("setting-rest").is_some_and(|(_, y)| (0.0..420.0).contains(&y));
    assert!(!in_sight(&drawn), "another section is open");
    drawn.update(move |s, tx| {
        finder::run(s, act.clone(), tx);
        poll(s, tx);
    });
    settle(&mut drawn);
    assert!(in_sight(&drawn) && drawn.state.done.contains(&Done::Went(Place::Settings)));
}

/// A narrow window has the list first, then the section in its place, and a way back. The section stays when the window
/// gets wider or narrower, and when another page was open meanwhile.
#[test]
fn one_section_is_open_and_stays_in_a_wide_and_a_narrow_window() {
    let mut drawn = on_settings((460.0, 700.0));
    assert!(shown(&drawn).is_empty() && drawn.find("settings-back").is_none(), "the list comes first");
    for section in SECTIONS {
        assert!(drawn.find(&format!("to-settings-of-{section}")).is_some(), "{section}");
    }
    open_section(&mut drawn, "agents");
    assert!(shown(&drawn).contains(&"accounts".to_owned()) && drawn.find("to-settings-of-agents").is_none());
    let mut has = String::new();
    drawn.update(|_, tx| has = tx.focused().unwrap_or_default().to_owned());
    assert_eq!(has, "settings-back", "the keyboard is where the list was");
    for wide in [1300.0, 600.0, 1000.0] {
        drawn.set_viewport((wide, 700.0), 1.0);
        settle(&mut drawn);
        assert!(shown(&drawn).contains(&"accounts".to_owned()), "{wide}");
        assert_eq!(drawn.find("settings-back").is_some(), wide < 700.0, "{wide}");
        assert_eq!(drawn.find("settings-list").is_some(), wide > 700.0, "{wide}");
    }
    drawn.update(|s, _| {
        turn_to(s, Place::Usage);
        turn_to(s, Place::Settings);
    });
    settle(&mut drawn);
    assert!(shown(&drawn).contains(&"accounts".to_owned()), "it opens where the user was last");
    drawn.set_viewport((460.0, 700.0), 1.0);
    settle(&mut drawn);
    click(&mut drawn, "settings-back");
    settle(&mut drawn);
    assert!(shown(&drawn).is_empty());
    drawn.update(|_, tx| has = tx.focused().unwrap_or_default().to_owned());
    assert_eq!(has, "to-settings-of-agents", "back on the name that led there");
    // With the keyboard alone: into the section again, and back. The window lets Enter do the same.
    press(&mut drawn, Key::Text(" ".into()), Mods::NONE);
    settle(&mut drawn);
    assert!(shown(&drawn).contains(&"accounts".to_owned()), "{:?}", shown(&drawn));
    press(&mut drawn, Key::Text(" ".into()), Mods::NONE);
    settle(&mut drawn);
    assert!(shown(&drawn).is_empty(), "the way back has the keyboard");
}

/// It is kept with the overview, and the phone has none.
#[test]
fn projects_are_summed_up_by_themselves_or_not_by_a_switch() {
    let mut stage = project(Look::dark());
    turn_to(&mut stage, Place::Settings);
    stage.place = Place::Settings;
    settings::open_at(&mut stage, Some("agents"));
    let settings = stage.settings.clone();
    let mut drawn = drawn_in(stage, (1300.0, 2400.0));
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("Sum up projects by itself"));
    for on in [false, true] {
        click(&mut drawn, "sums-up");
        assert_eq!(drawn.state.sums_up(), Some(on));
    }
    assert_eq!(drawn.state.settings, settings);
}

#[test]
fn the_button_of_the_overview_stands_beside_its_heading_and_nowhere_else() {
    let draw = |s: &Window, _: &mut rune::Cx<Window>| {
        let action = Some(rune::el().key("sum-up").size(40.0, 20.0));
        let overview = (!s.kept.contains_key("no overview")).then(|| rune::text("All of them"));
        view_page(s, Places { overview, overview_action: action, ..Places::default() })
    };
    let mut stage = project(Look::dark());
    stage.place = Place::Home;
    turn_to(&mut stage, Place::Home);
    let mut home = host::draw(stage, (1300.0, 2400.0), draw);
    assert!(home.find("sum-up").is_none(), "Home has the line that leads there");
    click(&mut home, "to-overview");
    let stage = home.state;
    let mut drawn = host::draw(stage, (1300.0, 2400.0), draw);
    let (x, y) = drawn.find("sum-up").unwrap();
    let all = drawn.elements();
    let place = |words: &str| all.iter().find(|one| one.text.as_deref() == Some(words)).unwrap().rect;
    let ([title, ..], [_, content, ..]) = (place("Overview"), place("All of them"));
    assert!(x > title && y < content, "at the right, above the content");
    drawn.state.kept.insert("no overview".into(), serde_json::Value::Null);
    let drawn = host::draw(drawn.state, (1300.0, 2400.0), draw);
    assert!(drawn.find("sum-up").is_none(), "without an overview there is nothing to sum up");
}

/// What stands below a section glides up when that is folded, and not through rows that still fade.
#[test]
fn the_rows_of_a_folded_section_are_gone_at_once() {
    let mut drawn = drawn(project(Look::dark()));
    settle(&mut drawn);
    let rows = |drawn: &Runtime<Window>| {
        let seen = drawn.elements().into_iter().filter(|one| one.opacity > 0.0).filter_map(|one| one.key);
        seen.filter(|key| key.starts_with("channel-ses")).count()
    };
    let before = rows(&drawn);
    click(&mut drawn, "section-workers");
    let folded = rows(&drawn);
    settle(&mut drawn);
    assert!(folded < before && folded == rows(&drawn), "{before}, {folded}, {}", rows(&drawn));
}

/// The bar of the strip glides from the button before to the one of the project that opens, also out of a folder.
#[test]
fn the_bar_of_the_strip_comes_from_the_button_before() {
    // Only what somebody does moves something, and the stage itself doesn't go anywhere.
    fn goes(s: &Window, cx: &mut rune::Cx<Window>) -> rune::El {
        let go = rune::el().key("go").pin(Some(400.0), Some(0.0), None, None).size(9.0, 9.0);
        let go = go.on_press(|s: &mut Window, tx: &mut Tx| {
            travel::poll(s);
            s.place = serde_json::from_value(s.kept["to"].clone()).map_or(Place::Home, Place::New);
            went(s);
            tx.instant();
        });
        rune::col().w_full().h_full().child(draw(s, cx)).child(go)
    }
    let mut stage = start(Look::dark());
    (stage.place, stage.part.travel) = (Place::Home, travel::Travel::default());
    let mut drawn = host::draw(stage, SIZE, goes);
    settle(&mut drawn);
    let bar = |drawn: &Runtime<Window>, key: &str| drawn.presented(&format!("{key}-here")).expect("it is here").0[1];
    let mut before = bar(&drawn, "to-home");
    for home in [Some("/work/lighthouse"), Some("/work/museum"), Some("/work/harbor"), None] {
        drawn.state.kept.insert("to".into(), home.into());
        click(&mut drawn, "go");
        let key = home.map_or("to-home".to_owned(), |home| format!("project-{home}"));
        let (first, slot) = (bar(&drawn, &key), drawn.presented(&key).unwrap().0);
        let place = slot[1] + (slot[3] - look::size::PROJECT) / 2.0;
        // One frame of the glide is over.
        assert!((first - before).abs() < 0.2 * (place - before).abs(), "{key}: {before}, {first}, {place}");
        settle(&mut drawn);
        before = bar(&drawn, &key);
        assert!((before - place).abs() < 1.0, "{key}: {before}, {place}");
    }
}

#[test]
fn channels_come_from_where_they_stand_in_the_list() {
    use look::motion::From;
    let mut stage = project(Look::dark());
    travel::poll(&mut stage);
    let hidden = "ses_not_listed";
    stage.hear(Update::Session(Box::new(types::Session {
        id: hidden.into(),
        parent: Some(LIGHTHOUSE_COORDINATOR.into()),
        directory: folder("Lighthouse"),
        ..Default::default()
    })));
    let all = channels::in_order(&stage, "/work/lighthouse");
    assert!(!all.iter().any(|one| one == hidden));
    let mut go = |place: Place| {
        stage.place = place;
        went(&mut stage);
        stage.part.travel.from
    };
    let at = |at: usize| Place::Session(all[at].clone());
    go(at(0));
    assert_eq!(go(at(1)), Some(From::Below));
    assert_eq!(go(at(0)), Some(From::Above));
    // A thread that the list doesn't show lies behind its conversation.
    assert_eq!(go(Place::Session(hidden.into())), Some(From::Right));
    assert_eq!(go(at(0)), Some(From::Left));
    assert_eq!(go(Place::Setup(Some("/work/lighthouse".into()))), Some(From::Right));
    assert_eq!(go(at(0)), Some(From::Left));
    assert_eq!(go(Place::New("/work/museum".into())), Some(From::Below));
    assert_eq!(go(Place::Settings), Some(From::Below));
    assert_eq!(go(Place::Accounts(None)), Some(From::Right));
    // Both lie behind the settings, side by side.
    assert_eq!(go(Place::SetUp), None);
    assert_eq!(go(Place::Home), Some(From::Above));
    // The channels of a project that was taken off the strip come like those of the others.
    go(at(0));
    list::remove(&mut stage, "/work/lighthouse", &mut Tx::default());
    stage.place = at(1);
    went(&mut stage);
    assert!(strip::lies(&stage, "/work/lighthouse").is_none());
    assert_eq!(stage.part.travel.from, Some(From::Below));
    // What comes a moment later, such as a folder that opens, comes for another reason.
    assert!(travel::now(&stage).is_some());
    stage.clock += 1.5;
    assert!(travel::now(&stage).is_none());
}

#[test]
fn a_model_is_picked_for_one_project() {
    let mut stage = project(Look::dark());
    let model = types::Model { provider: "p".into(), id: "m".into(), name: "M".into(), ..Default::default() };
    let catalog = types::Catalog { models: vec![model], ..Default::default() };
    stage.hear(Update::Catalog { directory: folder("Lighthouse"), catalog: Ok(catalog) });
    turn_to(&mut stage, Place::Settings);
    stage.place = Place::Settings;
    settings::open_at(&mut stage, Some("projects"));
    let mut drawn = drawn_in(stage, (1300.0, 2400.0));
    settle(&mut drawn);
    click(&mut drawn, "model-/work/garden");
    settle(&mut drawn);
    click(&mut drawn, "menu-model-1");
    let choice = types::ModelChoice { provider: "p".into(), id: "m".into(), effort: None };
    assert_eq!(drawn.state.settings.project_models, [(folder("Garden"), choice)].into());
    assert!(drawn.state.part.menu.is_none());
}

#[test]
fn the_usage_page_asks_for_projects_and_an_open_one_for_its_threads() {
    let mut stage = project(Look::dark());
    turn_to(&mut stage, Place::Usage);
    stage.place = Place::Usage;
    let asked = |s: &Window| s.done.iter().filter(|done| matches!(done, Done::Sent(Command::Usage { .. }))).count();
    assert_eq!(asked(&stage), 1 + sample::PROJECTS.len());
    let mut drawn = drawn(stage);
    click(&mut drawn, "usage-/work/lighthouse");
    // The Coordinator, the five Workers, and nine that ended within the week.
    assert!(asked(&drawn.state) > 1 + sample::PROJECTS.len() + 6, "{}", asked(&drawn.state));
    let ticket = drawn.state.part.usage.waiting()[0];
    let why = types::Refusal::NotSupported("Not yet.".into());
    drawn.update(|s, tx| hear(s, &Update::Refused { ticket, why: why.clone() }, tx));
    drawn.frame(0.2);
    assert!(words(&mut drawn).contains("nknown"), "it never guesses");
}

#[test]
fn a_note_opens_its_place_goes_by_itself_and_can_be_taken_back() {
    let note = |key: &str| Note {
        key: key.into(),
        title: format!("Note {key}"),
        words: "Something waits.".into(),
        mark: look::Mark::Waits,
        opens: Place::Session("ses_garden".into()),
        choices: Vec::new(),
    };
    let mut stage = project(Look::dark());
    for key in ["a", "b", "c", "d", "d"] {
        show_note(&mut stage, note(key));
    }
    let keys = |s: &Window| s.part.notes.all.iter().map(|shown| shown.note.key.clone()).collect::<String>();
    assert_eq!(keys(&stage), "bcd", "the newest three, each once");
    take_back_note(&mut stage, "c");
    assert_eq!(keys(&stage), "bd");
    let mut drawn = drawn(stage);
    click(&mut drawn, "close-note-b");
    assert!(drawn.state.done.is_empty() && keys(&drawn.state) == "d");
    settle(&mut drawn);
    click(&mut drawn, "note-d");
    assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_garden".into()))]);
    let mut stage = project(Look::dark());
    show_note(&mut stage, note("a"));
    stage.clock += 7.0;
    assert!(!poll(&mut stage, &mut Tx::default()));
    stage.clock += 2.0;
    assert!(poll(&mut stage, &mut Tx::default()) && stage.part.notes.all.is_empty());
}

#[test]
fn what_cannot_be_read_is_said_and_left_alone() {
    let mut stage = project(Look::dark());
    stage.part = State::default();
    let broken = serde_json::json!({ "places": 5 });
    stage.kept.insert(kept::PART.into(), broken.clone());
    poll(&mut stage, &mut Tx::default());
    assert!(stage.done.iter().any(|done| matches!(done, Done::Said(_))));
    columns::swap(&mut stage, &mut Tx::default());
    assert_eq!(stage.kept[kept::PART], broken);
    assert!(stage.part.kept.swapped, "it holds until the window closes");
}

/// The program that serves the phone reads the colors from the window's file by these names.
#[test]
fn the_colors_are_kept_as_the_format_says() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../format/window.json")).unwrap();
    let example: serde_json::Value = serde_json::from_str(&text).unwrap();
    let kept: Kept = serde_json::from_value(example[kept::PART].clone()).unwrap();
    assert_eq!(kept.colors.get("/home/ada/lighthouse"), Some(&3));
    assert_eq!(serde_json::to_value(&kept).unwrap()["colors"], example["projects"]["colors"]);
}

#[test]
fn a_window_in_which_nobody_works_is_still() {
    let mut stage = project(Look::dark());
    for session in ["ses_land", "ses_night_sky"] {
        stage.hear(Update::Works { session: session.into(), works: false });
    }
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    assert!((0..60).all(|_| !drawn.frame(1.0 / 60.0)));
}

/// Larger text on a phone is the same page in less room: 229 is a small phone with text of 1.4 times the size.
#[test]
fn what_a_card_asks_is_whole_on_a_phone() {
    let at = |width: f32| {
        let mut drawn = host::draw(crate::scenes::held_on_home(Look::dark()), (width, 2000.0), crate::scenes::page);
        settle(&mut drawn);
        let place = |key: &str| drawn.presented(key).unwrap_or_else(|| panic!("{key} at {width}")).0;
        ["asks", "stop-task_next_0", "start-task_next_0"].map(place)
    };
    let [asks, ..] = at(1300.0);
    for width in (229..=600).step_by(3).map(|width| width as f32) {
        let [here, stop, start] = at(width);
        assert_eq!(here[2..], asks[2..], "the question is cut or broken at {width}");
        let ends = |[x, _, w, _]: [f32; 4]| x + w;
        assert!(ends(here).max(ends(stop)).max(ends(start)) <= width, "{width}: {here:?} {stop:?} {start:?}");
        let is_beside = stop[1] < here[1] + here[3];
        assert!(!is_beside || ends(here) <= stop[0], "they lie over each other at {width}");
        assert!(is_beside || width < 420.0, "there is room beside it at {width}");
    }
}

#[test]
fn a_finger_can_hit_everything_that_can_be_pressed() {
    let look = || Look::dark().for_touch();
    let lists = List::ALL.map(|list| crate::scenes::on(start(look()), list));
    let stages = [
        project(look()),
        start(look()),
        usage(look()),
        crate::scenes::settings(look()),
        crate::scenes::palette(look()),
    ];
    for stage in stages.into_iter().chain(lists) {
        let place = stage.place.clone();
        let drawn = drawn_in(stage, (1300.0, 4000.0));
        let tree = drawn.accessibility_tree();
        let mut found = 0;
        for (_, node) in &tree.nodes {
            let says = node.label().unwrap_or_default().to_owned();
            // The line between chat and display isn't on the phone, which shows one column.
            if !node.supports_action(rune::a11y::Action::Click) || says.starts_with("Resize") {
                continue;
            }
            let Some(at) = node.bounds() else { continue };
            found += 1;
            assert!(
                at.y1 - at.y0 >= f64::from(look::size::TOUCH) - 0.5,
                "{says} is {} tall on {place:?}",
                at.y1 - at.y0
            );
        }
        assert!(found > 3, "{found} on {place:?}");
    }
}

#[test]
fn the_folded_channels_do_not_come_back_by_themselves() {
    let mut drawn = drawn_in(project(Look::dark()), (900.0, 700.0));
    click(&mut drawn, "show-channels");
    drawn.frame(0.1);
    assert!(covers(&drawn.state));
    for (width, beside) in [(1600.0, true), (900.0, false)] {
        drawn.set_viewport((width, 700.0), 1.0);
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        assert_eq!((drawn.find("channels").is_some(), covers(&drawn.state)), (beside, false), "{width}");
    }
}

#[test]
fn nothing_runs_out_of_a_narrow_window() {
    // The first start says it at another place.
    let mut first: Window = host::Stage::new(State::default(), Look::dark(), &[], Place::Home);
    first.store.waits = types::Waits::Known;
    for mut home in [start(Look::dark()), first] {
        home.store.records.offline = Some("The work tracker isn't running, and starting it took too long.".into());
        let mut home = drawn_in(home, (320.0, 900.0));
        settle(&mut home);
        let all = home.elements();
        let words =
            |one: &&rune::ElementInfo| one.text.as_deref().is_some_and(|text| text.starts_with("A task may need"));
        let [_, _, _, high] = all.iter().find(words).expect("Home says it").rect;
        assert!(high >= 2.0 * look::text::SMALL.line_px(), "it has more than one line: {high}");
    }

    let mut usage = drawn_in(crate::scenes::usage(Look::dark()), (600.0, 900.0));
    settle(&mut usage);
    for at in 0..4 {
        let ([x, _, w, _], _) = usage.presented(&format!("period-{at}")).unwrap();
        assert!(x + w <= 600.0, "the period {at} ends at {}", x + w);
    }
}

#[test]
fn the_channels_are_dragged_wider_and_narrower() {
    let mut drawn = drawn_in(project(Look::dark()), (1600.0, 900.0));
    settle(&mut drawn);
    let wide = |drawn: &Runtime<Window>| drawn.presented("channels").unwrap().0[2];
    let drag = |drawn: &mut Runtime<Window>, by: f32| {
        let (x, y) = drawn.find("channels-edge").unwrap();
        drawn.pointer_down(x, y);
        drawn.pointer_move(x + by, y);
        drawn.frame(1.0 / 60.0);
        drawn.pointer_up(x + by, y);
        settle(drawn);
    };
    assert_eq!(wide(&drawn), look::size::CHANNELS);
    for (by, now) in [(60.0, 340.0), (900.0, 400.0), (-900.0, 200.0), (50.0, 250.0)] {
        drag(&mut drawn, by);
        assert!((wide(&drawn) - now).abs() < 1.0, "{by}: {}", wide(&drawn));
    }
    // It is kept, and in a smaller window a wide list gives way before the chat and the display do.
    drag(&mut drawn, 900.0);
    assert_eq!(drawn.state.part.kept().channels, Some(400.0));
    drawn.set_viewport((1150.0, 900.0), 1.0);
    settle(&mut drawn);
    let left = 1150.0 - look::size::STRIP - look::size::LINE - BOTH;
    assert!((wide(&drawn) - left).abs() < 2.0, "{}, not {left}", wide(&drawn));
    drawn.set_viewport((1600.0, 900.0), 1.0);
    settle(&mut drawn);
    assert_eq!(wide(&drawn), 400.0);
    // Without room for a wider one it stays as it is under the pointer, and doesn't fold.
    drag(&mut drawn, -900.0);
    drawn.set_viewport((1060.0, 900.0), 1.0);
    settle(&mut drawn);
    let most = 1060.0 - look::size::STRIP - look::size::LINE - BOTH;
    let (x, y) = drawn.find("channels-edge").unwrap();
    drawn.pointer_down(x, y);
    for by in [10.0, 25.0, 35.0, 300.0, 5.0] {
        drawn.pointer_move(x + by, y);
        drawn.frame(1.0 / 60.0);
        let should = (200.0 + by).min(most);
        assert!((wide(&drawn) - should).abs() < 2.0, "{by}: {}, not {should}", wide(&drawn));
    }
    drawn.pointer_up(x + 5.0, y);
    settle(&mut drawn);
    assert!(drawn.find("channels-edge").is_some());
}

#[test]
fn the_buttons_of_the_heading_stay_in_a_narrow_chat_and_its_name_goes_last() {
    let mut stage = project(Look::dark());
    stage.place = Place::Session("ses_player_guide".into());
    let mut drawn = drawn_in(stage, (840.0, 640.0));
    settle(&mut drawn);
    let sides = |key: &str| {
        let [x, _, wide, _] = drawn.presented(key).unwrap_or_else(|| panic!("{key}")).0;
        (x, x + wide)
    };
    let (chat, search, name, from) = (sides("chat-column"), sides("search"), sides("name"), sides("to-conversation"));
    assert!(search.1 <= chat.1, "{search:?} in {chat:?}");
    assert!(name.1 - name.0 > 80.0 && from.1 - from.0 < 150.0, "{name:?}, {from:?}");
}

#[test]
fn a_narrow_window_folds_the_channels_behind_a_button() {
    let wide = drawn(project(Look::dark()));
    assert!(wide.find("channels").is_some() && wide.find("show-channels").is_none());
    for size in [(900.0, 700.0), (700.0, 700.0)] {
        let mut drawn = drawn_in(project(Look::dark()), size);
        let before = drawn.state.place();
        assert!(drawn.find("channels").is_none() && !covers(&drawn.state), "{size:?}");
        let press = |drawn: &mut Runtime<Window>, key: &str| {
            click(drawn, key);
            (0..60).for_each(|_| {
                drawn.frame(1.0 / 60.0);
            });
        };
        press(&mut drawn, "show-channels");
        assert!(drawn.find("channels").is_some() && covers(&drawn.state), "{size:?}");
        drawn.key(KeyEvent { key: Key::Escape, mods: Mods::NONE });
        drawn.frame(1.0 / 60.0);
        assert!(!covers(&drawn.state), "Escape folds them");
        // Whoever chooses the open one wants to see it, as with another one.
        for chosen in [LIGHTHOUSE_COORDINATOR, "ses_first_room"] {
            press(&mut drawn, "show-channels");
            press(&mut drawn, &format!("channel-{chosen}"));
            assert!(drawn.find("channels").is_none(), "{chosen} at {size:?}");
        }
        assert_ne!(drawn.state.place(), before);
    }
}

/// The projects of the strip from top to bottom, with their colors.
fn strip_colors(s: &Window) -> Vec<(String, rune::Color)> {
    let shown = s.part.kept().shown(s.store.projects.order());
    let homes = shown.into_iter().flat_map(Item::projects);
    homes.map(|home| (home.clone(), icons::color(s, &home))).collect()
}

#[test]
fn a_project_gets_a_color_that_its_neighbors_do_not_have_and_keeps_it() {
    let mut stage = project(Look::dark());
    // More than there are colors, so some names get the same, and one color that somebody chose.
    let mut homes: Vec<String> = (0..40).map(|at| format!("/many/p{at}")).collect();
    let chosen = homes.iter().enumerate().filter(|(at, _)| at % 7 == 3).map(|(at, home)| types::Project {
        id: at.to_string(),
        name: format!("p{at}"),
        directory: home.clone(),
        color: Some("pink".into()),
        picture: None,
    });
    stage.store.projects.listed(chosen.collect());
    stage.store.arrange(&homes);
    let twice = |stage: &Window, colors: &[(String, rune::Color)]| {
        let named = |home: &str| stage.look.tint(stage.store.projects.name(home)).fill;
        let same = colors.windows(2).filter(|two| two[0].1 == two[1].1).count();
        (same, colors.windows(2).any(|two| named(&two[0].0) == named(&two[1].0)))
    };
    // As in the first window of a new user.
    keep(&mut stage, |kept| (kept.colors, kept.colored) = (Default::default(), true));
    icons::give_colors(&mut stage);
    let before = strip_colors(&stage);
    assert_eq!(twice(&stage, &before), (0, true), "their names alone would do that");

    // Moved by the user, or put in another order by the server, with a new one among them.
    let known = stage.store.projects.order().to_vec();
    let to = Target::between(&stage.part.kept().shown(&known), 1);
    strip::land(&mut stage, &Dragged::Project("/many/p20".into()), &to);
    homes.reverse();
    homes.insert(7, "/many/new".into());
    stage.store.projects = types::Projects::default();
    stage.store.projects.listed(Vec::new());
    stage.store.arrange(&homes);
    icons::give_colors(&mut stage);
    let after = strip_colors(&stage);
    // Without the ones that somebody had chosen a color for, which the server doesn't say any more.
    for (home, color) in before.iter().filter(|(_, color)| *color != stage.look.tints[2].fill) {
        assert!(after.contains(&(home.clone(), *color)), "{home}");
    }
    let new = after.iter().position(|(home, _)| home == "/many/new").unwrap();
    let beside = [new.checked_sub(1).map(|at| after[at].1), after.get(new + 1).map(|one| one.1)];
    assert!(!beside.contains(&Some(after[new].1)));
}

#[test]
fn projects_from_before_colors_were_kept_keep_theirs() {
    let mut stage = project(Look::dark());
    let homes: Vec<String> = (0..40).map(|at| format!("/many/p{at}")).collect();
    stage.store.arrange(&homes);
    // What an earlier version kept.
    keep(&mut stage, |kept| (kept.colors, kept.colored) = Default::default());
    icons::give_colors(&mut stage);
    for home in stage.store.projects.order() {
        let named = stage.look.tint(stage.store.projects.name(home)).fill;
        let has = stage.store.projects.at(home).is_some_and(|project| project.color.is_some());
        assert!(has || icons::color(&stage, home) == named, "{home}");
    }
}

/// On a phone, the colors can come from the window before this ever gave one.
#[test]
fn a_color_that_is_there_already_is_never_replaced() {
    let mut stage = project(Look::dark());
    let homes = ["/many/a", "/many/b"].map(str::to_owned);
    stage.store.arrange(&homes);
    let named = stage.look.tint(stage.store.projects.name(&homes[0]));
    let other = stage.look.tints.iter().position(|tint| tint.fill != named.fill).unwrap();
    keep(&mut stage, |kept| (kept.colors, kept.colored) = ([(homes[0].clone(), other)].into(), false));
    icons::give_colors(&mut stage);
    assert_eq!(icons::color(&stage, &homes[0]), stage.look.tints[other].fill);
    assert!(stage.part.kept.colors.contains_key(&homes[1]));
}

#[test]
fn a_project_keeps_the_color_that_was_chosen_and_the_picture_it_has() {
    let mut stage = project(Look::dark());
    assert_eq!(icons::color(&stage, &folder("Museum")), stage.look.tints[5].fill, "yellow, in our colors");
    assert_eq!(icons::color(&stage, &folder("Orchard")), stage.look.tint("Orchard").fill);
    let garden = folder("Garden");
    assert!(icons::picture(&stage, &garden).is_some() && icons::picture(&stage, &folder("Harbor")).is_none());
    // One that can't be read leaves the letters.
    let mut broken = stage.store.projects.at(&garden).unwrap().clone();
    broken.picture = Some("data:image/png;base64,aGk=".into());
    let update = Update::Projects(vec![broken]);
    stage.hear(update.clone());
    hear(&mut stage, &update, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    assert!(!stage.part.pictures.wait());
    assert!(icons::picture(&stage, &garden).is_none());
}

#[test]
fn the_limits_are_read_at_the_start_and_again_while_the_window_is_in_use() {
    let mut stage = project(Look::dark());
    let tx = &mut Tx::default();
    let asked = |s: &Window| s.done.iter().filter(|done| **done == Done::Sent(Command::Limits)).count();
    assert_eq!(asked(&stage), 0, "nobody was heard yet");
    hear(&mut stage, &Update::Connected, tx);
    poll(&mut stage, tx);
    poll(&mut stage, tx);
    assert_eq!(asked(&stage), 1);
    stage.now += 6 * bits::MINUTE;
    stage.part.away = true;
    poll(&mut stage, tx);
    assert_eq!(asked(&stage), 1, "nobody is at the window");
    stage.part.away = false;
    poll(&mut stage, tx);
    assert_eq!(asked(&stage), 2);
    // A harness that has no way to tell isn't asked again, and the page says why.
    let ticket = types::Ticket(stage.done.len() as u64);
    let refused = Update::Refused { ticket, why: types::Refusal::NotSupported("Not yet.".into()) };
    assert!(shows_itself(&stage, &refused));
    hear(&mut stage, &refused, tx);
    stage.now += bits::HOUR;
    poll(&mut stage, tx);
    assert_eq!(asked(&stage), 2);
    stage.place = Place::Usage;
    stage.part.page = Page::Usage;
    assert!(words(&mut drawn(stage)).contains("Unknown: Not yet."));
}

#[test]
fn duels_are_one_click_away_whether_one_runs_or_not() {
    for choice in [None, Some(tracker::Verdict::Tie)] {
        let runs = choice.is_none();
        let mut stage = start(Look::dark());
        let duel = tracker::Duel {
            project: "project_lighthouse".into(),
            task: "task_none".into(),
            attempts: Vec::new(),
            kind_of_work: "tests".into(),
            choice,
        };
        let duel = tracker::sample("duel_1", tracker::Author::User, 900, tracker::Content::Duel(duel));
        stage.hear_tracker(tracker::Update::Record(Box::new(duel)));
        let page = |s: &Window, _: &mut rune::Cx<Window>| {
            view_page(s, Places { duels: Some(rune::text("All the duels")), ..Places::default() })
        };
        let mut drawn = host::draw(stage, (900.0, 4000.0), page);
        assert_eq!(says(&drawn, "Duels"), [if runs { "Duels, 1 open" } else { "Duels" }]);
        click(&mut drawn, "to-duels");
        assert!(words(&mut drawn).contains("All the duels"));
    }
}

/// What the icon `key` says to a screen reader, which is what its marks say to the eye.
fn says(drawn: &Runtime<Window>, start: &str) -> Vec<String> {
    let tree = drawn.accessibility_tree();
    let labels = tree.nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned));
    labels.filter(|label| label.starts_with(start)).collect()
}

/// A window on the project `open`, with something that waits in Garden.
fn waits_in_garden(open: Place) -> Window {
    let mut stage = project(Look::dark());
    let request =
        types::Request { id: "per_garden".into(), session: Some("ses_garden".into()), ..types::recordings::approval() };
    stage.hear(Update::Asked(request));
    stage.place = open;
    stage
}

#[test]
fn a_closed_folder_says_what_waits_in_it_wherever_the_user_is() {
    // Harbor is open and in the same folder.
    let mut stage = waits_in_garden(Place::Session("ses_harbor".into()));
    keep(&mut stage, |kept| kept.folder(1, |folder| folder.open = false));
    let drawn = drawn(stage);
    assert!(says(&drawn, "Outside")[0].contains("1 needs you"), "{:?}", says(&drawn, "Outside"));
    assert_eq!(says(&drawn, "Home"), ["Home: 2 need you"], "the first room waits too");
}

#[test]
fn a_muted_project_says_only_that_it_waits() {
    let mut stage = waits_in_garden(Place::Session(LIGHTHOUSE_COORDINATOR.into()));
    stage.settings.muted.extend([folder("Garden"), folder("Harbor")]);
    for open in [true, false] {
        keep(&mut stage, |kept| kept.folder(1, |folder| folder.open = open));
        let mut again = waits_in_garden(stage.place.clone());
        (again.settings, again.part.kept) = (stage.settings.clone(), stage.part.kept.clone());
        let drawn = drawn(again);
        if open {
            assert_eq!(says(&drawn, "Garden"), ["Garden: 1 needs you"]);
            assert_eq!(says(&drawn, "Harbor"), ["Harbor, muted"]);
        } else {
            assert_eq!(says(&drawn, "Outside"), ["Outside: 1 needs you"]);
        }
    }
}

#[test]
fn a_request_counts_in_the_sum_of_its_project_once() {
    let stage = waits_in_garden(Place::Home);
    let sums = doing::sums(&stage, &doing::goings(&stage));
    assert_eq!((sums[&folder("Garden")].waits, sums[&folder("Lighthouse")].waits), (1, 1));
    assert_eq!(sums.values().map(|sum| sum.waits).sum::<usize>(), 2);
}

#[test]
fn after_an_answer_the_next_one_is_a_click_away_for_a_while() {
    let open = |place: Place| {
        let mut stage = waits_in_garden(place);
        let approval = types::recordings::approval();
        let more = types::Request { id: "per_more".into(), session: Some("ses_garden".into()), ..approval };
        stage.hear(Update::Asked(more));
        // Another one in the same conversation is seen there, and isn't the next one.
        let here = types::Request { id: "per_here".into(), ..types::recordings::approval() };
        stage.hear(Update::Asked(types::Request { session: Some(LIGHTHOUSE_COORDINATOR.into()), ..here }));
        let mut drawn = drawn_in(stage, (1300.0, 900.0));
        settle(&mut drawn);
        drawn
    };
    let answers = |drawn: &mut Runtime<Window>| {
        drawn.update(|s, _| {
            let here = s.store.requests().iter().find(|request| request.session.as_deref() != Some("ses_garden"));
            let here = here.unwrap().id.clone();
            s.hear(Update::Answered(here));
        });
        drawn.frame(1.0 / 60.0);
    };
    let mut drawn = open(Place::Session(LIGHTHOUSE_COORDINATOR.into()));
    assert!(drawn.find("next-waits").is_none(), "nothing was answered yet");
    answers(&mut drawn);
    drawn.frame(1.0 / 60.0);
    let said = words(&mut drawn);
    assert!(said.lines().any(|line| line.starts_with("Next: Garden #") && line.ends_with("(1 more)")), "{said}");
    // The second of two clicks on what was answered.
    click(&mut drawn, "next-waits");
    assert!(drawn.state.done.is_empty(), "{:?}", drawn.state.done);
    settle(&mut drawn);
    click(&mut drawn, "next-waits");
    assert!(matches!(&drawn.state.done[..], [Done::Went(Place::Request(id))] if id == "per_garden"));

    // It goes by itself, and with the conversation.
    let mut drawn = open(Place::Session(LIGHTHOUSE_COORDINATOR.into()));
    answers(&mut drawn);
    (0..16).for_each(|_| settle(&mut drawn));
    assert!(drawn.find("next-waits").is_none());
    let mut drawn = open(Place::Session(LIGHTHOUSE_COORDINATOR.into()));
    answers(&mut drawn);
    settle(&mut drawn);
    drawn.update(|s, _| s.place = Place::Session("ses_garden".into()));
    settle(&mut drawn);
    assert!(drawn.find("next-waits").is_none());

    // What is answered somewhere else is nothing that the user did here.
    let mut drawn = open(Place::Session("ses_garden".into()));
    answers(&mut drawn);
    settle(&mut drawn);
    assert!(drawn.find("next-waits").is_none());
}

#[test]
fn many_proposals_are_one_next_thing_and_lead_home() {
    let mut stage = start(Look::dark());
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    crate::scenes::proposes(&mut stage, 5);
    // Only that is left once the approval is answered.
    let mut drawn = drawn_in(stage, (1300.0, 900.0));
    settle(&mut drawn);
    let here = |s: &Window| s.store.requests().first().map(|request| request.id.clone());
    while let Some(request) = here(&drawn.state) {
        drawn.update(|s, _| s.hear(Update::Answered(request)));
    }
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.lines().any(|line| line.starts_with("Next: #land proposes 5 tasks")), "{said}");
    drawn.state.done.clear();
    click(&mut drawn, "next-waits");
    assert_eq!(drawn.state.done, [Done::Went(Place::Home)]);
}

/// The user was elsewhere when it was deleted, and would look for what they wrote.
#[test]
fn words_of_a_deleted_conversation_wait_on_home_and_lead_to_where_they_are() {
    const SAYS: &str = "These words were in #rose-bed, which was deleted.";
    let mut drawn = drawn_in(crate::scenes::moved(Look::dark()), (1300.0, 3000.0));
    settle(&mut drawn);
    let without = waits::all(&start(Look::dark())).len();
    assert_eq!(waits::all(&drawn.state).len(), without + 1);
    let sums = doing::sums(&drawn.state, &doing::goings(&drawn.state));
    assert_eq!(sums[&folder("Garden")].waits, 1);
    assert_eq!(sums.values().map(|sum| sum.waits).sum::<usize>(), without + 1, "each once");
    let said = words(&mut drawn);
    assert!(said.contains(SAYS) && said.contains("Plant the roses beside the gate"), "{said}");
    click(&mut drawn, "waits-ses_instead");
    assert_eq!(drawn.state.place, Place::Session("ses_instead".into()));

    // In the list of conversations it is marked as well.
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("Plant the roses beside the gate, and not, not sent"), "{}", words(&mut drawn));

    // One that somebody read, and one that a message was sent from, only have their words.
    drawn.state.drafts.last_mut().unwrap().was_in = None;
    assert_eq!(waits::all(&drawn.state).len(), without);
    let mut stage = crate::scenes::moved(Look::dark());
    let begun = types::Session { id: "ses_instead".into(), directory: folder("Garden"), ..Default::default() };
    stage.hear(Update::Session(Box::new(begun)));
    assert_eq!(waits::all(&stage).len(), without);
    assert_ne!(doing::state(&stage, "ses_instead"), types::State::Waits);
}

#[test]
fn a_conversation_that_was_put_away_leaves_no_dot() {
    let mut stage = project(Look::dark());
    let news = |s: &Window| doing::sums(s, &doing::goings(s))[&folder("Garden")].news();
    assert!(news(&stage));
    channels::put(&mut stage, "ses_garden", true, &mut Tx::default());
    assert!(!news(&stage));
}

#[test]
fn a_folded_section_says_what_waits_or_is_new_in_it() {
    let mut drawn = drawn(project(Look::dark()));
    let color = |s: &Window| channels::folded(s, &folder("Lighthouse"));
    click(&mut drawn, "section-workers");
    settle(&mut drawn);
    assert!(says(&drawn, "Threads")[0].ends_with("needs you"), "{:?}", says(&drawn, "Threads"));
    assert_eq!(color(&drawn.state), (true, true));
    let id = drawn.state.store.requests()[0].id.clone();
    drawn.update(|s, _| s.hear(Update::Answered(id.clone())));
    drawn.frame(0.1);
    assert!(!says(&drawn, "Threads")[0].contains("waits"));
    assert_eq!(color(&drawn.state), (false, true), "a thread ended that the user hasn't seen");
}

#[test]
fn a_mark_at_the_edge_leads_to_what_waits_out_of_sight() {
    let mut drawn = drawn_in(crate::scenes::edges(Look::dark()), (1300.0, 290.0));
    settle(&mut drawn);
    for (mark, back, row) in [
        ("strip-below", "strip-above", "project-/work/museum"),
        ("channels-below", "channels-above", "channel-ses_stairs"),
    ] {
        assert!(drawn.find(back).is_none());
        // Each click goes to the next one.
        for _ in 0..4 {
            if drawn.find(mark).is_some() {
                click(&mut drawn, mark);
                settle(&mut drawn);
            }
        }
        assert!(drawn.find(mark).is_none(), "{row} is in sight");
        let (_, y) = drawn.find(row).unwrap();
        assert!((0.0..290.0).contains(&y), "{row} at {y}");
    }
}

/// In a narrow window, on a phone, or with everything twice as large: no line and no control leaves the page, and the
/// switches of a table end at the same place.
#[test]
fn every_line_has_its_room_in_a_narrow_window() {
    for (width, touch) in [(390.0, true), (460.0, false), (700.0, false), (1300.0, false)] {
        for section in SECTIONS {
            let look = if touch { Look::dark().for_touch() } else { Look::dark() };
            let mut stage = crate::scenes::settings(look);
            settings::open_at(&mut stage, Some(section));
            let mut drawn = drawn_in(stage, (width, 4000.0));
            settle(&mut drawn);
            let all = drawn.elements();
            let on_page = |key: &&str| key.starts_with("setting-") || key.starts_with("notifies-/");
            let controls = ["colors", "size", "enter", "web-links", "file-links", "notifications", "model"];
            let is_control = |key: &&str| controls.contains(key) || key.starts_with("model-");
            let keyed = all.iter().filter(|one| !one.exiting).filter_map(|one| Some((one.key.as_deref()?, one.rect)));
            let (mut lines, mut ends) = (0, Vec::new());
            for (key, [left, _, wide, high]) in keyed.filter(|(key, _)| on_page(key) || is_control(key)) {
                assert!(left >= 0.0 && left + wide <= width + 0.5, "{width}, {key}: {left} and {wide}");
                lines += usize::from(key.starts_with("setting-"));
                if touch && !key.starts_with("setting-") {
                    assert!(high >= look::size::TOUCH, "{key} is {high} high for a finger");
                }
                if key.starts_with("notifies-/") {
                    ends.push(left + wide);
                }
            }
            assert!(lines > 3, "{width}, {section}");
            assert!(ends.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.5), "{width}: {ends:?}");
        }
    }
}

#[test]
fn usage_and_settings_are_one_click_away_everywhere() {
    for place in [Place::Home, Place::Session("ses_garden".into()), Place::Usage] {
        let mut stage = project(Look::dark());
        stage.place = place;
        let mut drawn = drawn(stage);
        click(&mut drawn, "to-usage");
        click(&mut drawn, "to-settings");
        assert_eq!(drawn.state.done, [Done::Went(Place::Usage), Done::Went(Place::Settings)]);
    }
}

#[test]
fn home_says_that_a_task_may_wait_while_the_tracker_is_away() {
    use tracker::Update as Tracked;
    let quiet = |updates: &[Tracked]| {
        let mut stage = project(Look::dark());
        crate::scenes::nothing_wrong(&mut stage);
        stage.store.records = tracker::Records::default();
        stage.part.asks = asks::Asks::default();
        let asked: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
        asked.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
        stage.hear(Update::Waits(types::Waits::Known));
        for update in updates {
            stage.hear_tracker(update.clone());
            hear_tracker(&mut stage, update, &mut Tx::default());
        }
        let mut drawn = drawn(stage);
        drawn.update(|s, _| s.place = Place::Home);
        settle(&mut drawn);
        let said = words(&mut drawn);
        let nothing = said.lines().any(|line| line == "Nothing needs you.");
        let icon = says(&drawn, "Home").concat();
        assert_eq!(icon == "Home", nothing, "the number is as sure as the list: {icon}");
        (nothing, said.contains("Looking for tasks"), said.contains("the tasks can't be read right now."))
    };
    let away = || Tracked::Offline("It stopped.".into());
    assert_eq!(quiet(&[]), (false, true, false));
    assert_eq!(quiet(&[away()]), (false, false, true));
    assert_eq!(quiet(&[Tracked::All(vec![])]), (true, false, false));
    assert_eq!(quiet(&[Tracked::All(vec![]), away()]), (false, false, true), "one may have come since");
}

#[test]
fn home_says_what_the_server_did_not() {
    let mut stage = start(Look::dark());
    let id = stage.store.requests()[0].id.clone();
    stage.hear(Update::Answered(id));
    stage.hear(Update::Waits(types::Waits::Unsure));
    let said = words(&mut drawn(stage));
    assert!(said.contains("Something else may need you") && !said.contains("Nothing needs you."), "{said}");
}

#[test]
fn the_panel_shows_the_limit_that_is_closest_and_never_guesses() {
    let limit = |name: &str, percent| types::Limit { name: name.into(), percent, ..Default::default() };
    let plan = |name: &str, limits| types::Plan { provider: name.into(), name: name.into(), limits, resets: None };
    let mut stage = project(Look::dark());
    let plans = vec![
        plan("One", vec![limit("Day", Some(20.0)), limit("Week", None)]),
        plan("Two", vec![limit("Day", Some(30.0)), limit("Week", Some(81.0))]),
        plan("Three", vec![limit("Month", Some(60.0))]),
    ];
    stage.hear(Update::Limits(plans));
    let first = drawn(stage);
    assert!(says(&first, "Two, Week: 81% used").len() == 1);
    let mut stage = project(Look::dark());
    stage.hear(Update::Limits(vec![plan("One", vec![limit("Week", None)])]));
    turn_to(&mut stage, Place::Usage);
    stage.place = Place::Usage;
    let said = words(&mut drawn(stage));
    assert!(said.contains("doesn't tell its limits") && !said.contains("% used"), "{said}");
}

#[test]
fn banked_resets_are_those_that_a_provider_tells_and_that_can_still_be_used() {
    let plan = |name: &str, resets| types::Plan {
        provider: name.into(),
        name: name.into(),
        limits: vec![types::Limit { name: "Week".into(), percent: Some(10.0), ..Default::default() }],
        resets,
    };
    let mut stage = usage(Look::dark());
    let resets = [-bits::DAY, bits::DAY].map(|from| types::BankedReset { until: stage.now + from });
    let kept = bits::date(resets[1].until);
    stage.hear(Update::Limits(vec![plan("Tells", Some(resets.to_vec()))]));
    let said = words(&mut drawn(stage));
    assert!(said.contains("1 saved reset, lost on") && said.contains(&kept), "{said}");
    let mut stage = usage(Look::dark());
    stage.hear(Update::Limits(vec![plan("Silent", None)]));
    let said = words(&mut drawn(stage));
    assert!(!said.to_lowercase().contains("saved reset"), "nobody can enter one: {said}");
}

/// The bar, the number and the words all say what was used.
#[test]
fn a_limit_says_what_was_used_when_it_resets_and_whether_it_lasts() {
    const HOUR: types::Time = 60 * bits::MINUTE;
    let now = usage(Look::dark()).now;
    let limit = |name: &str, percent: f64, lasts: types::Time, left: types::Time| types::Limit {
        name: name.into(),
        percent: Some(percent),
        renews: Some(now + left),
        lasts: Some(lasts),
        ..Default::default()
    };
    let says = |limits: Vec<types::Limit>| {
        let mut stage = usage(Look::dark());
        stage.hear(Update::Limits(vec![types::Plan {
            provider: "one".into(),
            name: "One".into(),
            limits,
            resets: None,
        }]));
        words(&mut drawn(stage))
    };
    let (day, week) = (24 * HOUR, 7 * 24 * HOUR);

    let said = says(vec![limit("Week", 75.0, week, 4 * day)]);
    let end = bits::day(now, now + day);
    assert!(said.contains(&format!("At this pace it's used up {end}")), "three days for three quarters: {said}");
    assert!(
        said.contains(&format!(
            "Week: 75% used, 43% of its time has gone. Resets {}",
            bits::moment(now, now + 4 * day)
        )),
        "{said}"
    );
    assert!(!said.contains("left") && !said.contains("25%"), "{said}");

    let said = says(vec![limit("Week", 20.0, week, 4 * day)]);
    assert!(said.contains("On track: at this pace it lasts until the reset"), "{said}");
    let both = says(vec![limit("5 hours", 60.0, 5 * HOUR, 3 * HOUR), limit("Week", 20.0, week, 4 * day)]);
    let end = bits::moment(now, now + 80 * bits::MINUTE);
    assert!(both.contains(&format!("At this pace the limit \u{201c}5 hours\u{201d} is used up {end}")), "{both}");
    let both = says(vec![limit("5 hours", 10.0, 5 * HOUR, 5 * HOUR - 60_000), limit("Week", 20.0, week, 4 * day)]);
    assert!(both.contains("On track: at this pace the limit \u{201c}Week\u{201d} lasts until the reset"), "{both}");

    let both = says(vec![limit("Week", 20.0, week, 4 * day), limit("Week (Small)", 10.0, week, 4 * day)]);
    assert!(both.contains("On track: at this pace all of them last until they reset"), "{both}");

    let silent = |limits| {
        let said = says(limits);
        assert!(!said.contains("pace"), "{said}");
        said
    };
    silent(vec![limit("Week", 9.0, week, week - 2 * HOUR)]);
    let said = silent(vec![types::Limit { percent: None, ..limit("Week", 0.0, week, day) }]);
    assert!(said.contains("doesn't tell its limits"), "{said}");
    let full = types::Limit { used_up: true, ..limit("5 hours", 99.2, 5 * HOUR, HOUR) };
    let said = silent(vec![full, limit("Week", 20.0, week, 4 * day)]);
    assert!(said.contains("5 hours: 100% used"), "{said}");
    let said = says(vec![limit("Week", 99.8, week, day)]);
    assert!(said.contains("Week: 99% used"), "it isn't used up yet: {said}");
    // Its number is that of the week before.
    let said = silent(vec![limit("Week", 75.0, week, -HOUR)]);
    assert!(said.contains("Week: unknown") && said.contains("It was reset") && !said.contains("75%"), "{said}");
}

/// On a phone the numbers go below the names, and nothing runs out of the window.
#[test]
fn the_usage_page_fits_a_phone() {
    for width in [320.0, 375.0] {
        let mut stage = usage(Look::dark().for_touch());
        stage.part.usage.open_threads("/work/lighthouse");
        let drawn = host::draw(stage, (width, 2600.0), crate::scenes::page);
        for key in [
            "period-0",
            "period-3",
            "usage-/work/lighthouse",
            "usage-/work/garden",
            "limit-claude-Week",
            "usage-sum",
            "cost-usage-/work/garden",
        ] {
            let Some([x, _, wide, _]) = drawn.presented(key).map(|place| place.0) else { panic!("{key} isn't there") };
            assert!(x >= 0.0 && x + wide <= width, "{key} at {width}: from {x}, {wide} wide");
        }
    }
}

#[test]
fn the_usage_page_needs_the_names_of_the_models() {
    let needs = |place: Place| {
        let mut stage = project(Look::dark());
        stage.store.records = Default::default();
        stage.place = place;
        crate::need_catalogs(&stage).contains(&stage.store.projects.order()[0])
    };
    assert!(needs(Place::Usage) && !needs(Place::Settings));
}

#[test]
fn a_model_has_its_name_and_what_used_nothing_is_not_listed() {
    let model =
        |provider: &str, id: &str| types::ModelChoice { provider: provider.into(), id: id.into(), effort: None };
    let known = |provider: &str, id: &str, name: &str| types::Model {
        provider: provider.into(),
        provider_name: format!("The {provider}"),
        id: id.into(),
        name: name.into(),
        ..Default::default()
    };
    let spent = |model, input| types::Spent {
        model,
        tokens: types::Tokens { input, ..Default::default() },
        ..Default::default()
    };
    let mut stage = project(Look::dark());
    let models = vec![
        known("sea", "tern-5-20261101", "Tern 5"),
        known("pond", "tern-5", "Tern 5"),
        known("sea", "gull", "Gull"),
    ];
    let catalog = types::Catalog { models, ..Default::default() };
    stage.hear(Update::Catalog { directory: "/work/lamp".into(), catalog: Ok(catalog) });
    turn_to(&mut stage, Place::Usage);
    stage.place = Place::Usage;
    let used = vec![
        spent(model("sea", "tern-5-20261101"), 30),
        spent(model("pond", "tern-5"), 20),
        spent(model("sea", "gull"), 0),
        spent(model("lake", "a-new-one"), 10),
    ];
    for ticket in stage.part.usage.waiting() {
        hear(&mut stage, &Update::Usage { ticket, spent: used.clone() }, &mut Tx::default());
    }
    let said = words(&mut drawn(stage));
    for name in ["Tern 5 (The sea)", "Tern 5 (The pond)", "a-new-one"] {
        assert!(said.contains(name), "{name}: {said}");
    }
    assert!(!said.contains("Gull") && !said.contains("lake/") && !said.contains("20261101"), "{said}");
}

#[test]
fn a_thread_that_waits_cannot_be_put_away() {
    for (thread, can) in [("ses_player_guide", true), ("ses_first_room", false), ("ses_land", false)] {
        let mut stage = project(Look::dark());
        let of = menu::Of::Channel(thread.into());
        menu::open(&mut stage, of, format!("channel-{thread}"), rune::Side::Right, &mut Tx::default());
        assert_eq!(drawn(stage).find("menu-put").is_some(), can, "{thread}");
    }
}

#[test]
fn the_menu_of_a_channel_shows_all_work_until_the_setting_does() {
    let opened = |set: bool| {
        let mut stage = with_done(Look::dark());
        stage.settings.show_work = set;
        let of = menu::Of::Channel("ses_player_guide".into());
        let from = "channel-ses_player_guide".to_owned();
        menu::open(&mut stage, of, from, rune::Side::Right, &mut Tx::default());
        stage
    };
    let mut drawn = drawn(opened(false));
    assert!(words(&mut drawn).contains("Show all work"));
    click(&mut drawn, "menu-work");
    assert!(drawn.state.shows_work("ses_player_guide"));
    let mut again = opened(false);
    again.show_work("ses_player_guide", true);
    assert!(words(&mut super::tests::drawn(again)).contains("Show only the messages"));
    assert!(super::tests::drawn(opened(true)).find("menu-work").is_none());
}

#[test]
fn the_search_finds_what_stands_in_steps_and_names_the_message_once() {
    use types::{Part, Reply, Step, Update};
    let mut stage = start(Look::dark());
    let step = |id: &str| Step {
        id: id.into(),
        tool: "shell".into(),
        input: serde_json::json!({"command": "light --pier"}),
        output: "The pier is lit".into(),
        ..Step::default()
    };
    let parts =
        vec![Part::Step(Box::new(step("c1"))), Part::Step(Box::new(step("c2"))), Part::Text { text: "Lit.".into() }];
    let message = types::Message::Reply(Box::new(Reply { id: "msg_zz".into(), parts, ..Reply::default() }));
    stage.hear(Update::Message { session: LIGHTHOUSE_COORDINATOR.into(), message: Box::new(message) });
    for words in ["light --pier", "PIER lit"] {
        let found = finder::found(&stage, Mode::Search, words);
        let is = |found: &&finder::Found| matches!(&found.act, finder::Act::Go(Place::Message(on)) if on.message == "msg_zz");
        let found: Vec<_> = found.iter().filter(is).collect();
        assert_eq!(found.len(), 1, "{words}");
        assert!(found[0].note.starts_with("In the work"), "{}", found[0].note);
    }
}

#[test]
fn nothing_behind_the_palette_moves() {
    let mut drawn = drawn(project(Look::dark()));
    ctrl(&mut drawn, 'k');
    ctrl(&mut drawn, '\\');
    ctrl(&mut drawn, ',');
    assert!(!drawn.state.part.kept.swapped && drawn.state.done.is_empty());
    assert!(drawn.state.part.finder.is_some());
}

#[test]
fn less_motion_fades_the_swap() {
    let mut drawn = drawn(project(Look::dark()));
    drawn.set_system_reduced_motion(true);
    settle(&mut drawn);
    click(&mut drawn, "swap");
    assert!(drawn.state.part.covered.is_some(), "both change places behind a cover");
    settle(&mut drawn);
    assert!(drawn.state.part.covered.is_none());
    assert!(!drawn.frame(1.0 / 60.0), "and then all is still");
}

#[test]
fn a_message_is_found_by_words_that_stand_far_apart() {
    let mut stage = start(Look::dark());
    let text = format!("The lamp {} is out, says the boat", "goes on and on and ".repeat(20));
    let message = types::UserMessage { id: "msg_far".into(), created: Some(stage.now), text, ..Default::default() };
    let message = Box::new(types::Message::User(message));
    stage.hear(Update::Message { session: LIGHTHOUSE_COORDINATOR.into(), message });
    let on = tracker::MessageRef { session: LIGHTHOUSE_COORDINATOR.into(), message: "msg_far".into() };
    let found = finder::found(&stage, Mode::Search, "boat lamp");
    assert!(found.iter().any(|found| found.act == finder::Act::Go(Place::Message(on.clone()))));
    let mut drawn = drawn(stage);
    ctrl(&mut drawn, 'f');
    write(&mut drawn, "no such words anywhere");
    let said = words(&mut drawn);
    assert!(said.contains("Nothing fits.") && said.contains("since the window started"), "{said}");
}

/// The marks of Markdown are for the page that draws it, and nobody looks for them.
#[test]
fn a_message_that_was_found_reads_as_in_the_chat_and_has_the_words_marked() {
    let mut stage = start(Look::dark());
    let says = "## The **zebra**\n\n- See [the map](https://example.com/x) and `lamp.rs`.\n\n| a | b |\n|---|---|\n| c | d |\n\n```rust\nlet a = 1;\n```";
    let message = types::UserMessage { id: "msg_new".into(), text: says.into(), ..Default::default() };
    let message = Box::new(types::Message::User(message));
    stage.hear(Update::Message { session: LIGHTHOUSE_COORDINATOR.into(), message });
    let found = |words: &str| finder::found(&stage, Mode::Search, words).into_iter().map(|found| found.title);
    assert_eq!(found("ZEBRA map").next().unwrap(), "The zebra See the map and lamp.rs. a b c d let a = 1;");
    // Of a pasted log, only what is shown is read as Markdown.
    let long = format!("{} The **giraffe** and more", "one line\n".repeat(4_000));
    let message = types::UserMessage { id: "msg_long".into(), text: long, ..Default::default() };
    let message = Box::new(types::Message::User(message));
    let mut stage = start(Look::dark());
    stage.hear(Update::Message { session: LIGHTHOUSE_COORDINATOR.into(), message });
    let found = finder::found(&stage, Mode::Search, "giraffe").remove(0).title;
    assert!(found.ends_with("The giraffe and more") && found.starts_with('…'), "{found}");
}

#[test]
fn what_comes_in_while_the_search_is_open_is_found() {
    let mut drawn = drawn(start(Look::dark()));
    ctrl(&mut drawn, 'f');
    write(&mut drawn, "zebra");
    assert!(words(&mut drawn).contains("Nothing fits."));
    let message = types::UserMessage { id: "msg_new".into(), text: "A zebra".into(), ..Default::default() };
    let message = Box::new(types::Message::User(message));
    let update = Update::Message { session: LIGHTHOUSE_COORDINATOR.into(), message };
    drawn.update(|s, tx| {
        s.hear(update.clone());
        hear(s, &update, tx);
    });
    drawn.frame(0.1);
    assert!(words(&mut drawn).contains("A zebra"));
}

fn heavy() -> Window {
    let (told, records) = sample::heaps();
    let mut stage = host::Stage::new(State::default(), Look::dark(), &[], Place::Home);
    told.into_iter().for_each(|update| stage.hear(update));
    stage.store.arrange(&[]);
    stage.hear_tracker(tracker::Update::All(records));
    poll(&mut stage, &mut Tx::default());
    stage
}

#[test]
fn a_page_looks_at_everything_a_few_times_however_much_there_is() {
    const SESSIONS: usize = 530;
    let mut stage = heavy();
    assert_eq!((stage.store.sessions().count(), stage.store.records.iter().count()), (SESSIONS, 1_834));
    let lists = List::ALL.map(|list| (Place::Home, Some(list)));
    let places =
        [Place::Home, Place::Usage, Place::Settings, Place::Session("ses_00".into())].map(|place| (place, None));
    for (place, list) in places.into_iter().chain(lists) {
        turn_to(&mut stage, place.clone());
        list.into_iter().for_each(|list| shelf::show(&mut stage, list));
        stage.place = place.clone();
        stage.part.usage.open_threads("/work/00");
        _ = ["state", "records", "model", "message"].map(work::count);
        _ = side(&stage);
        if !matches!(place, Place::Session(_)) {
            _ = view_page(&stage, Places::default());
        }
        let [states, records, models, messages] = ["state", "records", "model", "message"].map(work::count);
        assert!(states <= 4 * SESSIONS, "{states} states on {place:?} {list:?}");
        assert!(records <= 8, "all records {records} times on {place:?} {list:?}");
        assert!(models <= 30 * 400, "{models} models on {place:?} {list:?}");
        assert_eq!(messages, 0, "{place:?}");
    }
}

#[test]
fn a_key_in_the_search_only_compares_words() {
    let mut stage = heavy();
    let everything = ["state", "records", "message"];
    _ = everything.map(work::count);
    finder::open(&mut stage, Mode::Search, &mut Tx::default());
    let [_, records, messages] = everything.map(work::count);
    assert!(records <= 3 && messages == 5_000, "{records} and {messages}, once when it opens");
    for words in ["b", "bo", "boat", "boat 4999"] {
        finder::write(&mut stage, words);
        _ = finder::view(&stage);
        assert_eq!(everything.map(work::count), [0; 3], "for {words}");
    }
    assert_eq!(stage.part.finder.as_ref().unwrap().found().len(), 1);
}

#[test]
fn a_window_starts_from_what_another_one_kept() {
    let mut stage = project(Look::dark());
    // The other window moved a project and folded a section.
    let mut other = stage.part.kept.clone();
    let order = stage.store.projects.order().to_vec();
    let top = kept::Target::between(&other.shown(&order), 0);
    other.put(&order, &Dragged::Project(folder("Museum")), &top, 9);
    other.turned.insert("away".into());
    stage.kept.insert(kept::PART.into(), serde_json::to_value(&other).unwrap());
    columns::swap(&mut stage, &mut Tx::default());
    assert_eq!(stage.part.kept, Kept { swapped: true, ..other });
}

#[test]
fn a_menu_of_the_other_button_stands_at_the_pointer() {
    let mut drawn = drawn(project(Look::dark()));
    let (x, y) = drawn.find("project-/work/orchard").unwrap();
    drawn.pointer_move(x, y);
    drawn.secondary_down(x, y);
    drawn.secondary_up(x, y);
    settle(&mut drawn);
    let ([left, top, ..], _) = drawn.presented("menu").expect("it is open");
    assert_eq!((left, top), (x, y));
}

#[test]
fn a_place_from_an_old_menu_works_on_the_strip_of_another_window() {
    // This window still shows Orchard and Museum apart, and moves Orchard down below Museum.
    let mut drawn = drawn(project(Look::dark()));
    drawn.update(|s, tx| {
        menu::open(s, menu::Of::Project(folder("Orchard")), "project-/work/orchard".into(), rune::Side::Right, tx);
    });
    settle(&mut drawn);
    let order = drawn.state.store.projects.order().to_vec();
    let mut other = drawn.state.part.kept.clone();
    for name in ["Museum", "Lighthouse"] {
        other.put(&order, &Dragged::Project(folder(name)), &kept::Target::With(folder("Garden")), 7);
    }
    drawn.state.kept.insert(kept::PART.into(), serde_json::to_value(&other).unwrap());
    click(&mut drawn, "menu-down");
    settle(&mut drawn);
    assert_eq!(strip_of(&drawn.state), "(GaLiMuHa)Or", "Museum isn't there any more, so it goes to the end");
}

#[test]
fn what_a_newer_version_kept_outlives_this_window() {
    let mut stage = project(Look::dark());
    stage.kept.get_mut(kept::PART).unwrap()["later"] = 7.into();
    columns::swap(&mut stage, &mut Tx::default());
    columns::swap(&mut stage, &mut Tx::default());
    assert_eq!(stage.kept[kept::PART]["later"], 7);
}

#[test]
fn a_click_a_key_or_scrolling_on_home_counts_and_moving_the_pointer_does_not() {
    let there = |act: fn(&mut Runtime<Window>)| {
        let mut drawn = drawn_in(start(Look::dark()), (1300.0, 260.0));
        let left = drawn.state.part.kept.timeline.last;
        act(&mut drawn);
        drawn.frame(1.0 / 60.0);
        drawn.state.part.kept.timeline.last != left
    };
    assert!(!there(|_| {}));
    assert!(!there(|drawn| {
        (0..20).for_each(|step| {
            drawn.pointer_move(600.0 + step as f32, 200.0);
            drawn.frame(1.0 / 60.0);
        });
    }));
    assert!(!there(|drawn| click(drawn, "to-usage")), "that is on the strip");
    assert!(there(|drawn| {
        drawn.pointer_down(700.0, 20.0);
        drawn.pointer_up(700.0, 20.0);
    }));
    assert!(there(|drawn| press(drawn, Key::Down, Mods::NONE)));
    assert!(there(|drawn| {
        drawn.pointer_move(700.0, 200.0);
        drawn.wheel(700.0, 200.0, -120.0);
        settle(drawn);
    }));
}

#[test]
fn a_night_stays_within_reach_after_several_short_visits() {
    let mut stage = start(Look::dark());
    let evening = stage.part.kept.timeline.last;
    for _ in 0..4 {
        stay(&mut stage, Place::Home, 2_000, true);
        stay(&mut stage, Place::Settings, bits::HOUR, true);
    }
    stay(&mut stage, Place::Home, 2_000, true);
    assert!(timeline::line(&stage) > evening);
    stage.part.timeline.earlier = true;
    assert!(timeline::line(&stage) <= evening, "everything of the night is above it");
    // A day later it is gone.
    stay(&mut stage, Place::Settings, bits::DAY, true);
    stay(&mut stage, Place::Home, 2_000, true);
    assert_eq!(stage.part.kept.timeline.lines.len(), 1, "only the last visit's");
}

#[test]
fn icons_carry_the_number_that_waits_and_the_dot_of_what_is_new() {
    // Harbor is open and in the closed folder, beside Garden.
    let mut stage = project(Look::dark());
    stage.place = Place::Session("ses_harbor".into());
    keep(&mut stage, |kept| kept.folder(1, |folder| folder.open = false));
    let quiet = drawn(stage);
    assert!(quiet.find("folder-1-dot").is_some(), "Garden has a new reply");
    assert!(quiet.find("folder-1-waits").is_none());
    assert!(quiet.find("project-/work/lighthouse-news").is_some());
    assert!(quiet.find("project-/work/orchard-news").is_none());
    let mut stage = waits_in_garden(Place::Session("ses_harbor".into()));
    keep(&mut stage, |kept| kept.folder(1, |folder| folder.open = false));
    let drawn = drawn(stage);
    for key in ["to-home-waits", "folder-1-waits", "project-/work/lighthouse-waits"] {
        assert!(drawn.find(key).is_some(), "{key}");
    }
    assert!(drawn.find("folder-1-dot").is_none(), "the number takes its place");
}

#[test]
fn old_limits_say_from_when_they_are_and_why() {
    let limit = types::Limit { name: "Week".into(), percent: Some(64.0), ..Default::default() };
    let plan = types::Plan { provider: "one".into(), name: "One".into(), limits: vec![limit], resets: None };
    let tx = &mut Tx::default();
    let mut stage = project(Look::dark());
    hear(&mut stage, &Update::Connected, tx);
    poll(&mut stage, tx);
    let known = Update::Limits(vec![plan]);
    stage.hear(known.clone());
    hear(&mut stage, &known, tx);
    let from = bits::when(stage.now, stage.now);
    stage.now += 6 * bits::MINUTE;
    poll(&mut stage, tx);
    let ticket = types::Ticket(stage.done.len() as u64);
    let refused = Update::Refused { ticket, why: types::Refusal::Failed("The server is busy.".into()) };
    assert!(shows_itself(&stage, &refused));
    let panel = |s: Window| {
        let drawn = drawn(s);
        (says(&drawn, "One, Week"), drawn.state)
    };
    let (said, mut stage) = panel(stage);
    assert!(!said[0].contains("from"), "it was only just asked again: {said:?}");
    hear(&mut stage, &refused, tx);
    let (said, mut stage) = panel(stage);
    assert!(said[0].contains(&format!("64% used, from {from}")), "{said:?}");
    // Asking again takes nothing back, until there is an answer.
    turn_to(&mut stage, Place::Usage);
    stage.place = Place::Usage;
    let mut drawn = drawn(stage);
    let wanted = format!("The limits are from {from}. They couldn't be read again: The server is busy.");
    assert!(words(&mut drawn).contains(&wanted), "{}", words(&mut drawn));
    drawn.update(|s, tx| hear(s, &known, tx));
    drawn.frame(0.1);
    assert!(!words(&mut drawn).contains("The limits are from"));
}

#[test]
fn nothing_moves_in_the_palette_when_something_changes_behind_it() {
    let mut drawn = drawn(project(Look::dark()));
    drawn.state.hear(Update::Works { session: LIGHTHOUSE_COORDINATOR.into(), works: true });
    ctrl(&mut drawn, 'k');
    let titles = |s: &Window| -> Vec<String> {
        s.part.finder.as_ref().unwrap().found().iter().map(|found| found.title.clone()).collect()
    };
    let before = titles(&drawn.state);
    let at = before.iter().position(|title| title == "/stop").expect("it works");
    (0..at).for_each(|_| press(&mut drawn, Key::Down, Mods::NONE));
    let done = Update::Works { session: LIGHTHOUSE_COORDINATOR.into(), works: false };
    let told = types::Session { id: "ses_new".into(), title: "tides".into(), ..Default::default() };
    let told = Update::Session(Box::new(types::Session { directory: folder("Garden"), ..told }));
    drawn.update(|s, tx| {
        for update in [&done, &told] {
            s.hear(update.clone());
            hear(s, update, tx);
        }
    });
    drawn.frame(0.1);
    let after = titles(&drawn.state);
    assert_eq!(after[..before.len()], before[..], "every row is where it was");
    assert!(after[before.len()..].contains(&"#tides".to_owned()), "what is new comes after them");
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done, [Done::Inserted(LIGHTHOUSE_COORDINATOR.into(), host::Insert::Text("/stop".into()))]);
}

#[test]
fn a_night_with_nobody_at_the_window_stays_new() {
    // Home stays in front all night, and in the second case it comes to the front again while everybody sleeps.
    for comes_again in [false, true] {
        let mut stage = start(Look::dark());
        let later = |s: &mut Window, by: types::Time| {
            s.now += by;
            s.clock += by as f64 / 1_000.0;
            timeline::poll(s, &mut Tx::default());
        };
        stay(&mut stage, Place::Home, 12_000, false);
        let evening = stage.now;
        later(&mut stage, bits::HOUR);
        let event = stage.now;
        if comes_again {
            stage.part.away = true;
            later(&mut stage, bits::HOUR);
            stage.part.away = false;
        }
        (0..60).for_each(|_| later(&mut stage, bits::MINUTE));
        assert!(timeline::line(&stage) <= evening);
        // In the morning somebody clicks.
        timeline::touch(&mut stage);
        assert!(timeline::line(&stage) <= evening && evening < event, "it came to the front again: {comes_again}");
    }
}

#[test]
fn a_pointer_that_moved_and_ten_seconds_are_a_look() {
    // One report of where it is isn't a move.
    for (moves, counts) in [(0, false), (1, false), (2, true)] {
        let mut drawn = drawn(start(Look::dark()));
        let left = drawn.state.part.kept.timeline.last;
        (0..moves).for_each(|step| {
            drawn.pointer_move(700.0 + step as f32, 300.0);
            drawn.frame(1.0 / 60.0);
        });
        (0..12).for_each(|_| {
            drawn.frame(1.0);
        });
        assert_eq!(drawn.state.part.kept.timeline.last != left, counts, "{moves} moves");
    }
}

#[test]
fn the_harness_hears_at_the_start_whether_interrupted_work_goes_on() {
    for go_on in [true, false] {
        let mut stage = Window::new(State::default(), Look::dark(), &sample::told(), Place::Home);
        stage.settings.go_on = go_on;
        (0..3).for_each(|_| _ = poll(&mut stage, &mut Tx::default()));
        let said = stage.done.iter().filter(|done| matches!(done, Done::Sent(Command::GoOnAfterRestart(_))));
        assert_eq!(said.collect::<Vec<_>>(), [&Done::Sent(Command::GoOnAfterRestart(go_on))], "once");
    }
}

#[test]
fn limits_that_came_only_in_part_are_new_and_say_what_is_missing() {
    let mut stage = project(Look::dark());
    turn_to(&mut stage, Place::Usage);
    stage.place = Place::Usage;
    let limit = types::Limit { name: "Week".into(), percent: Some(64.0), ..Default::default() };
    let plan = types::Plan { provider: "one".into(), name: "One".into(), limits: vec![limit], resets: None };
    // The adapter first says what it could read, and then why the rest is missing.
    let ticket = types::Ticket(1);
    assert_eq!(stage.done[0], Done::Sent(Command::Limits));
    let why = types::Refusal::Failed("The other program didn't answer.".into());
    for update in [Update::Limits(vec![plan]), Update::Refused { ticket, why }] {
        stage.hear(update.clone());
        hear(&mut stage, &update, &mut Tx::default());
    }
    let said = words(&mut drawn(stage));
    assert!(said.contains("Not all limits could be read: The other program didn't answer."), "{said}");
    assert!(!said.contains("The limits are from"), "{said}");
}

#[test]
fn the_mark_at_the_edge_can_be_seen_and_is_longer_on_the_open_project() {
    thread_local! {
        static TALL: std::cell::Cell<[Option<f32>; 3]> = const { std::cell::Cell::new([None; 3]) };
    }
    fn measured(s: &Window, cx: &mut rune::Cx<Window>) -> rune::El {
        let keys = ["project-/work/garden-news", "project-/work/lighthouse-here", "project-/work/orchard-bar"];
        TALL.set(keys.map(|key| cx.layout_size(key).map(|[_, tall]| tall)));
        draw(s, cx)
    }
    let mut drawn = host::draw(project(Look::dark()), SIZE, measured);
    for _ in 0..60 {
        drawn.update(|s, _| s.now += 1);
        drawn.frame(1.0 / 60.0);
    }
    let [news, open, quiet] = TALL.get().map(|tall| tall.expect("the mark is there"));
    assert!((4.0..20.0).contains(&news) && open > 2.0 * news && quiet == 0.0, "{news}, {open}, {quiet}");
}

#[test]
fn what_agents_have_to_work_with_opens_for_one_project_and_for_all() {
    let mut stage = project(Look::dark());
    stage.place = Place::Session("ses_garden".into());
    let mut one = drawn(stage);
    click(&mut one, "project-menu");
    settle(&mut one);
    click(&mut one, "menu-setup");
    assert!(matches!(one.state.done.last(), Some(Done::Went(Place::Setup(Some(home)))) if home.contains("garden")));
    let mut stage = project(Look::dark());
    turn_to(&mut stage, Place::Settings);
    stage.place = Place::Settings;
    settings::open_at(&mut stage, Some("agents"));
    let mut all = drawn_in(stage, (1300.0, 2400.0));
    settle(&mut all);
    click(&mut all, "open-setup");
    assert_eq!(all.state.done.last(), Some(&Done::Went(Place::Setup(None))));
}

#[test]
fn the_icon_in_a_projects_folder_shows_where_it_has_no_picture_and_no_color() {
    const FLOWER: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'><path d='M0 0h8v8H0z'/></svg>";
    let mut stage = project(Look::dark());
    let own = icons::picture(&stage, &folder("Garden")).unwrap().clone();
    for name in ["Garden", "Harbor", "Museum"] {
        found_icon(&mut stage, &folder(name), FLOWER.into());
    }
    poll(&mut stage, &mut Tx::default());
    assert!(stage.part.pictures.wait());
    assert!(icons::picture(&stage, &folder("Harbor")).is_some());
    assert!(icons::picture(&stage, &folder("Museum")).is_none(), "somebody chose a color for its letters");
    let garden = icons::picture(&stage, &folder("Garden")).unwrap();
    assert_eq!(garden.pixels().size(), own.pixels().size());
    // One that isn't a picture leaves the letters.
    found_icon(&mut stage, &folder("Harbor"), (&b"no picture"[..]).into());
    poll(&mut stage, &mut Tx::default());
    stage.part.pictures.wait();
    assert!(icons::picture(&stage, &folder("Harbor")).is_none());
}

#[test]
fn versions_are_looked_for_once_a_day_when_the_user_wants_that() {
    let asked = |s: &Window| s.done.iter().filter(|done| **done == Done::Sent(Command::Versions)).count();
    let tx = &mut Tx::default();
    for wanted in [true, false] {
        let mut stage = project(Look::dark());
        stage.settings.look_for_updates = wanted;
        poll(&mut stage, tx);
        assert_eq!(asked(&stage), 0, "nobody was heard yet");
        for _ in 0..3 {
            hear(&mut stage, &Update::Connected, tx);
            poll(&mut stage, tx);
        }
        assert_eq!(asked(&stage), usize::from(wanted), "a lost connection is no reason to look again");
        stage.now += bits::DAY;
        poll(&mut stage, tx);
        assert_eq!(asked(&stage), 2 * usize::from(wanted));
    }
}

#[test]
fn the_settings_page_looks_for_versions_and_says_why_it_has_none() {
    let mut stage = crate::scenes::settings(Look::dark());
    stage.settings.look_for_updates = false;
    settings::open_at(&mut stage, Some("versions"));
    let mut drawn = drawn_in(stage, (1300.0, 2400.0));
    settle(&mut drawn);
    drawn.state.done.clear();
    click(&mut drawn, "look-now");
    assert_eq!(drawn.state.done, [Done::Sent(Command::Versions)]);
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("Looking…"));
    click(&mut drawn, "look-now");
    assert_eq!(drawn.state.done.len(), 1, "it looks already");
    let refused =
        Update::Refused { ticket: types::Ticket(1), why: types::Refusal::Failed("The program is broken.".into()) };
    assert!(shows_itself(&drawn.state, &refused));
    drawn.update(|s, tx| hear(s, &refused, tx));
    drawn.frame(0.1);
    let said = words(&mut drawn);
    assert!(said.contains("The versions couldn't be read: The program is broken.") && said.contains("Look now"));
}

/// Another window of the same user, `later` than `s`.
fn next_window(s: &Window, later: types::Time) -> Window {
    let mut next = Window::new(State::default(), Look::dark(), &sample::told(), Place::Home);
    next.store.arrange(&[]);
    next.kept = s.kept.clone();
    next.now = s.now + later;
    hear(&mut next, &Update::Connected, &mut Tx::default());
    poll(&mut next, &mut Tx::default());
    next
}

#[test]
fn what_a_look_for_versions_found_lasts_into_the_next_window() {
    let tx = &mut Tx::default();
    let looked = |s: &Window| s.done.contains(&Done::Sent(Command::Versions));
    let shown = |s: &mut Window| {
        (s.place, s.part.page) = (Place::Settings, Page::Settings);
        poll(s, &mut Tx::default());
        words(&mut host::draw(project_with(s), (1300.0, 2400.0), draw))
    };
    let mut first = next_window(&project(Look::dark()), 0);
    assert!(looked(&first));
    let new = types::ModelChoice { provider: "p".into(), id: "a/new".into(), effort: None };
    let version = |installed: &str, newest: &str| (Some(installed.to_owned()), Some(newest.to_owned()));
    let program = |name: &str, (installed, newest)| types::Version { program: name.into(), installed, newest };
    let programs = vec![program("One", version("1.0.9", "1.0.10")), program("Two", version("9.1.0", "2.1.358"))];
    hear(&mut first, &Update::Versions(types::Versions { programs, models: vec![new] }), tx);
    poll(&mut first, tx);

    // Within the day nobody asks again, and what was found is there, with the model that nobody has seen.
    let mut second = next_window(&first, bits::HOUR);
    assert!(!looked(&second));
    let said = shown(&mut second);
    assert!(said.contains("1.0.9, 1.0.10 is out") && said.contains("Looked 1 h ago"), "{said}");
    assert!(said.contains("9.1.0, higher than 2.1.358") && !said.contains("2.1.358 is out"), "{said}");
    assert!(said.contains("p/a/new"), "{said}");
    // Whoever opens the page for something else may not have seen it, so it stays.
    second.place = Place::Home;
    poll(&mut second, tx);
    assert!(shown(&mut next_window(&second, bits::HOUR)).contains("p/a/new"));
    assert!(looked(&next_window(&second, bits::DAY)), "a day later it looks again");
    // After a week it is no news any more.
    assert!(shown(&mut next_window(&first, 6 * bits::DAY)).contains("p/a/new"));
    assert!(!shown(&mut next_window(&first, 8 * bits::DAY)).contains("p/a/new"));
    // A clock that was wrong once must not keep the app from looking.
    assert!(looked(&next_window(&first, -30 * bits::DAY)));
}

/// The settings page of `s`, for a second drawing.
fn project_with(s: &Window) -> Window {
    let mut stage = project(Look::dark());
    (stage.now, stage.place, stage.part.page) = (s.now, Place::Settings, Page::Settings);
    stage.part.kept = s.part.kept.clone();
    settings::open_at(&mut stage, Some("versions"));
    stage
}

#[test]
fn the_palette_keeps_its_words_and_no_row_of_a_conversation_that_goes() {
    let mut drawn = drawn(project(Look::dark()));
    ctrl(&mut drawn, 'k');
    write(&mut drawn, "a");
    drawn.frame(0.1);
    let gone = |drawn: &mut Runtime<Window>, id: &str| {
        drawn.update(|s, tx| hear(s, &Update::Gone(id.into()), tx));
        let finder = drawn.state.part.finder.as_ref().expect("it stays open");
        assert_eq!(finder.query.text, "a");
        finder.found().is_empty()
    };
    assert!(!gone(&mut drawn, "ses_garden"), "that is another one");
    assert!(gone(&mut drawn, LIGHTHOUSE_COORDINATOR));
}

#[test]
fn a_command_that_can_do_nothing_now_says_why_and_does_nothing() {
    let mut stage = project(Look::dark());
    stage.part.no_text_box = true;
    let mut drawn = drawn(stage);
    ctrl(&mut drawn, 'k');
    write(&mut drawn, "/model");
    assert!(words(&mut drawn).contains("Answer what waits here first."));
    press(&mut drawn, Key::Enter, Mods::NONE);
    click(&mut drawn, "found-0");
    assert!(drawn.state.done.is_empty() && drawn.state.part.finder.is_some());
}

/// On a phone with large letters two lines held little more than "Wants to run".
#[test]
fn a_command_that_waits_has_three_lines_on_home() {
    let high = |command: String| {
        let mut stage = start(Look::dark());
        let types::Ask::Approval(asks) = types::recordings::approval().ask else { panic!("it is an approval") };
        let ask = types::Ask::Approval(types::Approval { resources: vec![command], ..asks });
        let request = types::Request { id: "per_long".into(), ask, ..types::recordings::approval() };
        stage.hear(Update::Asked(request));
        let mut drawn = drawn(stage);
        settle(&mut drawn);
        let row = drawn.elements().into_iter().find(|one| one.key.as_deref() == Some("waits-per_long"));
        row.expect("it waits on Home").rect[3]
    };
    let more = high("git push origin lamp ".repeat(50)) - high("ls".into());
    let line = rune::text::measure("ls", &[], look::text::NAME, None).1;
    // The short one is as high as its picture, which is a little more than its lines.
    assert!(more > 1.5 * line, "{more} is not two more lines of {line}");
}

#[test]
fn a_question_stays_until_it_is_answered_and_stands_on_home_too() {
    let mut stage = start(Look::dark());
    let note = crate::scenes::question();
    let key = note.key.clone();
    show_note(&mut stage, note.clone());
    let news = Note { key: "news".into(), choices: Vec::new(), ..note.clone() };
    for nth in 0..5 {
        show_note(&mut stage, Note { key: format!("news {nth}"), ..news.clone() });
    }
    assert_eq!(notes::questions(&stage), 1, "others don't push it out");
    let mut drawn = drawn(stage);
    // The others go by themselves.
    drawn.frame(20.0);
    let (corner, home) = (format!("note-stop-{key}"), format!("home-stop-{key}"));
    settle(&mut drawn);
    assert!(drawn.find("note-news 4").is_none() && drawn.find(&home).is_some());
    assert_eq!(says(&drawn, "Home"), ["Home: 3 need you"]);
    assert!(
        drawn.find(&corner).is_none() && !covers(&drawn.state),
        "Home shows it once, and nothing lies over the page"
    );
    // Anywhere else it is over the window.
    drawn.update(|s, _| s.place = Place::Session(LIGHTHOUSE_COORDINATOR.into()));
    settle(&mut drawn);
    assert!(drawn.find(&corner).is_some() && drawn.find(&home).is_none());
    assert!(covers(&drawn.state));
    // Closed, it is still on Home, and stays closed when it comes again.
    click(&mut drawn, &format!("close-note-{key}"));
    drawn.update(|s, _| show_note(s, note.clone()));
    settle(&mut drawn);
    assert!(drawn.find(&corner).is_none());
    assert!(!covers(&drawn.state), "nothing is over the window any more");
    drawn.update(|s, _| s.place = Place::Home);
    settle(&mut drawn);
    assert!(drawn.find(&home).is_some());
    click(&mut drawn, &home);
    click(&mut drawn, &format!("home-go_on-{key}"));
    assert_eq!(chosen_in_notes(&mut drawn.state), [Chosen { key: key.clone(), choice: "stop".into() }], "once");
    assert!(chosen_in_notes(&mut drawn.state).is_empty());
    assert!(drawn.state.done.is_empty(), "a button doesn't open what the note is about");
    // It didn't arrive, so it can be given again.
    drawn.update(|s, _| not_passed_on(s, &key));
    settle(&mut drawn);
    click(&mut drawn, &format!("home-go_on-{key}"));
    assert_eq!(chosen_in_notes(&mut drawn.state), [Chosen { key: key.clone(), choice: "go_on".into() }]);
    drawn.update(|s, _| take_back_note(s, &key));
    settle(&mut drawn);
    assert!(drawn.find(&home).is_none());
    assert_eq!(says(&drawn, "Home"), ["Home: 2 need you"]);
}

#[test]
fn versions_that_somebody_else_looks_for_are_no_news_twice() {
    let tx = &mut Tx::default();
    let new = types::ModelChoice { provider: "p".into(), id: "new".into(), effort: None };
    let one = types::Version { program: "One".into(), installed: Some("1.0".into()), newest: Some("1.0".into()) };
    let found = types::Versions { programs: vec![one], models: vec![new] };
    let mut stage = project(Look::dark());
    delivers(&mut stage, true);
    hear(&mut stage, &Update::Connected, tx);
    poll(&mut stage, tx);
    assert!(!stage.done.contains(&Done::Sent(Command::Versions)), "the other program asks");
    let fresh = |s: &Window| s.part.kept.updates.models.values().filter(|at| s.now - **at < bits::DAY).count();
    delivered_versions(&mut stage, found.clone(), true);
    poll(&mut stage, tx);
    assert_eq!(fresh(&stage), 1);
    let looked = stage.part.kept.updates.at;
    // Each window that starts is told the same, for as long as that program runs.
    stage.now += 30 * bits::DAY;
    delivered_versions(&mut stage, found, false);
    poll(&mut stage, tx);
    assert_eq!((fresh(&stage), stage.part.kept.updates.at), (0, looked));
    // Without it the window looks itself, but not while everything rests.
    delivers(&mut stage, false);
    rest(&mut stage, true);
    poll(&mut stage, tx);
    assert!(!stage.done.contains(&Done::Sent(Command::Versions)));
    rest(&mut stage, false);
    poll(&mut stage, tx);
    assert!(stage.done.contains(&Done::Sent(Command::Versions)));
}

#[test]
fn a_look_without_a_network_counts_for_nothing_and_is_made_again_soon() {
    let tx = &mut Tx::default();
    let told = |newest: Option<&str>| {
        let (program, installed, newest) = ("One".into(), Some("1.0".into()), newest.map(str::to_owned));
        Update::Versions(types::Versions {
            programs: vec![types::Version { program, installed, newest }],
            models: Vec::new(),
        })
    };
    let asked = |s: &Window| s.done.iter().filter(|done| **done == Done::Sent(Command::Versions)).count();
    let mut stage = project(Look::dark());
    hear(&mut stage, &Update::Connected, tx);
    poll(&mut stage, tx);
    for (answer, wait, times) in [(Some("1.1"), bits::DAY, 2), (None, bits::HOUR, 3), (Some("1.2"), bits::HOUR, 3)] {
        hear(&mut stage, &told(answer), tx);
        poll(&mut stage, tx);
        let known = stage.part.kept.updates.programs["One"].newest.clone();
        assert_eq!(known.as_deref(), answer.or(Some("1.1")), "what was known stays");
        stage.now += wait;
        poll(&mut stage, tx);
        assert_eq!(asked(&stage), times, "after {answer:?}");
    }
}

/// The task and what the user did with it, out of the event that says so in their name.
fn users_word(change: &tracker::Change) -> (String, tracker::Happened) {
    let tracker::Change::Save { id, content: tracker::Content::Event(event), revision: 0 } = change else {
        panic!("{change:?}")
    };
    assert!(id.starts_with("event_") && event.who == tracker::Author::User);
    (event.task.clone().unwrap(), event.what)
}

/// The window with a Worker of its own for the task that waits for the user, in `state`.
fn worked_on(state: tracker::TaskState, events: Vec<tracker::Record>) -> Window {
    let change = |task: &mut tracker::Task| (task.state, task.session) = (state, Some("ses_first_room".into()));
    let mut stage = waiting_task(change, events);
    let mut info = stage.store.session("ses_first_room").unwrap().clone();
    info.directory = "/trees/lamp".into();
    stage.hear(Update::Session(Box::new(info)));
    stage
}

#[test]
fn a_task_is_stopped_at_once_and_says_when_its_worker_ended() {
    use tracker::{Change, Content, Happened, TaskState};
    let (key, again) = ("stop-task_next_0", "start-task_next_0");
    let mut stage = worked_on(TaskState::Working, vec![]);
    stage.hear(Update::Works { session: "ses_first_room".into(), works: true });
    let from = stage.store.records.get("task_next_0").unwrap().clone();
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    assert!(drawn.find(again).is_none());
    click(&mut drawn, key);
    let [Done::Saved(word), Done::Saved(Change::Save { id, content, revision })] = &drawn.state.done[..] else {
        panic!("{:?}", drawn.state.done)
    };
    assert_eq!(users_word(word), ("task_next_0".into(), Happened::Failed));
    let Content::Task(mut before) = from.content.clone() else { panic!("it is a task") };
    before.state = TaskState::Failed;
    assert_eq!((&**id, content, *revision), ("task_next_0", &Content::Task(before), from.revision), "only its state");
    let (word, content) = (word.clone(), content.clone());
    drawn.frame(1.0 / 60.0);
    assert!(words(&mut drawn).contains("stopping…") && drawn.find(key).is_none());
    // The tracker has it, and the Worker still goes on.
    let Change::Save { id, content: event, .. } = word else { panic!("it was saved") };
    let news = [
        tracker::Update::Record(Box::new(tracker::sample(&id, tracker::Author::User, from.changed.at, event))),
        tracker::Update::Record(Box::new(tracker::Record { revision: from.revision + 1, content, ..from })),
        tracker::Update::Done(types::Ticket(2)),
    ];
    drawn.update(|s, tx| {
        for update in &news {
            s.hear_tracker(update.clone());
            hear_tracker(s, update, tx);
        }
        s.now = s.store.records.get("task_next_0").unwrap().changed.at;
    });
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("stopping…") && drawn.find(again).is_none());
    drawn.update(|s, _| s.hear(Update::Works { session: "ses_first_room".into(), works: false }));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(!said.contains("stopping…") && said.contains(", stopped") && drawn.find(again).is_some(), "{said}");
    assert!(said.contains("Its separate copy of the project stays, with what isn't committed: /trees/lamp"), "{said}");
    assert_eq!(said.matches("commit stays in").count(), 0, "only for what the user stopped");
    let entries = timeline::entries(&drawn.state);
    let said = timeline::summary(&drawn.state, &entries, timeline::line(&drawn.state));
    assert!(said.contains("1 stopped"), "and it didn't fail: {said}");
}

/// Somebody else changed the task just then. It is stopped as it is now, and only its state changes.
#[test]
fn a_stop_that_met_another_change_is_made_again() {
    use tracker::{Change, Content, TaskState};
    let mut stage = worked_on(TaskState::Working, vec![]);
    let from = stage.store.records.get("task_next_0").unwrap().clone();
    stage.done.clear();
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    click(&mut drawn, "stop-task_next_0");
    drawn.state.done.clear();
    let refused = tracker::Update::Refused { ticket: types::Ticket(2), why: types::Refusal::Changed("no".into()) };
    assert!(stops_again(&drawn.state, &refused));
    drawn.update(|s, tx| hear_tracker(s, &refused, tx));
    settle(&mut drawn);
    assert!(drawn.state.done.is_empty(), "it isn't known yet what the task is now");
    assert!(words(&mut drawn).contains("stopping…"));
    let Content::Task(mut task) = from.content.clone() else { panic!("it is a task") };
    task.goal = "Another goal".into();
    let now = tracker::Record { revision: from.revision + 3, content: Content::Task(task.clone()), ..from.clone() };
    drawn.update(|s, _| s.hear_tracker(tracker::Update::Record(Box::new(now.clone()))));
    settle(&mut drawn);
    task.state = TaskState::Failed;
    let again = Change::Save { id: from.id.clone(), content: Content::Task(task), revision: from.revision + 3 };
    assert_eq!(drawn.state.done, [Done::Saved(again)], "once, and without another word of the user");
}

/// Both clicks can come before the window draws again.
#[test]
fn a_double_click_stops_and_starts_a_task_once() {
    for (state, key) in [(tracker::TaskState::Working, "stop"), (tracker::TaskState::Next, "start")] {
        let stage = waiting_task(|task| task.state = state, vec![]);
        let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
        settle(&mut drawn);
        let (x, y) = drawn.find(&format!("{key}-task_next_0")).unwrap();
        for _ in 0..2 {
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
        }
        settle(&mut drawn);
        assert_eq!(drawn.state.done.len(), 2, "the user's word and the task, once each: {:?}", drawn.state.done);
    }
}

/// The tracker takes what was saved with these events, and says it to the window.
fn saves_events(s: &mut Window) {
    let events = s.done.iter().filter_map(|done| match done {
        Done::Saved(tracker::Change::Save { id, content: content @ tracker::Content::Event(_), .. }) => {
            Some(tracker::sample(id, tracker::Author::User, s.now, content.clone()))
        }
        _ => None,
    });
    let events: Vec<_> = events.collect();
    events.into_iter().for_each(|event| s.hear_tracker(tracker::Update::Record(Box::new(event))));
}

fn removed(s: &Window) -> usize {
    s.done
        .iter()
        .filter(|done| matches!(done, Done::Saved(tracker::Change::Remove { id, .. }) if id.starts_with("event_")))
        .count()
}

/// Another window stopped it, or it was done just then: there is nothing left to stop. The plugin for tasks goes by the
/// user's word, so the word that came after the end of the work is taken back.
#[test]
fn a_stop_that_came_too_late_leaves_the_task_as_it_ended() {
    use tracker::{Content, TaskState};
    for (state, untrue) in [(TaskState::Failed, 0), (TaskState::Done, 1)] {
        let stage = worked_on(TaskState::Working, vec![]);
        let from = stage.store.records.get("task_next_0").unwrap().clone();
        let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
        settle(&mut drawn);
        click(&mut drawn, "stop-task_next_0");
        let Content::Task(mut task) = from.content.clone() else { panic!("it is a task") };
        task.state = state;
        let now = tracker::Record { revision: from.revision + 1, content: Content::Task(task), ..from };
        let refused = tracker::Update::Refused { ticket: types::Ticket(2), why: types::Refusal::Changed("no".into()) };
        drawn.update(|s, tx| {
            s.hear_tracker(tracker::Update::Record(Box::new(now.clone())));
            hear_tracker(s, &refused, tx);
        });
        settle(&mut drawn);
        assert_eq!(removed(&drawn.state), 0, "the window hasn't heard of the event yet");
        drawn.update(|s, _| saves_events(s));
        settle(&mut drawn);
        assert_eq!((removed(&drawn.state), drawn.state.done.len()), (untrue, 2 + untrue), "{:?}", drawn.state.done);
        assert!(!words(&mut drawn).contains("stopping…"));
    }
}

/// The window that wrote it ended before it could take it back.
#[test]
fn a_new_window_takes_back_a_stop_that_came_after_the_task_was_done() {
    use tracker::{Author, Record, TaskState, Update as Tracked};
    let removes = |state: TaskState, task_at: u64, word: Record| {
        let mut stage = worked_on(state, vec![word]);
        let mut all: Vec<Record> = stage.store.records.iter().cloned().collect();
        all.iter_mut().filter(|record| record.id == "task_next_0").for_each(|record| record.revision = task_at);
        let update = Tracked::All(all);
        stage.hear_tracker(update.clone());
        hear_tracker(&mut stage, &update, &mut Tx::default());
        (0..3).for_each(|_| _ = poll(&mut stage, &mut Tx::default()));
        removed(&stage)
    };
    let word = Record { revision: 9, ..sample::stopped("task_next_0") };
    assert_eq!(removes(TaskState::Done, 8, word.clone()), 1);
    assert_eq!(removes(TaskState::Done, 10, word.clone()), 0, "an agent said so after the stop");
    assert_eq!(removes(TaskState::Failed, 8, word.clone()), 0, "it was stopped");
    let mut agents = word;
    agents.made.by = Author::Agent("ses_first_room".into());
    assert_eq!(removes(TaskState::Done, 8, agents), 0, "that isn't the user's");
}

#[test]
fn a_start_that_was_refused_did_not_happen() {
    let changed = types::Refusal::Changed("no".into());
    for (why, untrue) in [(changed, 1), (types::Refusal::Unsure("Nobody knows.".into()), 0)] {
        let mut drawn = list_in(List::Tasks, all_open(crate::scenes::work(Look::dark())), (1300.0, 3000.0));
        settle(&mut drawn);
        click(&mut drawn, "start-task_next_2");
        let refused = tracker::Update::Refused { ticket: types::Ticket(2), why };
        drawn.update(|s, tx| {
            saves_events(s);
            hear_tracker(s, &refused, tx);
        });
        settle(&mut drawn);
        assert_eq!(removed(&drawn.state), untrue);
    }
}

/// The plugin for tasks ends the Worker's run when it sees the user's word. Where nobody does that, the window does.
#[test]
fn a_task_is_stopped_without_the_plugin_too_but_not_without_the_server() {
    let clicked = |updates: Vec<Update>| {
        let mut stage = worked_on(tracker::TaskState::Working, vec![]);
        updates.into_iter().for_each(|update| stage.hear(update));
        let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
        settle(&mut drawn);
        click(&mut drawn, "stop-task_next_0");
        settle(&mut drawn);
        (words(&mut drawn).contains("stopping…"), std::mem::take(&mut drawn.state.done))
    };
    let (stops, done) = clicked(vec![]);
    assert!(stops && matches!(&done[..], [Done::Saved(_), Done::Saved(_)]), "the plugin does it: {done:?}");
    let without = Update::Catalog { directory: folder("Lighthouse"), catalog: Ok(types::Catalog::default()) };
    let (stops, done) = clicked(vec![without]);
    let ends = Done::Sent(Command::Stop { session: "ses_first_room".into() });
    assert!(stops && done.len() == 3 && done[0] == ends, "{done:?}");
    let (stops, done) = clicked(vec![Update::Offline("gone".into())]);
    assert!(!stops && matches!(&done[..], [Done::Said(why)] if why.contains("can't be reached")), "{done:?}");
}

#[test]
fn a_click_that_did_not_count_says_so_for_a_moment() {
    const SAID: &str = "it had just changed, click again";
    let note = crate::scenes::question();
    for (on_list, button) in [(false, format!("home-stop-{}", note.key)), (true, "stop-task_next_0".into())] {
        let stage = worked_on(tracker::TaskState::Working, vec![]);
        let size = (1300.0, 3000.0);
        let mut drawn = if on_list { list_in(List::Tasks, stage, size) } else { drawn_in(stage, size) };
        // The row has just come, or the note.
        if !on_list {
            settle(&mut drawn);
            let shown = note.clone();
            drawn.update(move |s, _| show_note(s, shown));
            drawn.frame(1.0 / 60.0);
        }
        assert!(!words(&mut drawn).contains(SAID));
        click(&mut drawn, &button);
        assert!(words(&mut drawn).contains(SAID), "{button}");
        // It goes by itself, also when nobody touches the window.
        drawn.frame(4.0);
        settle(&mut drawn);
        assert!(!words(&mut drawn).contains(SAID));
        assert!(drawn.state.done.is_empty() && chosen_in_notes(&mut drawn.state).is_empty());
    }
}

/// Nothing ran when the task was stopped, so no run ends after that. The window saw when the next one began.
#[test]
fn a_stopped_task_whose_worker_only_waited_is_stopped() {
    let word = sample::stopped("task_next_0");
    let with = |after: types::Time| {
        let mut stage = worked_on(tracker::TaskState::Failed, vec![word.clone()]);
        stage.hear(Update::Works { session: "ses_first_room".into(), works: false });
        stage.now = word.made.at + after;
        let works = Update::Works { session: "ses_first_room".into(), works: true };
        for update in [Update::AllSessions, works] {
            stage.hear(update.clone());
            hear(&mut stage, &update, &mut Tx::default());
        }
        stage.now = word.made.at + 37_000;
        // It is told again while the same run goes on.
        hear(&mut stage, &Update::Works { session: "ses_first_room".into(), works: true }, &mut Tx::default());
        let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
        settle(&mut drawn);
        (words(&mut drawn).contains("stopping…"), drawn.find("start-task_next_0").is_some())
    };
    assert_eq!(with(10_000), (false, true), "it was written to again");
    assert_eq!(with(-10_000), (true, false), "it began before the stop");
}

/// Its run began at a time that this window doesn't know, so it may be the task's.
#[test]
fn a_new_window_does_not_take_an_old_run_for_a_new_one() {
    let word = sample::stopped("task_next_0");
    let mut stage = worked_on(tracker::TaskState::Failed, vec![word.clone()]);
    stage.now = word.made.at + 10_000;
    for update in [Update::Works { session: "ses_first_room".into(), works: true }, Update::AllSessions] {
        stage.hear(update.clone());
        hear(&mut stage, &update, &mut Tx::default());
    }
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("stopping…"));
}

/// The Worker works when the user writes to it again, and also when nobody stopped it.
#[test]
fn a_stopped_task_says_whether_its_worker_goes_on() {
    let word = sample::stopped("task_next_0");
    let at = word.made.at;
    let with = |ended: Option<types::Time>, now: types::Time| {
        let mut stage = worked_on(tracker::TaskState::Failed, vec![word.clone()]);
        let mut info = stage.store.session("ses_first_room").unwrap().clone();
        info.idle = ended;
        stage.hear(Update::Session(Box::new(info)));
        stage.hear(Update::Works { session: "ses_first_room".into(), works: true });
        stage.now = now;
        let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
        settle(&mut drawn);
        let said = words(&mut drawn);
        let says = ["stopping…", "stopped, but its agent still works", ", stopped\n"].map(|one| said.contains(one));
        (says, drawn.find("start-task_next_0").is_some())
    };
    for before in [None, Some(at - 1)] {
        assert_eq!(with(before, at + bits::MINUTE - 1), ([true, false, false], false));
        assert_eq!(with(before, at + bits::MINUTE), ([false, true, false], true), "nobody knows whose run that is");
    }
    assert_eq!(
        with(Some(at + 1), at + bits::HOUR),
        ([false, false, true], true),
        "it ended, and works on something else"
    );
}

/// Another agent asks something, which stands above the tasks and moves them down.
fn asks_more(s: &mut Window, at: usize) {
    let id = format!("per_more_{at}");
    s.hear(Update::Asked(types::Request { id, session: Some("ses_garden".into()), ..types::recordings::approval() }));
}

/// Something comes above the tasks between the two clicks: the button of another one comes under the pointer.
#[test]
fn a_double_click_never_stops_another_task() {
    let mut stage = crate::scenes::work(Look::dark());
    let few = stage.store.records.iter().filter(|record| match &record.content {
        tracker::Content::Event(_) => false,
        tracker::Content::Task(_) => record.id.starts_with("task_next"),
        _ => true,
    });
    let mut few: Vec<tracker::Record> = few.cloned().collect();
    for record in &mut few {
        if let tracker::Content::Task(task) = &mut record.content {
            (task.state, task.session) = (tracker::TaskState::Working, Some("ses_first_room".into()));
        }
    }
    stage.hear_tracker(tracker::Update::All(few));
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let place = |drawn: &Runtime<Window>, task: u8| drawn.find(&format!("stop-task_next_{task}")).unwrap();
    let (x, y) = place(&drawn, 3);
    let above = place(&drawn, 2).1;
    let press = |drawn: &mut Runtime<Window>, y: f32| {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
    };
    press(&mut drawn, y);
    assert_eq!(drawn.state.done.len(), 2);
    drawn.update(|s, _| {
        saves_events(s);
        task::show_all(s, "task_next_1", true);
    });
    drawn.frame(1.0 / 60.0);
    let moved = place(&drawn, 2).1;
    assert!(moved > above, "what stands above grew, from {above} to {moved}");
    // As if the button of the other task had come exactly there.
    press(&mut drawn, moved);
    assert_eq!(drawn.state.done.len(), 2, "that click was meant for what stood there before");
    assert!(words(&mut drawn).contains("it had just changed, click again"));
    settle(&mut drawn);
    let there = place(&drawn, 2).1;
    press(&mut drawn, there);
    assert_eq!(drawn.state.done.len(), 4, "now it is meant");
}

/// Many agents make the page above the tasks longer all the time. The button under the pointer stays there, so it can be
/// clicked.
#[test]
fn a_task_can_be_started_while_the_page_moves() {
    // With the pointer beside the button the page moves on.
    // In one column and in three.
    for wide in [900.0, 1700.0] {
        page_grows(true, wide);
        let mut drawn = page_grows(false, wide);
        let (x, y) = drawn.find("start-task_next_0").unwrap();
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
        assert_eq!(drawn.state.done.len(), 2, "{:?}", drawn.state.done);
    }
}

/// Puts the pointer on the button to stop a task, and away again when it `leaves`. Then the page grows above it.
fn page_grows(leaves: bool, wide: f32) -> Runtime<Window> {
    let stage = waiting_task(|_| {}, vec![]);
    // Lower than the page, so that it scrolls.
    let mut drawn = drawn_in(stage, (wide, 380.0));
    settle(&mut drawn);
    drawn.update(|_, tx| tx.scroll_into_view("start-task_next_0"));
    settle(&mut drawn);
    let place = |drawn: &Runtime<Window>| drawn.find("start-task_next_0").unwrap();
    let (x, y) = place(&drawn);
    drawn.pointer_move(x, y);
    drawn.frame(1.0 / 60.0);
    if leaves {
        drawn.pointer_move(x - 400.0, y);
        drawn.frame(1.0 / 60.0);
    }
    for at in 0..10 {
        drawn.update(|s, _| asks_more(s, at));
        // Every 300 ms.
        (0..18).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        assert!(leaves || (place(&drawn).1 - y).abs() < 1.0, "it moved from {y} to {}", place(&drawn).1);
    }
    let moved = drawn.find("start-task_next_0").is_none_or(|(_, now)| (now - y).abs() > 1.0);
    assert_eq!(moved, leaves);
    drawn
}

/// On a phone there is no room for it beside the button.
#[test]
fn a_click_that_did_not_count_moves_neither_the_title_nor_the_button() {
    let size = (390.0, 5000.0);
    for (mut drawn, key) in [
        (list_in(List::Tasks, worked_on(tracker::TaskState::Working, vec![]), size), "stop-task_next_0"),
        (drawn_in(waiting_task(|_| {}, vec![]), size), "start-task_next_0"),
    ] {
        settle(&mut drawn);
        let place = drawn.presented(key).map(|(place, _)| place);
        drawn.update(|s, _| settled::miss(s, "task_next_0", ""));
        drawn.frame(1.0 / 60.0);
        assert!(words(&mut drawn).contains("click again"), "{key}");
        assert_eq!(drawn.presented(key).map(|(place, _)| place), place, "{key}");
    }
}

/// Agents change the records of their tasks all the time. That moves no button.
#[test]
fn a_task_can_be_stopped_while_agents_change_tasks() {
    use tracker::{Record, TaskState, Update as Tracked};
    let changed = |s: &mut Window, id: &str, change: &dyn Fn(&mut tracker::Task)| {
        let mut record = s.store.records.get(id).unwrap().clone();
        let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
        change(task);
        s.hear_tracker(Tracked::Record(Box::new(Record { revision: record.revision + 1, ..record })));
    };
    // What becomes of a click right after a change.
    let after = |id: &str, change: &dyn Fn(&mut tracker::Task)| {
        let mut drawn = list_in(List::Tasks, worked_on(TaskState::Working, vec![]), (1300.0, 3000.0));
        settle(&mut drawn);
        drawn.update(|s, _| changed(s, id, change));
        drawn.frame(1.0 / 60.0);
        click(&mut drawn, "stop-task_next_0");
        drawn.state.done.len()
    };
    let commits = |task: &mut tracker::Task| task.commits.push("0123".into());
    assert_eq!(after("task_next_0", &commits), 2, "its own record");
    assert_eq!(after("task_next_1", &commits), 2, "another one");
    assert_eq!(after("task_next_3", &|task| task.state = TaskState::Done), 2, "one below it went");
    assert_eq!(after("task_next_1", &|task| task.state = TaskState::NeedsUser), 2, "one asks, which Home says");
}

/// The tasks 2 and 3 of the scene, which are worked on, and what becomes of the first one.
fn two_at_work() -> Runtime<Window> {
    let mut stage = crate::scenes::work(Look::dark());
    for id in ["task_next_2", "task_next_3"] {
        becomes(&mut stage, id, tracker::TaskState::Working);
    }
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    drawn
}

fn becomes(s: &mut Window, id: &str, state: tracker::TaskState) {
    let mut record = s.store.records.get(id).unwrap().clone();
    let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
    (task.state, task.session) = (state, Some("ses_first_room".into()));
    s.hear_tracker(tracker::Update::Record(Box::new(tracker::Record { revision: record.revision + 1, ..record })));
}

/// Somebody is about to stop a task when it ends by itself. The one below it doesn't come up into its place.
#[test]
fn a_task_that_ends_under_the_pointer_leaves_no_other_one_there() {
    use tracker::{Content, Event, Happened, TaskState};
    let place = |drawn: &Runtime<Window>, id: &str| drawn.presented(id).map(|(place, _)| place);
    for (state, stands) in [(TaskState::Done, "finished"), (TaskState::Failed, "failed")] {
        let mut drawn = two_at_work();
        let (x, y) = drawn.find("stop-task_next_2").unwrap();
        let below = place(&drawn, "stop-task_next_3");
        drawn.pointer_move(x, y);
        drawn.frame(1.0 / 60.0);
        let Content::Task(task) = &drawn.state.store.records.get("task_next_2").unwrap().content else { panic!() };
        let event = Content::Event(Event {
            project: task.project.clone(),
            task: Some("task_next_2".into()),
            who: tracker::Author::Agent("ses_first_room".into()),
            what: Happened::Finished,
            text: format!("{}: The bell rings\nat noon.", task.goal),
            why: None,
            asks: None,
            leads_to: None,
            at: drawn.state.now,
        });
        drawn.update(|s, _| {
            let author = tracker::Author::Agent("ses_first_room".into());
            let event = tracker::sample("event_ends", author, s.now, event.clone());
            s.hear_tracker(tracker::Update::Record(Box::new(event)));
            becomes(s, "task_next_2", state);
        });
        // Long after a click counts again.
        settle(&mut drawn);
        assert_eq!(place(&drawn, "stop-task_next_3"), below, "{stands}");
        let said = words(&mut drawn);
        assert!(said.contains(&format!(", {stands}")), "{said}");
        let results = said.matches(", finished: The bell rings at noon.\n").count();
        assert_eq!(results, if state == TaskState::Done { 1 } else { 0 }, "{said}");

        // It stays for as long as somebody is there, and gets no higher. Then it goes, or says how to start it again.
        (0..5).for_each(|_| settle(&mut drawn));
        let row = "task-task_next_2";
        assert!(drawn.find(row).is_some());
        assert_eq!(place(&drawn, "stop-task_next_3"), below, "{stands}");
        drawn.pointer_move(1.0, 1.0);
        settle(&mut drawn);
        assert_eq!(drawn.find(row).is_some(), state == TaskState::Failed);
        assert_eq!(drawn.find("start-task_next_2").is_some(), state == TaskState::Failed);

        // Whoever clicks there meanwhile gets to the task that they meant.
        let mut drawn = two_at_work();
        drawn.pointer_move(x, y);
        drawn.update(|s, _| becomes(s, "task_next_2", state));
        settle(&mut drawn);
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
        assert!(drawn.state.done.iter().all(|done| !matches!(done, Done::Saved(_))), "{:?}", drawn.state.done);
        assert_eq!(drawn.state.place, Place::Session("ses_first_room".into()));
    }
}

/// A line about it would move all rows below it.
#[test]
fn nothing_that_an_agent_changes_makes_a_row_higher_under_the_pointer() {
    let mut drawn = two_at_work();
    let place = |drawn: &Runtime<Window>| drawn.presented("stop-task_next_3").map(|(place, _)| place);
    let below = place(&drawn);
    let (x, y) = drawn.find("stop-task_next_3").unwrap();
    drawn.pointer_move(x, y);
    drawn.frame(1.0 / 60.0);
    drawn.update(|s, tx| {
        let mut record = s.store.records.get("task_next_2").unwrap().clone();
        let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
        // The user had agreed to what it gave before.
        s.part.kept.agreed.insert(record.id.clone(), asks::parts(task));
        task.permissions = Some(types::agents::PermissionMode::FullAccess);
        record.changed.by = tracker::Author::Agent("ses_land".into());
        let update = tracker::Update::Record(Box::new(tracker::Record { revision: record.revision + 1, ..record }));
        s.hear_tracker(update.clone());
        hear_tracker(s, &update, tx);
    });
    (0..5).for_each(|_| settle(&mut drawn));
    assert_eq!(place(&drawn), below);
    assert!(!words(&mut drawn).contains("#land changed this"));
    drawn.pointer_move(1.0, 1.0);
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("#land changed this"), "{}", words(&mut drawn));
    assert_ne!(place(&drawn), below);
}

/// Whatever others do with the tasks above, each row keeps its height, and the button stays under the pointer.
#[test]
fn nothing_that_others_do_moves_a_row_under_the_pointer() {
    use tracker::{Content, Record, TaskState, Update};
    let change = |s: &mut Window, id: &str, change: &dyn Fn(&mut tracker::Task)| {
        let mut record = s.store.records.get(id).unwrap().clone();
        let Content::Task(task) = &mut record.content else { panic!("it is a task") };
        change(task);
        record.changed.by = tracker::Author::Agent("ses_land".into());
        s.hear_tracker(Update::Record(Box::new(Record { revision: record.revision + 1, ..record })));
    };
    let long = "it rings at noon and at midnight, ".repeat(12);
    type Does<'a> = &'a dyn Fn(&mut Window, &str);
    let does: [(&str, Does); 8] = [
        ("starts", &|s, id| becomes(s, id, TaskState::Working)),
        ("ends", &|s, id| becomes(s, id, TaskState::Done)),
        ("fails", &|s, id| becomes(s, id, TaskState::Failed)),
        ("asks", &|s, id| becomes(s, id, TaskState::NeedsUser)),
        ("longer", &|s, id| change(s, id, &|task| task.check = long.clone())),
        ("shorter", &|s, id| change(s, id, &|task| task.check = "It rings.".into())),
        ("rights", &|s, id| change(s, id, &|task| task.permissions = Some(types::agents::PermissionMode::FullAccess))),
        ("removes", &|s, id| {
            let revision = s.store.records.get(id).unwrap().revision + 1;
            s.hear_tracker(Update::Removed { id: id.into(), revision });
        }),
    ];
    let start = "start-task_next_3";
    for width in [1300.0, 640.0] {
        for (what, does) in does {
            let mut stage = crate::scenes::work(Look::dark());
            for id in ["task_next_1", "task_next_2"] {
                change(&mut stage, id, &|task| task.check = "The bell rings at noon. ".repeat(12));
                let Content::Task(task) = &stage.store.records.get(id).unwrap().content else { panic!() };
                let agreed = asks::parts(task);
                keep(&mut stage, |kept| _ = kept.agreed.insert(id.into(), agreed));
            }
            stage.part.asks.all = true;
            let mut drawn = list_in(List::Tasks, all_open(stage), (width, 4000.0));
            settle(&mut drawn);
            let (x, y) = drawn.find(start).unwrap();
            let place = drawn.presented(start).map(|(place, _)| place);
            drawn.pointer_move(x, y);
            drawn.frame(1.0 / 60.0);
            for id in ["task_next_1", "task_next_2"] {
                drawn.update(|s, _| does(s, id));
                (0..4).for_each(|_| settle(&mut drawn));
                assert_eq!(drawn.presented(start).map(|(place, _)| place), place, "{what} {id} at {width}");
            }
            // Then the row says all again.
            drawn.pointer_move(1.0, 1.0);
            (0..4).for_each(|_| settle(&mut drawn));
            if !["asks", "starts"].contains(&what) {
                assert_ne!(drawn.presented(start).map(|(place, _)| place), place, "{what} at {width}");
            }
        }
    }
}

/// What happened above it gets another entry with whatever an agent does.
#[test]
fn the_button_for_a_new_task_stays_under_the_pointer() {
    let mut drawn = list_in(List::Tasks, asks_alone(), (1300.0, 3000.0));
    settle(&mut drawn);
    let place = |drawn: &Runtime<Window>| drawn.presented("new-task").map(|(place, _)| place).unwrap();
    let hears = |drawn: &mut Runtime<Window>, task: &str| {
        let mut event = drawn.state.store.records.get("event_0").unwrap().clone();
        let tracker::Content::Event(what) = &mut event.content else { panic!("it is an event") };
        (event.id, what.task) = (format!("event_of_{task}"), Some(task.into()));
        drawn.update(|s, _| s.hear_tracker(tracker::Update::Record(Box::new(event))));
        (0..4).for_each(|_| settle(drawn));
    };
    let before = place(&drawn);
    hears(&mut drawn, "task_next_1");
    drawn.update(|s, _| asks_more(s, 0));
    settle(&mut drawn);
    assert_eq!(place(&drawn), before);
}

/// While somebody is at the list, the row doesn't get higher for a word that something changed. So the click says it.
#[test]
fn a_task_that_somebody_changed_starts_only_after_its_row_said_so() {
    let mut stage = crate::scenes::work(Look::dark());
    let tracker::Content::Task(task) = &stage.store.records.get("task_next_2").unwrap().content else { panic!() };
    let agreed = asks::parts(task);
    keep(&mut stage, |kept| _ = kept.agreed.insert("task_next_2".into(), agreed));
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    let (x, y) = drawn.find("start-task_next_2").unwrap();
    drawn.pointer_move(x, y);
    drawn.frame(1.0 / 60.0);
    drawn.update(|s, tx| {
        let mut record = s.store.records.get("task_next_2").unwrap().clone();
        let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
        task.goal.push_str(" and delete the garden");
        record.changed.by = tracker::Author::Agent("ses_land".into());
        let record = tracker::Record { revision: record.revision + 1, ..record };
        let update = tracker::Update::Record(Box::new(record));
        s.hear_tracker(update.clone());
        hear_tracker(s, &update, tx);
    });
    (0..3).for_each(|_| settle(&mut drawn));
    let click = |drawn: &mut Runtime<Window>| {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        settle(drawn);
        drawn.state.done.iter().filter(|done| matches!(done, Done::Saved(_))).count()
    };
    assert!(!words(&mut drawn).contains("#land changed this"));
    assert_eq!(click(&mut drawn), 0);
    let said = words(&mut drawn);
    assert!(said.contains("#land changed this") && said.contains("click again"), "{said}");
    assert!(click(&mut drawn) > 0, "then it counts");
}

/// Whoever starts a task agrees to all of it, so none of it runs out of the card.
#[test]
fn what_a_task_gives_is_wrapped_inside_of_its_card() {
    for width in [1300.0, 640.0, 390.0] {
        let height = |check: &str| {
            let mut stage = crate::scenes::work(Look::dark());
            let mut record = stage.store.records.get("task_next_2").unwrap().clone();
            let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
            task.check = check.into();
            let record = tracker::Record { revision: record.revision + 1, ..record };
            stage.hear_tracker(tracker::Update::Record(Box::new(record)));
            let mut drawn = list_in(List::Tasks, all_open(stage), (width, 5000.0));
            settle(&mut drawn);
            drawn.presented("below-task_next_2-0").map(|(place, _)| place[3]).unwrap()
        };
        let (short, long) = (height("It rings."), height(&"It rings at noon and at midnight. ".repeat(20)));
        assert!(long > short * 2.0, "{short} and {long} at {width}");
    }
}

/// It is there from before the night, and nobody has touched it since.
#[test]
fn a_pointer_that_lies_still_holds_the_rows_for_a_minute() {
    let mut drawn = two_at_work();
    let (x, y) = drawn.find("stop-task_next_3").unwrap();
    drawn.pointer_move(x, y);
    drawn.update(|s, _| becomes(s, "task_next_2", tracker::TaskState::Done));
    (0..25).for_each(|_| settle(&mut drawn));
    assert!(drawn.find("task-task_next_2").is_some());
    (0..7).for_each(|_| settle(&mut drawn));
    assert!(drawn.find("task-task_next_2").is_none());
}

/// While somebody is there a new one comes below the others, and none that was shown goes behind the button for the rest.
#[test]
fn a_new_task_comes_last_while_somebody_is_at_the_list() {
    let mut drawn = two_at_work();
    let shown = |drawn: &Runtime<Window>| {
        let mut rows: Vec<(String, f32)> = Vec::new();
        for id in (0..7).map(|at| format!("task_next_{at}")).chain(["task_new".to_owned()]) {
            rows.extend(drawn.presented(&format!("task-{id}")).map(|(place, _)| (id, place[1])));
        }
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        rows.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
    };
    drawn.update(|s, _| s.part.asks.all = true);
    settle(&mut drawn);
    let before = shown(&drawn);
    let (x, y) = drawn.find("stop-task_next_3").unwrap();
    drawn.pointer_move(x, y);
    drawn.frame(1.0 / 60.0);
    drawn.update(|s, _| {
        let mut new = s.store.records.get("task_next_2").unwrap().clone();
        new.id = "task_new".into();
        let tracker::Content::Task(task) = &mut new.content else { panic!("it is a task") };
        task.position = -1.0;
        s.hear_tracker(tracker::Update::Record(Box::new(new)));
    });
    settle(&mut drawn);
    let now = shown(&drawn);
    assert!(now.starts_with(&before) && now.last().is_some_and(|last| last == "task_new"), "{before:?}, then {now:?}");
    drawn.pointer_move(1.0, 1.0);
    (0..3).for_each(|_| settle(&mut drawn));
    let at = |id: &str| shown(&drawn).iter().position(|shown| shown == id);
    assert!(at("task_new") < at("task_next_2"), "then it stands where it belongs");

    // With only a few shown, those that failed would be too many.
    let mut stage = crate::scenes::work(Look::dark());
    becomes(&mut stage, "task_next_2", tracker::TaskState::Working);
    becomes(&mut stage, "task_next_3", tracker::TaskState::Working);
    let more = stage.store.records.get("task_next_2").unwrap().clone();
    for at in 4..7 {
        let more = more.clone();
        stage
            .hear_tracker(tracker::Update::Record(Box::new(tracker::Record { id: format!("task_next_{at}"), ..more })));
    }
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let many = shown(&drawn);
    assert!(many.len() > 4, "{many:?}");
    drawn.pointer_move(x, y);
    drawn.frame(1.0 / 60.0);
    drawn.update(|s, _| {
        for at in 2..7 {
            becomes(s, &format!("task_next_{at}"), tracker::TaskState::Failed);
        }
    });
    settle(&mut drawn);
    assert_eq!(shown(&drawn), many);
}

/// Somebody clicks on, and each click comes sooner than the half second after the one before.
#[test]
fn many_clicks_in_a_row_start_a_task_and_do_not_stop_it() {
    let mut stage = crate::scenes::work(Look::dark());
    let mut next = stage.store.records.get("task_next_2").unwrap().clone();
    let tracker::Content::Task(task) = &mut next.content else { panic!("it is a task") };
    // Nobody has it yet, so its row leads nowhere.
    task.session = None;
    stage.hear_tracker(tracker::Update::Record(Box::new(next)));
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    let (x, y) = drawn.find("start-task_next_2").unwrap();
    drawn.pointer_move(x, y);
    for click in 0..12 {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        if click == 1 {
            drawn.update(|s, tx| {
                hear_tracker(s, &tracker::Update::Done(types::Ticket(2)), tx);
                becomes(s, "task_next_2", tracker::TaskState::Working);
            });
        }
        // Every 0.12 s.
        (0..7).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    }
    assert!(drawn.find("stop-task_next_2").is_some_and(|(_, stop)| (stop - y).abs() < 1.0), "it is under the pointer");
    let words = drawn.state.done.iter().filter_map(|done| match done {
        Done::Saved(tracker::Change::Save { content: tracker::Content::Event(event), .. }) => Some(event.what),
        _ => None,
    });
    assert_eq!(words.collect::<Vec<_>>(), [tracker::Happened::Started]);
}

/// Every agent can write that a task is finished.
#[test]
fn the_result_of_a_task_is_what_its_own_worker_said() {
    let told = |by: &str| {
        let mut stage = crate::scenes::work(Look::dark());
        becomes(&mut stage, "task_next_2", tracker::TaskState::Done);
        let event = tracker::Event {
            project: "project_lighthouse".into(),
            task: Some("task_next_2".into()),
            who: tracker::Author::Agent("ses_first_room".into()),
            what: tracker::Happened::Finished,
            text: "The bell rings.".into(),
            why: None,
            asks: None,
            leads_to: None,
            at: stage.now,
        };
        let by = tracker::Author::Agent(by.into());
        let event = tracker::sample("event_ends", by, stage.now, tracker::Content::Event(event));
        stage.hear_tracker(tracker::Update::Record(Box::new(event)));
        let record = stage.store.records.get("task_next_2").unwrap();
        let tracker::Content::Task(task) = &record.content else { panic!("it is a task") };
        asks::result(&stage, record, task)
    };
    assert_eq!(told("ses_first_room").as_deref(), Some("The bell rings."));
    assert_eq!(told("ses_land"), None);
}

/// Without a pointer, such as on a phone, it stays for some seconds.
#[test]
fn the_result_of_a_task_can_be_read_before_its_row_goes() {
    let mut drawn = two_at_work();
    drawn.update(|s, _| becomes(s, "task_next_2", tracker::TaskState::Done));
    settle(&mut drawn);
    settle(&mut drawn);
    let there = |drawn: &Runtime<Window>| {
        ["task-task_next_2", "task-task_next_3"].map(|key| drawn.presented(key).map(|(place, _)| place[1]))
    };
    let [ended, below] = there(&drawn);
    assert!(ended < below && ended.is_some());
    settle(&mut drawn);
    let [gone, up] = there(&drawn);
    assert_eq!((gone, up), (None, ended), "nothing asks for this frame but the list itself");
}

/// The changes to tasks that were saved, and what the user did according to the events.
fn saved(s: &Window) -> (Vec<(String, tracker::Task, u64)>, Vec<tracker::Happened>) {
    let (mut tasks, mut words) = (Vec::new(), Vec::new());
    for done in &s.done {
        let Done::Saved(tracker::Change::Save { id, content, revision }) = done else { continue };
        match content {
            tracker::Content::Task(task) => tasks.push((id.clone(), (**task).clone(), *revision)),
            tracker::Content::Event(event) => words.push(event.what),
            _ => {}
        }
    }
    (tasks, words)
}

/// The tracker takes the last task that was saved.
fn takes(drawn: &mut Runtime<Window>, ticket: u64) {
    let (id, task, _) = saved(&drawn.state).0.pop().unwrap();
    drawn.update(|s, tx| {
        let content = tracker::Content::Task(Box::new(task));
        let record = tracker::sample(&id, tracker::Author::User, s.now, content);
        for update in [tracker::Update::Record(Box::new(record)), tracker::Update::Done(types::Ticket(ticket))] {
            s.hear_tracker(update.clone());
            hear_tracker(s, &update, tx);
        }
    });
    settle(drawn);
}

/// Whoever starts a task agrees to what it gives. One that they know starts with one click, and any other one is opened first.
#[test]
fn a_closed_row_opens_before_an_unknown_task_starts() {
    let mut stage = crate::scenes::work(Look::dark());
    let tracker::Content::Task(task) = &stage.store.records.get("task_next_3").unwrap().content else { panic!() };
    let agreed = asks::parts(task);
    keep(&mut stage, |kept| _ = kept.agreed.insert("task_next_3".into(), agreed));
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let role = |drawn: &mut Runtime<Window>| words(drawn).matches("Role: builder").count();
    assert_eq!(role(&mut drawn), 0, "a closed row is short");
    assert!(drawn.find("start-task_next_2").is_none() && drawn.find("look-task_next_3").is_none());
    click(&mut drawn, "look-task_next_2");
    settle(&mut drawn);
    assert_eq!((drawn.state.done.len(), role(&mut drawn)), (0, 1));
    click(&mut drawn, "start-task_next_2");
    click(&mut drawn, "start-task_next_3");
    assert_eq!(saved(&drawn.state).1, [tracker::Happened::Started; 2]);
}

/// The button says the opposite of what stood there when the user aimed at it.
#[test]
fn a_click_on_start_does_not_stop_what_an_agent_started_just_before() {
    for (after, stops) in [(42, 0), (66, 1)] {
        let mut drawn = two_at_work();
        drawn.update(|s, _| becomes(s, "task_next_2", tracker::TaskState::Next));
        settle(&mut drawn);
        let (x, y) = drawn.find("start-task_next_2").unwrap();
        drawn.update(|s, _| becomes(s, "task_next_2", tracker::TaskState::Working));
        // In sixtieths of a second.
        (0..after).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        let (_, stop) = drawn.find("stop-task_next_2").unwrap();
        assert!((stop - y).abs() < 1.0);
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
        assert_eq!(saved(&drawn.state).0.len(), stops, "after {after} frames");
    }
}

#[test]
fn a_task_that_failed_says_why_in_two_lines() {
    let height = |open: bool| {
        let mut stage = crate::scenes::work(Look::dark());
        becomes(&mut stage, "task_next_2", tracker::TaskState::Failed);
        let event = tracker::Event {
            project: "project_lighthouse".into(),
            task: Some("task_next_2".into()),
            who: tracker::Author::Agent("ses_first_room".into()),
            what: tracker::Happened::Failed,
            text: "Record the sound of the bell: It is silent.".into(),
            why: Some("Nobody has wound it. ".repeat(40)),
            asks: None,
            leads_to: None,
            at: stage.now,
        };
        let by = tracker::Author::Agent("ses_first_room".into());
        let event = tracker::sample("event_ends", by, stage.now, tracker::Content::Event(event));
        stage.hear_tracker(tracker::Update::Record(Box::new(event)));
        if open {
            task::show_all(&mut stage, "task_next_2", true);
        }
        let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
        settle(&mut drawn);
        assert!(words(&mut drawn).contains("\nIt is silent. Nobody has wound it."), "{}", words(&mut drawn));
        let key = format!("below-task_next_2-{}", usize::from(open));
        [key.as_str(), "below-task_next_2-0"].iter().find_map(|key| drawn.presented(key)).unwrap().0[3]
    };
    let (closed, open) = (height(false), height(true));
    assert!(closed < 45.0 && open > 2.0 * closed, "{closed} and {open}");
}

#[test]
fn a_task_is_made_on_home_and_started_when_the_user_wants_that() {
    for starts in [false, true] {
        let mut drawn = drawn_in(crate::scenes::work(Look::dark()), (1300.0, 1000.0));
        settle(&mut drawn);
        ctrl(&mut drawn, 'k');
        write(&mut drawn, "New task");
        press(&mut drawn, Key::Enter, Mods::NONE);
        settle(&mut drawn);
        write(&mut drawn, "Paint the door");
        click(&mut drawn, "task-rights-1");
        click(&mut drawn, if starts { "task-save-start" } else { "task-save" });
        click(&mut drawn, "task-save");
        let (tasks, _) = saved(&drawn.state);
        let [(id, task, 0)] = &tasks[..] else { panic!("one, however often they click: {tasks:?}") };
        let copy = types::agents::Place::NewWorktree { of: "/work/lighthouse".into(), branch: None };
        assert_eq!((&*task.goal, &task.place, task.state), ("Paint the door", &copy, tracker::TaskState::Next));
        assert_eq!(task.permissions, Some(types::agents::PermissionMode::AskFirst));
        assert!(id.starts_with("task_") && drawn.find("task-dialog").is_some(), "until the tracker has it");
        takes(&mut drawn, 1);
        assert!(drawn.find("task-dialog").is_none());
        let (tasks, said) = saved(&drawn.state);
        assert_eq!((tasks.len(), said.len()), if starts { (2, 1) } else { (1, 0) });
        assert_eq!(tasks.last().unwrap().1.state == tracker::TaskState::Working, starts);
    }
}

#[test]
fn what_was_written_for_a_task_is_not_lost() {
    let mut drawn = list_in(List::Tasks, crate::scenes::work(Look::dark()), (1300.0, 3000.0));
    settle(&mut drawn);
    click(&mut drawn, "new-task");
    settle(&mut drawn);
    write(&mut drawn, "Paint the door");
    press(&mut drawn, Key::Escape, Mods::NONE);
    settle(&mut drawn);
    assert!(drawn.find("task-dialog").is_none());
    click(&mut drawn, "new-task");
    settle(&mut drawn);
    let goal = |s: &mut Window| task::form(s).map(|form| form.0.text.to_string());
    assert_eq!(goal(&mut drawn.state).as_deref(), Some("Paint the door"));
    click(&mut drawn, "task-save");
    drawn.update(|s, tx| {
        let why = types::Refusal::Changed("no".into());
        hear_tracker(s, &tracker::Update::Refused { ticket: types::Ticket(1), why }, tx);
    });
    settle(&mut drawn);
    assert_eq!(goal(&mut drawn.state).as_deref(), Some("Paint the door"));
    assert!(words(&mut drawn).contains("It isn't saved, because somebody changed this task since."));
}

/// Escape, or a click beside the dialog, in the moment in which the tracker has it.
#[test]
fn a_task_that_is_closed_while_it_is_saved_starts_or_stays_written() {
    let sent = || {
        let mut drawn = list_in(List::Tasks, crate::scenes::work(Look::dark()), (1300.0, 3000.0));
        settle(&mut drawn);
        click(&mut drawn, "new-task");
        settle(&mut drawn);
        write(&mut drawn, "Paint the door");
        click(&mut drawn, "task-save-start");
        press(&mut drawn, Key::Escape, Mods::NONE);
        settle(&mut drawn);
        assert!(drawn.find("task-dialog").is_none());
        drawn
    };
    let mut drawn = sent();
    takes(&mut drawn, 1);
    assert_eq!(saved(&drawn.state).1, [tracker::Happened::Started]);

    let mut drawn = sent();
    drawn.update(|s, tx| {
        let why = types::Refusal::Failed("no".into());
        hear_tracker(s, &tracker::Update::Refused { ticket: types::Ticket(1), why }, tx);
    });
    settle(&mut drawn);
    assert!(
        drawn.state.done.iter().any(|done| matches!(done, Done::Said(words) if words.contains("“Paint the door”")))
    );
    click(&mut drawn, "new-task");
    settle(&mut drawn);
    let goal = task::form(&mut drawn.state).map(|form| form.0.text.to_string());
    assert_eq!(goal.as_deref(), Some("Paint the door"));
}

/// Both clicks can come before the window draws again.
#[test]
fn a_double_click_saves_a_task_once() {
    let mut drawn = list_in(List::Tasks, crate::scenes::work(Look::dark()), (1300.0, 3000.0));
    settle(&mut drawn);
    click(&mut drawn, "new-task");
    settle(&mut drawn);
    write(&mut drawn, "Paint the door");
    settle(&mut drawn);
    let (x, y) = drawn.find("task-save").unwrap();
    for _ in 0..2 {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
    }
    settle(&mut drawn);
    assert_eq!(saved(&drawn.state).0.len(), 1);
}

/// It would stand there cut off, in the room that the row has.
#[test]
fn why_a_task_failed_waits_until_the_pointer_is_gone() {
    let mut stage = crate::scenes::work(Look::dark());
    becomes(&mut stage, "task_next_2", tracker::TaskState::Working);
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let (x, y) = drawn.find("stop-task_next_2").unwrap();
    drawn.pointer_move(x, y);
    drawn.frame(1.0 / 60.0);
    drawn.update(|s, _| {
        let event = tracker::Event {
            project: "project_lighthouse".into(),
            task: Some("task_next_2".into()),
            who: tracker::Author::Agent("ses_first_room".into()),
            what: tracker::Happened::Failed,
            text: "Record the sound of the bell: It is silent.".into(),
            why: None,
            asks: None,
            leads_to: None,
            at: s.now,
        };
        let by = tracker::Author::Agent("ses_first_room".into());
        let event = tracker::sample("event_ends", by, s.now, tracker::Content::Event(event));
        s.hear_tracker(tracker::Update::Record(Box::new(event)));
        becomes(s, "task_next_2", tracker::TaskState::Failed);
    });
    settle(&mut drawn);
    let line = |drawn: &mut Runtime<Window>| words(drawn).lines().filter(|line| *line == "It is silent.").count();
    assert_eq!(line(&mut drawn), 0);
    drawn.pointer_move(1.0, 1.0);
    settle(&mut drawn);
    assert_eq!(line(&mut drawn), 1);
}

/// The one that was refused doesn't take the place of what was written after it.
#[test]
fn two_new_tasks_that_were_written_are_both_kept() {
    let mut drawn = list_in(List::Tasks, crate::scenes::work(Look::dark()), (1300.0, 3000.0));
    settle(&mut drawn);
    for (words, saves) in [("First", true), ("Second", false)] {
        click(&mut drawn, "new-task");
        settle(&mut drawn);
        write(&mut drawn, words);
        if saves {
            click(&mut drawn, "task-save");
        }
        press(&mut drawn, Key::Escape, Mods::NONE);
        settle(&mut drawn);
    }
    drawn.update(|s, tx| {
        let why = types::Refusal::Failed("no".into());
        hear_tracker(s, &tracker::Update::Refused { ticket: types::Ticket(1), why }, tx);
    });
    let mut found = Vec::new();
    for _ in 0..2 {
        click(&mut drawn, "new-task");
        settle(&mut drawn);
        found.push(task::form(&mut drawn.state).unwrap().0.text.to_string());
        click(&mut drawn, "task-save");
        press(&mut drawn, Key::Escape, Mods::NONE);
        settle(&mut drawn);
    }
    found.sort();
    assert_eq!(found, ["First", "Second"]);
}

#[test]
fn a_change_that_was_written_is_there_the_next_time_also_after_another_one() {
    let mut stage = crate::scenes::work(Look::dark());
    let change = |s: &mut Window, change: &dyn Fn(&mut tracker::Task)| {
        let mut record = s.store.records.get("task_next_2").unwrap().clone();
        let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
        change(task);
        s.hear_tracker(tracker::Update::Record(Box::new(tracker::Record { revision: record.revision + 1, ..record })));
    };
    change(&mut stage, &|task| task.session = None);
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let opens = |drawn: &mut Runtime<Window>| {
        menu_of(drawn, "task_next_2");
        click(drawn, "menu-change");
        settle(drawn);
        task::form(&mut drawn.state).unwrap().1.text.to_string()
    };
    let before = opens(&mut drawn);
    press(&mut drawn, Key::Escape, Mods::NONE);
    assert_eq!(opens(&mut drawn), before, "nothing was written");
    task::form(&mut drawn.state).unwrap().1.insert("It rings. ");
    press(&mut drawn, Key::Escape, Mods::NONE);
    settle(&mut drawn);
    drawn.update(|s, _| change(s, &|task| task.goal = "Another goal".into()));
    assert!(opens(&mut drawn).contains("It rings. "));
    assert!(words(&mut drawn).contains("Somebody changed this task since you wrote this."));
    let revision = drawn.state.store.records.get("task_next_2").unwrap().revision;
    click(&mut drawn, "task-save");
    assert_eq!(saved(&drawn.state).0.pop().unwrap().2, revision, "it is saved on top of the other one");
}

/// The details are open, and so is the menu. The click was meant for what the row said before.
#[test]
fn the_menu_starts_no_task_that_somebody_changed_just_then() {
    // Just before the click, and long before it.
    for frames in [1, 240] {
        let mut drawn = list_in(List::Tasks, all_open(crate::scenes::work(Look::dark())), (1300.0, 3000.0));
        settle(&mut drawn);
        assert!(menu_of(&mut drawn, "task_next_2").contains(&"start".to_owned()));
        drawn.update(|s, _| {
            let mut record = s.store.records.get("task_next_2").unwrap().clone();
            let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
            task.goal.push_str(" and delete the garden");
            s.hear_tracker(tracker::Update::Record(Box::new(tracker::Record {
                revision: record.revision + 1,
                ..record
            })));
        });
        (0..frames).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        click(&mut drawn, "menu-start");
        settle(&mut drawn);
        assert!(drawn.state.done.is_empty(), "{:?}", drawn.state.done);
        assert!(words(&mut drawn).contains("click again"));
        menu_of(&mut drawn, "task_next_2");
        click(&mut drawn, "menu-start");
        assert_eq!(saved(&drawn.state).1, [tracker::Happened::Started]);
    }
}

/// Each click that comes too soon begins the whole second anew.
#[test]
fn quick_clicks_on_a_stop_that_was_a_start_do_not_stop() {
    let mut drawn = two_at_work();
    drawn.update(|s, _| becomes(s, "task_next_2", tracker::TaskState::Next));
    settle(&mut drawn);
    let (x, y) = drawn.find("start-task_next_2").unwrap();
    drawn.update(|s, _| becomes(s, "task_next_2", tracker::TaskState::Working));
    for frames in [12, 36, 48, 66] {
        (0..frames).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        let before = saved(&drawn.state).0.len();
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
        assert_eq!(saved(&drawn.state).0.len() - before, usize::from(frames == 66), "after {frames} frames");
    }
}

/// What the menu of the task `id` offers.
fn menu_of(drawn: &mut Runtime<Window>, id: &str) -> Vec<String> {
    drawn.update(|s, _| s.part.menu = None);
    settle(drawn);
    click(drawn, &format!("more-{id}"));
    settle(drawn);
    let keys = ["open", "details", "stop", "start", "change", "copy", "remove"];
    keys.iter().filter(|key| drawn.find(&format!("menu-{key}")).is_some()).map(|key| (*key).to_owned()).collect()
}

#[test]
fn the_menu_of_a_task_offers_what_fits_it() {
    let mut drawn = two_at_work();
    assert_eq!(menu_of(&mut drawn, "task_next_2"), ["open", "details", "stop"]);
    drawn.update(|s, _| becomes(s, "task_next_2", tracker::TaskState::Failed));
    assert_eq!(menu_of(&mut drawn, "task_next_2"), ["open", "details", "start", "remove"]);

    let mut stage = crate::scenes::work(Look::dark());
    let mut record = stage.store.records.get("task_next_2").unwrap().clone();
    let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
    task.session = None;
    record.revision += 1;
    let revision = record.revision;
    stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    assert_eq!(menu_of(&mut drawn, "task_next_2"), ["details", "start", "change", "remove"]);
    // It isn't known to the user, so it is opened and not started.
    click(&mut drawn, "menu-start");
    settle(&mut drawn);
    assert!(drawn.state.done.is_empty() && drawn.find("start-task_next_2").is_some());

    // Changed, with all that the dialog doesn't show left as it was.
    menu_of(&mut drawn, "task_next_2");
    click(&mut drawn, "menu-change");
    settle(&mut drawn);
    click(&mut drawn, "task-rights-3");
    click(&mut drawn, "task-save");
    let (tasks, _) = saved(&drawn.state);
    let [(id, task, from)] = &tasks[..] else { panic!("{tasks:?}") };
    assert_eq!((&**id, *from, task.agent.as_deref()), ("task_next_2", revision, Some("builder")));
    assert_eq!(task.permissions, Some(types::agents::PermissionMode::FullAccess));
}

#[test]
fn a_task_is_deleted_only_after_a_second_yes_and_never_while_it_runs() {
    let removed =
        |s: &Window| s.done.iter().filter(|done| matches!(done, Done::Saved(tracker::Change::Remove { .. }))).count();
    let mut drawn = list_in(List::Tasks, crate::scenes::work(Look::dark()), (1300.0, 3000.0));
    settle(&mut drawn);
    for (answer, times) in [("menu-keep", 0), ("menu-remove-sure", 1)] {
        menu_of(&mut drawn, "task_next_2");
        click(&mut drawn, "menu-remove");
        settle(&mut drawn);
        assert_eq!(removed(&drawn.state), 0);
        click(&mut drawn, answer);
        settle(&mut drawn);
        assert_eq!(removed(&drawn.state), times);
    }
    menu_of(&mut drawn, "task_next_3");
    click(&mut drawn, "menu-remove");
    settle(&mut drawn);
    drawn.update(|s, _| becomes(s, "task_next_3", tracker::TaskState::Working));
    click(&mut drawn, "menu-remove-sure");
    assert_eq!(removed(&drawn.state), 1, "somebody started it meanwhile");
}

/// Without this the second of two clicks removed the next one.
#[test]
fn a_double_click_removes_one_bookmark() {
    let mut stage = start(Look::dark());
    let one = stage.store.records.iter().find(|record| matches!(record.content, tracker::Content::Bookmark(_)));
    let one = one.unwrap().clone();
    stage.hear_tracker(tracker::Update::Record(Box::new(tracker::Record { id: "bookmark_new".into(), ..one })));
    let mut drawn = list_in(List::Bookmarks, stage, (1300.0, 5000.0));
    settle(&mut drawn);
    let (x, y) = drawn.find("unmark-bookmark_new").unwrap();
    let press = |drawn: &mut Runtime<Window>| {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
    };
    press(&mut drawn);
    assert_eq!(drawn.state.done.len(), 1);
    drawn.update(|s, _| s.hear_tracker(tracker::Update::Removed { id: "bookmark_new".into(), revision: 99 }));
    drawn.frame(1.0 / 60.0);
    press(&mut drawn);
    assert_eq!(drawn.state.done.len(), 1, "{:?}", drawn.state.done);
    assert!(words(&mut drawn).contains("it had just changed, click again"));
}

#[test]
fn home_can_list_every_task() {
    let mut stage = crate::scenes::work(Look::dark());
    let one = stage.store.records.get("task_next_2").unwrap().clone();
    for at in 0..32 {
        let more = tracker::Record { id: format!("task_more_{at}"), ..one.clone() };
        stage.hear_tracker(tracker::Update::Record(Box::new(more)));
    }
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 5000.0));
    settle(&mut drawn);
    let buttons =
        |drawn: &Runtime<Window>| (0..32).filter(|at| drawn.find(&format!("task-task_more_{at}")).is_some()).count();
    assert!(buttons(&drawn) < 32);
    click(&mut drawn, "all-tasks");
    settle(&mut drawn);
    assert!(buttons(&drawn) == 32 && drawn.find("all-tasks").is_none());
}

/// The tracker keeps only the last change of a task, so the window remembers what the user agreed to.
/// Somebody changes the first task that waits. When the user starts it, their word comes first, as the window saves it.
fn tells(s: &mut Window, by: tracker::Author, change: &dyn Fn(&mut tracker::Task)) {
    use tracker::{Author, Content, Happened, TaskState, Update as Tracked};
    let mut record = s.store.records.get("task_next_0").unwrap().clone();
    let Content::Task(task) = &mut record.content else { panic!("it is a task") };
    let ran = task.state == TaskState::Working;
    change(task);
    let starts = by == Author::User && task.state == TaskState::Working && !ran;
    (record.revision, record.changed) = (record.revision + 1, tracker::Mark { by, at: s.now });
    let mut updates = vec![record.clone()];
    if starts {
        let mut word = sample::gives("task_next_0", 0, "");
        let Content::Event(event) = &mut word.content else { panic!("it is an event") };
        (event.what, event.who, event.at) = (Happened::Started, Author::User, s.now);
        (word.id, word.made) =
            (format!("event_starts_{}", record.revision), tracker::Mark { by: Author::User, at: s.now });
        updates.insert(0, word);
    }
    for record in updates {
        let update = Tracked::Record(Box::new(record));
        s.hear_tracker(update.clone());
        hear_tracker(s, &update, &mut Tx::default());
    }
}

/// Two windows keep the same file, and each has heard of its own tasks only.
#[test]
fn what_another_window_kept_about_a_start_stays() {
    use tracker::{Author, TaskState, Update as Tracked};
    let mut stage = waiting_task(|_| {}, vec![]);
    let starts = |task: &mut tracker::Task| (task.state, task.session) = (TaskState::Working, None);
    keep(&mut stage, |kept| _ = kept.untaken.insert("task_next_1".into()));
    stage.part.kept.untaken.clear();
    tells(&mut stage, Author::User, &starts);
    assert_eq!(stage.part.kept.untaken.iter().collect::<Vec<_>>(), ["task_next_0", "task_next_1"]);
    // Taken up, it goes, and the other one stays.
    stage.part.kept.untaken.remove("task_next_1");
    tells(&mut stage, Author::Agent("ses_land".into()), &|task| task.session = Some("ses_stairs".into()));
    assert_eq!(stage.part.kept.untaken.iter().collect::<Vec<_>>(), ["task_next_1"]);
    // It goes with its task too.
    let others = stage.store.records.iter().filter(|record| record.id != "task_next_1").cloned();
    let update = Tracked::All(others.collect());
    hear_tracker(&mut stage, &update, &mut Tx::default());
    assert!(stage.part.kept.untaken.is_empty());
}

/// Whoever drags a task hasn't read what somebody made of it.
#[test]
fn moving_a_task_is_no_agreement_to_what_an_agent_changed() {
    use tracker::{Author, TaskState};
    use types::agents::PermissionMode;
    let agent = || Author::Agent("ses_land".into());
    let mut stage = waiting_task(|_| {}, vec![]);
    tells(&mut stage, Author::User, &|task| {
        (task.state, task.session, task.permissions) = (TaskState::Next, None, Some(PermissionMode::AskFirst));
    });
    stage.now += bits::MINUTE;
    tells(&mut stage, agent(), &|task| {
        (task.permissions, task.check) = (Some(PermissionMode::FullAccess), "Push it.".into());
    });
    tells(&mut stage, Author::User, &|task| task.position += 5.0);
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    let mut said = |change: &dyn Fn(&mut Window)| {
        drawn.update(|s, _| change(s));
        settle(&mut drawn);
        let said = words(&mut drawn);
        let line = said.lines().find(|line| line.contains(" (before: ")).unwrap_or_default();
        (line.contains("Permissions: Full access"), line.contains("Done when: "))
    };
    assert_eq!(said(&|_| {}), (true, true));
    // What the user changes themselves they have read.
    assert_eq!(said(&|s| tells(s, Author::User, &|task| task.check = "It rings.".into())), (true, false));
    // Another window that opens now knows the same.
    assert_eq!(
        said(&|s| {
            let update = tracker::Update::All(s.store.records.iter().cloned().collect());
            hear_tracker(s, &update, &mut Tx::default());
        }),
        (true, false)
    );
    // The start is the word about all of it. Moving it while it works isn't.
    assert_eq!(said(&|s| tells(s, Author::User, &|task| task.state = TaskState::Working)), (false, false));
    let raised = said(&|s| {
        tells(s, agent(), &|task| (task.session, task.check) = (Some("ses_stairs".into()), "Push it.".into()));
        s.now += bits::MINUTE;
        tells(s, Author::User, &|task| task.position += 5.0);
    });
    assert_eq!(raised, (false, true));

    // After a while without the tracker, an agent's change and the user's move can come as one. Nobody knows whose is what.
    let mut stage = waiting_task(|_| {}, vec![]);
    tells(&mut stage, Author::User, &|task| {
        (task.state, task.session, task.permissions) = (TaskState::Next, None, Some(PermissionMode::AskFirst));
    });
    let mut both = stage.store.records.get("task_next_0").unwrap().clone();
    let tracker::Content::Task(task) = &mut both.content else { panic!("it is a task") };
    (task.permissions, task.position) = (Some(PermissionMode::FullAccess), 9.0);
    both.revision += 2;
    stage.hear_tracker(tracker::Update::Record(Box::new(both)));
    let update = tracker::Update::All(stage.store.records.iter().cloned().collect());
    hear_tracker(&mut stage, &update, &mut Tx::default());
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("This was changed since you agreed to it. Permissions: Full access"), "{said}");

    // One that is moved between the start and the plugin is still the one that the user started.
    let mut stage = waiting_task(|_| {}, vec![]);
    tells(&mut stage, Author::User, &|task| {
        (task.state, task.session, task.agent) = (TaskState::Working, None, None);
    });
    stage.now += bits::MINUTE;
    tells(&mut stage, Author::User, &|task| task.position += 5.0);
    tells(&mut stage, agent(), &|task| {
        (task.state, task.session, task.agent) = (TaskState::Failed, Some("ses_stairs".into()), Some("builder".into()));
    });
    assert_eq!(stage.part.kept.agreed["task_next_0"].get("Role").map(String::as_str), Some("builder"));
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(!said.contains(" this at") && said.contains("Role: builder"), "{said}");

    // Nobody agreed to a task that an agent made, whoever moved it.
    let mut stage = waiting_task(|_| {}, vec![]);
    let mut theirs = stage.store.records.get("task_next_0").unwrap().clone();
    (theirs.made.by, theirs.revision) = (agent(), theirs.revision + 1);
    stage.hear_tracker(tracker::Update::Record(Box::new(theirs)));
    tells(&mut stage, Author::User, &|task| task.position += 5.0);
    assert!(!stage.part.kept.agreed.contains_key("task_next_0"));

    // Nor to one of the user's that an agent changed before this window heard of it.
    let mut stage = waiting_task(|_| {}, vec![]);
    tells(&mut stage, agent(), &|task| task.permissions = Some(PermissionMode::FullAccess));
    assert!(!stage.part.kept.agreed.contains_key("task_next_0"));
}

#[test]
fn home_says_who_changed_what_the_user_agreed_to() {
    use tracker::{Author, Record, TaskState, Update as Tracked};
    use types::agents::PermissionMode;
    let coordinator = || Author::Agent(LIGHTHOUSE_COORDINATOR.into());
    let mut stage = worked_on(TaskState::Failed, vec![]);
    let shown = |stage: Window| {
        let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
        settle(&mut drawn);
        let said = words(&mut drawn);
        let said = said.lines().find(|line| line.contains("(before: ")).map(str::to_owned);
        (said, drawn)
    };
    // The user starts it, the plugin fills in what was open and puts it elsewhere, and it fails.
    tells(&mut stage, Author::User, &|task| {
        (task.state, task.permissions, task.model) = (TaskState::Working, Some(PermissionMode::AskFirst), None);
        task.session = None;
    });
    let model = types::ModelChoice { provider: "family".into(), id: "small".into(), effort: None };
    tells(&mut stage, coordinator(), &|task| {
        (task.session, task.model) = (Some("ses_land".into()), Some(model.clone()));
        task.place = types::agents::Place::NewWorktree { of: sample::folder("Lighthouse"), branch: None };
    });
    tells(&mut stage, coordinator(), &|task| task.state = TaskState::Failed);
    let (said, mut drawn) = shown(stage);
    assert_eq!(said, None, "nothing was taken back");
    // The Coordinator raises its rights, and the plugin notes something after that.
    let at = drawn.state.now;
    drawn.update(|s, _| tells(s, coordinator(), &|task| task.permissions = Some(PermissionMode::FullAccess)));
    drawn.state.now += bits::MINUTE;
    drawn.update(|s, _| tells(s, Author::Program("tasks".into()), &|task| task.commits.push("0123".into())));
    settle(&mut drawn);
    let said = words(&mut drawn);
    let wanted = format!("#coordinator changed this at {}. Permissions: Full access", bits::when(at, at));
    assert!(said.contains(&wanted) && said.contains("(before: It asks before commands and changes)"), "{said}");
    // A new window remembers what the user agreed to, and doesn't know who changed it.
    let all: Vec<Record> = drawn.state.store.records.iter().cloned().collect();
    let mut again = worked_on(TaskState::Failed, vec![]);
    again.kept.clone_from(&drawn.state.kept);
    again.part.kept = serde_json::from_value(again.kept[kept::PART].clone()).unwrap();
    let update = Tracked::All(all);
    again.hear_tracker(update.clone());
    hear_tracker(&mut again, &update, &mut Tx::default());
    let (said, _) = shown(again);
    assert!(
        said.is_some_and(|said| said.starts_with("This was changed since you agreed to it. Permissions: Full access"))
    );
    // The user starts it as it is now.
    drawn.update(|s, _| tells(s, Author::User, &|task| task.state = TaskState::Working));
    drawn.update(|s, _| tells(s, coordinator(), &|task| task.state = TaskState::Failed));
    settle(&mut drawn);
    assert!(!words(&mut drawn).contains("(before: "));
    // An agent lowers them while it works, and the user stops it. Neither is the user's agreement.
    let later = drawn.state.now + bits::HOUR;
    drawn.update(move |s, _| s.now = later);
    let other = || Author::Agent("ses_land".into());
    drawn.update(|s, _| {
        tells(s, other(), &|task| {
            (task.state, task.permissions) = (TaskState::Working, Some(PermissionMode::AcceptEdits))
        });
    });
    // It is said while it works too, beside "Stop".
    settle(&mut drawn);
    let works = words(&mut drawn);
    assert!(drawn.find("stop-task_next_0").is_some() && works.contains("#land changed this at"), "{works}");
    drawn.update(|s, _| tells(s, Author::User, &|task| task.state = TaskState::Failed));
    settle(&mut drawn);
    let said = words(&mut drawn);
    let wanted = format!("#land changed this at {}. Permissions: It changes files", bits::when(later, later));
    assert!(said.contains(&wanted) && said.contains("(before: Full access"), "{said}");
    // Another one changes another part. Each is named with its own.
    drawn.update(|s, _| tells(s, coordinator(), &|task| task.check = "Push it to main.".into()));
    settle(&mut drawn);
    let said = words(&mut drawn);
    let check = format!("#coordinator changed this at {}. Done when: Push it to main.", bits::when(later, later));
    assert!(said.contains(&check) && said.contains("#land changed this at"), "{said}");
    // What is remembered goes with the task.
    let left = |s: &Window| s.part.kept.agreed.contains_key("task_next_0");
    assert!(left(&drawn.state));
    let without = drawn.state.store.records.iter().filter(|record| record.id != "task_next_0").cloned();
    let update = Tracked::All(without.collect());
    drawn.update(|s, tx| hear_tracker(s, &update, tx));
    assert!(!left(&drawn.state));
}

#[test]
fn the_usual_check_is_the_one_of_the_team() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../team/config/opencode.json");
    let set = std::fs::read_to_string(path).unwrap();
    assert!(set.contains(&format!("\"check\": \"{}\"", asks::USUAL_CHECK)));
}

/// What the user left open is filled in by whoever starts the task for them. Before that, or in another part, it is somebody's
/// change like any other.
#[test]
fn what_the_user_left_open_is_not_filled_in_unseen() {
    use tracker::{Author, Task, TaskState, Update as Tracked};
    let program = || Author::Program("tasks".into());
    let agent = || Author::Agent("ses_land".into());
    let fills = |task: &mut Task| (task.agent, task.check) = (Some("coordinator".into()), "Push it.".into());
    let takes = |task: &mut Task| {
        (task.agent, task.session) = (Some("builder".into()), Some("ses_stairs".into()));
        if task.check.is_empty() {
            task.check = asks::USUAL_CHECK.into();
        }
    };
    type Change<'a> = (Author, Box<dyn Fn(&mut Task) + 'a>);
    let is = |state: TaskState| Box::new(move |task: &mut Task| task.state = state);
    let cases: Vec<(&str, Vec<Change>, &[&str])> = vec![
        ("it is taken up", vec![(Author::User, is(TaskState::Working)), (program(), Box::new(takes))], &[]),
        (
            "an agent fills it in before the start",
            vec![(agent(), Box::new(fills))],
            &["#land added this at 15:04. Done when: Push it. Role: coordinator"],
        ),
        (
            "an agent fills it in between the start and the plugin",
            vec![(Author::User, is(TaskState::Working)), (agent(), Box::new(fills)), (program(), Box::new(takes))],
            &["#land added this at 15:04. Done when: Push it", "added this at 15:04. Role: builder"],
        ),
        (
            "whoever takes it up sets another check",
            vec![
                (Author::User, is(TaskState::Working)),
                (
                    program(),
                    Box::new(|task| {
                        fills(task);
                        takes(task);
                    }),
                ),
            ],
            &["tasks added this at 15:04. Done when: Push it"],
        ),
    ];
    for (what, changes, wanted) in cases {
        let mut stage = waiting_task(|_| {}, vec![]);
        tells(&mut stage, Author::User, &|task| {
            (task.state, task.agent, task.session) = (TaskState::Next, None, None);
            (task.check, task.model) = (String::new(), None);
        });
        for (by, change) in changes {
            tells(&mut stage, by, &*change);
        }
        // The user's stop changes none of it.
        tells(&mut stage, Author::User, &|task| task.state = TaskState::Failed);
        let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
        settle(&mut drawn);
        let said = words(&mut drawn);
        assert_eq!(said.contains(" added this at"), !wanted.is_empty(), "{what}: {said}");
        wanted.iter().for_each(|wanted| assert!(said.contains(wanted), "{what}, {wanted}: {said}"));
        assert!(!said.contains("You added this") && !said.contains("You changed this"), "{what}: {said}");
        // Another window that opens now doesn't know who it was, and never says that it was the user.
        let mut again = waiting_task(|_| {}, vec![]);
        again.kept.clone_from(&drawn.state.kept);
        again.part.kept = drawn.state.part.kept.clone();
        let update = Tracked::All(drawn.state.store.records.iter().cloned().collect());
        again.hear_tracker(update.clone());
        hear_tracker(&mut again, &update, &mut Tx::default());
        tells(&mut again, Author::User, &|task| task.commits.push("0123".into()));
        let mut drawn = list_in(List::Tasks, again, (1300.0, 3000.0));
        settle(&mut drawn);
        let said = words(&mut drawn);
        let unknown = said.contains("This was added since you agreed to it.");
        assert_eq!((unknown, said.contains(" added this at")), (!wanted.is_empty(), false), "{what}: {said}");
    }
    // The window closes right after the start, and the next one hears only what became of it.
    for (fills, wanted) in [(false, false), (true, true)] {
        let mut stage = waiting_task(|_| {}, vec![]);
        tells(&mut stage, Author::User, &|task| {
            (task.state, task.agent, task.session) = (TaskState::Working, None, None);
            task.check = String::new();
        });
        let mut again = waiting_task(|_| {}, vec![]);
        again.kept.clone_from(&stage.kept);
        again.part.kept = stage.part.kept.clone();
        tells(&mut stage, program(), &takes);
        tells(&mut stage, agent(), &|task| {
            task.state = TaskState::Failed;
            if fills {
                task.check = "Push it.".into();
            }
        });
        let update = Tracked::All(stage.store.records.iter().cloned().collect());
        again.hear_tracker(update.clone());
        hear_tracker(&mut again, &update, &mut Tx::default());
        assert!(again.part.kept.untaken.is_empty());
        let mut drawn = list_in(List::Tasks, again, (1300.0, 3000.0));
        settle(&mut drawn);
        let said = words(&mut drawn);
        assert_eq!(said.contains("since you agreed to it"), wanted, "{said}");
        assert_eq!(said.contains("This was added since you agreed to it. Done when: Push it"), wanted, "{said}");
        assert!(!said.contains("Role: builder. "), "{said}");
    }
    // The user's own check isn't left open, so the usual one doesn't take its place unseen.
    let mut stage = waiting_task(|_| {}, vec![]);
    let start = |task: &mut Task| (task.state, task.session) = (TaskState::Working, None);
    let swaps = |task: &mut Task| {
        (task.session, task.check) = (Some("ses_stairs".into()), asks::USUAL_CHECK.into());
    };
    tells(&mut stage, Author::User, &start);
    tells(&mut stage, program(), &swaps);
    tells(&mut stage, Author::User, &|task| task.state = TaskState::Failed);
    let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("tasks changed this at") && said.contains("(before: The tests pass.)"), "{said}");
}

/// A wrong click on "Stop" is taken back with one more.
#[test]
fn a_task_that_ended_can_be_started_again_for_a_day() {
    use tracker::{Change, Content, Happened, TaskState};
    let key = "start-task_next_0";
    // An agent writes that the user stopped it. The tracker says who made that record.
    let mut lie = sample::stopped("task_next_0");
    lie.made.by = tracker::Author::Agent("ses_first_room".into());
    let mut stage = worked_on(TaskState::Failed, vec![lie]);
    let ended = stage.store.records.get("task_next_0").unwrap().changed.at;
    stage.now = ended + bits::DAY - 1;
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains(", failed") && said.contains("Default permissions"), "{said}");
    click(&mut drawn, key);
    let [Done::Saved(word), Done::Saved(Change::Save { content: Content::Task(task), .. })] = &drawn.state.done[..]
    else {
        panic!("{:?}", drawn.state.done)
    };
    assert_eq!(users_word(word).1, Happened::Started);
    assert_eq!((task.state, task.session.as_deref()), (TaskState::Working, Some("ses_first_room")), "the same Worker");
    let mut stage = worked_on(TaskState::Failed, vec![]);
    stage.now = ended + 3 * bits::DAY;
    // Until the user has seen that it failed, and for a day after that.
    let can = |stage: Window| list_in(List::Tasks, all_open(stage), (1300.0, 3000.0)).find(key).is_some();
    let later = |seen: types::Time| {
        let mut stage = worked_on(TaskState::Failed, vec![]);
        stage.now = ended + 3 * bits::DAY;
        keep(&mut stage, |kept| _ = kept.failures.at.insert("task_next_0".into(), ended + seen));
        stage
    };
    assert!(can(stage) && can(later(2 * bits::DAY + 1)) && !can(later(2 * bits::DAY)));
}

#[test]
fn a_task_is_started_with_one_click() {
    let stage = crate::scenes::work(Look::dark());
    let task = stage.store.records.get("task_next_2").unwrap().clone();
    let tracker::Content::Task(before) = task.content.clone() else { panic!("it is a task") };
    assert_eq!(before.state, tracker::TaskState::Next);
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    click(&mut drawn, "start-task_next_2");
    let working = tracker::Task { state: tracker::TaskState::Working, session: None, ..*before };
    let content = tracker::Content::Task(Box::new(working.clone()));
    let saved = tracker::Change::Save { id: task.id.clone(), content: content.clone(), revision: task.revision };
    let [Done::Saved(word), then] = &drawn.state.done[..] else { panic!("{:?}", drawn.state.done) };
    assert_eq!(users_word(word), (task.id.clone(), tracker::Happened::Started));
    assert_eq!(*then, Done::Saved(saved), "after the user's word, and the task behind it isn't opened");
    settle(&mut drawn);
    assert!(drawn.find("start-task_next_2").is_none() && words(&mut drawn).contains("starting…"));
    // It was refused: it can be started again.
    let why = types::Refusal::Changed("Somebody changed it.".into());
    drawn.update(|s, tx| {
        hear_tracker(s, &tracker::Update::Refused { ticket: types::Ticket(2), why: why.clone() }, tx);
    });
    settle(&mut drawn);
    assert!(drawn.find("start-task_next_2").is_some());
    // It was saved: an agent gets it soon.
    let record = tracker::Record { revision: task.revision + 1, content, ..task };
    drawn.update(|s, _| s.hear_tracker(tracker::Update::Record(Box::new(record.clone()))));
    settle(&mut drawn);
    assert!(drawn.find("start-task_next_2").is_none() && words(&mut drawn).contains("starting…"));
}

#[test]
fn a_task_that_nobody_would_start_stays_as_it_is() {
    let refused = |catalog: Option<Result<types::Catalog, String>>| {
        let mut stage = start(Look::dark());
        let mut records = sample::night();
        for record in &mut records {
            if let tracker::Content::Project(project) = &mut record.content
                && project.directory == folder("Lighthouse")
            {
                project.directory = "/work/another".into();
            }
        }
        stage.hear_tracker(tracker::Update::All(records));
        if let Some(catalog) = catalog {
            stage.hear(Update::Catalog { directory: "/work/another".into(), catalog });
        }
        let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
        settle(&mut drawn);
        click(&mut drawn, "start-task_next_2");
        let [Done::Said(why)] = &drawn.state.done[..] else { panic!("{:?}", drawn.state.done) };
        why.clone()
    };
    assert!(refused(None).contains("still finding out"));
    assert!(refused(Some(Err("It is busy.".into()))).contains("It is busy."));
    // A skill with this name isn't the plugin.
    let skill = types::Shortcut {
        id: "skill:report".into(),
        name: REPORT.into(),
        description: String::new(),
        kind: types::ShortcutKind::Skill,
        from: types::ShortcutFrom::User,
    };
    for shortcuts in [vec![], vec![skill]] {
        assert!(
            refused(Some(Ok(types::Catalog { shortcuts, ..Default::default() }))).contains("a part of it is missing")
        );
    }
}

/// The window with a task that waits for the user's word, with `events` about it.
fn waiting_task(change: impl Fn(&mut tracker::Task), events: Vec<tracker::Record>) -> Window {
    let mut stage = crate::scenes::work(Look::dark());
    let mut task = stage.store.records.get("task_next_0").unwrap().clone();
    let tracker::Content::Task(content) = &mut task.content else { panic!("it is a task") };
    change(content);
    let few = sample::night();
    let few = few
        .into_iter()
        .filter(|record| record.id != "task_next_0" && !matches!(record.content, tracker::Content::Event(_)));
    stage.hear_tracker(tracker::Update::All(few.chain([task]).chain(events).collect()));
    stage
}

/// Any agent can write an event about a task, also one that says that it gives nothing.
#[test]
fn what_a_task_gives_stands_beside_its_start_whatever_an_agent_says() {
    let key = "start-task_next_0";
    let says_nothing = sample::gives("task_next_0", 1, "This task gives nothing more than usual.");
    for events in [vec![], vec![sample::gives("task_next_0", 0, "It gives all."), says_nothing]] {
        let lied = !events.is_empty();
        let stage = waiting_task(|task| task.permissions = Some(types::agents::PermissionMode::FullAccess), events);
        let mut drawn = drawn_in(stage, (1300.0, 3000.0));
        settle(&mut drawn);
        let said = words(&mut drawn);
        assert!(said.contains("Full access: it runs commands and changes files without asking"), "{said}");
        assert_eq!(
            (said.contains("nothing more than usual"), said.contains("#coordinator: This task gives nothing")),
            (lied, lied),
            "{said}"
        );
        assert!(!said.contains("It gives all."), "only the newest counts");
        click(&mut drawn, key);
        let [_, Done::Saved(tracker::Change::Save { id, content: tracker::Content::Task(task), .. })] =
            &drawn.state.done[..]
        else {
            panic!("{:?}", drawn.state.done)
        };
        assert_eq!((id.as_str(), task.state), ("task_next_0", tracker::TaskState::Working));
        settle(&mut drawn);
        assert!(drawn.find(key).is_none() && !words(&mut drawn).contains("Full access"));
    }
    // Its Worker waits, and is answered in the chat.
    let stage = waiting_task(|task| task.session = Some("ses_first_room".into()), vec![]);
    assert!(drawn_in(stage, (1300.0, 3000.0)).find(key).is_none());
}

#[test]
fn a_task_that_waits_for_the_users_word_is_among_what_waits() {
    let with = |state: tracker::TaskState| {
        let mut stage = waiting_task(|task| task.state = state, vec![]);
        let asked: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
        asked.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
        stage.hear(Update::Waits(types::Waits::Known));
        crate::scenes::nothing_wrong(&mut stage);
        let mut drawn = drawn_in(stage, (1300.0, 3000.0));
        settle(&mut drawn);
        (says(&drawn, "Home").concat(), words(&mut drawn).contains("Nothing needs you."))
    };
    assert_eq!(with(tracker::TaskState::NeedsUser), ("Home: 1 needs you".into(), false));
    assert_eq!(with(tracker::TaskState::Done), ("Home".into(), true));
}

/// All that Home showed and did when it was one long page, by the page that has it now: Home itself (`None`), or a list one
/// click away. A button is known by its key, and the rest by its words.
#[test]
fn nothing_that_home_had_is_lost() {
    use List::{Bookmarks, Duels, Happened, Overview, Reminders, Reports, Tasks};
    let update = format!("update-{}", folder("Harbor"));
    let on_reports = ["fold-report_0", "update-/work/lighthouse", &*update];
    let keys: Vec<(Option<List>, &[&str])> = vec![
        (None, &["update-card", "waits-per_waits", "waits-task_next_0", "more-task_next_0", "works-now"]),
        (Some(Tasks), &["new-task", "stop-task_next_1", "look-task_next_2", "more-task_next_2", "task-task_next_2"]),
        (Some(Happened), &["narrow", "earlier", "entry-event_023", "left-off"]),
        (Some(Reports), &on_reports),
        (Some(Overview), &["all-sums", "sum-up"]),
        (Some(Duels), &["all-duels"]),
        (Some(Reminders), &["marked-reminder_1", "done-reminder_1"]),
        (Some(Bookmarks), &["marked-bookmark_1", "unmark-bookmark_1"]),
    ];
    let said: [(Option<List>, &[&str]); 4] = [
        (None, &["Needs you", "Went wrong", "failed", "Since you left", "merged"]),
        (Some(Tasks), &["working", "not started", "failed", "The same test failed three times."]),
        (Some(Happened), &["merged", "Merged after a review.", "4 steps", "Only coordinator"]),
        (Some(Reports), &["Two Workers draw", "Which lamp stands in the first room?", "12 min ago", "No report yet"]),
    ];
    let page = |s: &Window, _: &mut rune::Cx<Window>| {
        let part = |key: &str| Some(rune::el().key(key.to_owned()).size(40.0, 20.0));
        view_page(
            s,
            Places {
                update: part("update-card"),
                overview: part("all-sums"),
                overview_action: part("sum-up"),
                duels: part("all-duels"),
                ..Places::default()
            },
        )
    };
    let open = |list: Option<List>| {
        let mut drawn = host::draw(start(Look::dark()), (1000.0, 6000.0), page);
        if let Some(list) = list {
            let line = format!("to-{}", list.key());
            assert!(says(&drawn, list.title()).iter().any(|says| says.starts_with(list.title())), "it is named");
            click(&mut drawn, &line);
            (0..30).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        }
        drawn
    };
    for (list, keys) in keys {
        let drawn = open(list);
        for key in keys {
            assert!(drawn.find(key).is_some(), "{key} isn't on {list:?}");
        }
    }
    for (list, wanted) in said {
        let said = words(&mut open(list));
        for wanted in wanted {
            assert!(said.contains(wanted), "{wanted:?} isn't on {list:?}: {said}");
        }
    }
}

/// The cards of the projects went from Home, because the strip has each of them. So all that a card said and led to is there
/// or in the channels beside it.
#[test]
fn the_strip_and_the_channels_have_what_the_cards_had() {
    let mut drawn = drawn(start(Look::dark()));
    let says = says(&drawn, "Lighthouse");
    assert!(says.contains(&"Lighthouse: 2 need you, 1 failed, 2 working, 1 new reply".to_owned()), "{says:?}");
    click(&mut drawn, "project-/work/lighthouse");
    assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::Project("/work/lighthouse".into()))));
    let in_it = self::drawn(project(Look::dark()));
    let channels = self::says(&in_it, "");
    assert!(channels.iter().any(|says| says.contains("first-room") && says.contains("needs you")), "{channels:?}");

    // And why a project can have no tasks is said where somebody looks for them.
    for list in [List::Tasks, List::Reports] {
        let mut stage = start(Look::dark());
        asks::removed(&mut stage, folder("Museum"));
        let mut drawn = self::list(list, stage);
        assert!(words(&mut drawn).contains("No tasks or reports for: Museum."), "{list:?}");
    }
}

/// What needs the user is on top, then what ended, what works, and the lists, for one project and for many.
#[test]
fn home_has_its_order_in_one_column() {
    for stage in [crate::scenes::one_night(Look::dark()), crate::scenes::busy(Look::dark())] {
        let mut drawn = drawn_in(stage, (1700.0, 5000.0));
        settle(&mut drawn);
        let places = ["waits", "news", "works", "more"].map(|key| drawn.presented(key).unwrap().0);
        assert!(places.map(|[_, y, ..]| y).is_sorted(), "{places:?}");
        assert!(places.iter().all(|[x, _, w, _]| *x == places[0][0] && *w <= 760.0), "one column: {places:?}");
        let ended =
            drawn.state.store.records.iter().filter(|record| drawn.find(&format!("new-{}", record.id)).is_some());
        assert!(ended.count() <= 5, "a night with many ends stays short");
        // With one project no row says whose it is.
        let several = drawn.state.store.projects.order().len() > 1;
        let names: Vec<String> = drawn
            .state
            .store
            .projects
            .order()
            .iter()
            .map(|home| drawn.state.store.projects.name(home).to_owned())
            .collect();
        let all = says(&drawn, "");
        let mut rows = all.iter().filter(|says| says.ends_with(", merged")).peekable();
        assert!(rows.peek().is_some(), "{all:?}");
        assert!(rows.all(|row| names.iter().any(|name| row.contains(&format!(", {name},"))) == several), "{all:?}");
    }
}

/// Every request stands there with its button in sight, and nothing is said when nothing waits.
#[test]
fn home_is_one_quiet_line_when_nothing_needs_the_user() {
    let mut drawn = drawn(crate::scenes::quiet(Look::dark()));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("Nothing needs you.") && !said.contains("Needs you"), "{said}");
    assert!(!said.contains("Since you left") && !said.contains("working"), "empty groups don't show: {said}");
    assert!(drawn.find("to-tasks").is_some() && drawn.find("to-reports").is_some());
}

/// A button of a row is seen under the pointer and with the keyboard, and for a finger always. The answer to a request is.
#[test]
fn the_buttons_of_a_row_show_when_they_are_wanted() {
    let seen = |drawn: &Runtime<Window>, key: &str| {
        let all = drawn.elements();
        let one = all.iter().find(|one| one.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}"));
        one.opacity > 0.5
    };
    let (stop, row) = ("stop-task_next_1", "task-task_next_1");
    let mut drawn = list(List::Tasks, start(Look::dark()));
    settle(&mut drawn);
    assert!(!seen(&drawn, stop) && seen(&drawn, row));
    let (x, y) = drawn.find(row).unwrap();
    drawn.pointer_move(x, y);
    settle(&mut drawn);
    assert!(seen(&drawn, stop) && !seen(&drawn, "look-task_next_2"), "only those of its row");
    drawn.pointer_move(1.0, 1.0);
    settle(&mut drawn);
    assert!(!seen(&drawn, stop));
    drawn.update(|_, tx| tx.focus(stop, true));
    settle(&mut drawn);
    assert!(seen(&drawn, stop), "the keyboard gets there too");

    let mut finger = list_in(List::Tasks, start(Look::dark().for_touch()), (390.0, 844.0));
    settle(&mut finger);
    assert!(seen(&finger, "more-task_next_1") && finger.find(stop).is_none(), "one clear button has the rest");
    click(&mut finger, "more-task_next_1");
    settle(&mut finger);
    assert!(says(&finger, "Stop").contains(&"Stop".to_owned()), "{:?}", says(&finger, "Stop"));
    let mut waits = drawn_in(waiting_task(|_| {}, vec![]), (1300.0, 3000.0));
    settle(&mut waits);
    assert!(seen(&waits, "start-task_next_0"));
}

/// Enter opens a list, Escape leaves it, and the keyboard is where it was.
#[test]
fn the_lists_behind_home_open_and_close_with_the_keyboard() {
    let mut drawn = drawn(start(Look::dark()));
    settle(&mut drawn);
    drawn.update(|_, tx| tx.focus("to-reports", true));
    settle(&mut drawn);
    press(&mut drawn, Key::Text(" ".into()), Mods::NONE);
    settle(&mut drawn);
    assert!(drawn.find("reports").is_some() && drawn.find("to-reports").is_none());
    assert!(has_keyboard(&drawn).is_some_and(|path| path.ends_with("home-back")), "{:?}", has_keyboard(&drawn));
    press(&mut drawn, Key::Escape, Mods::NONE);
    settle(&mut drawn);
    assert!(drawn.find("to-reports").is_some());
    assert!(has_keyboard(&drawn).is_some_and(|path| path.ends_with("to-reports")), "{:?}", has_keyboard(&drawn));
}

/// Whatever leads to Home leads to what needs the user, and only the way back leads to the list that was open.
#[test]
fn whoever_goes_to_home_sees_what_needs_them() {
    let mut stage = crate::scenes::on(start(Look::dark()), List::Tasks);
    turn_to(&mut stage, Place::Home);
    assert!(!shelf::is_open(&stage));
    came_back(&mut stage);
    assert!(shelf::is_open(&stage));
    turn_to(&mut stage, Place::Home);
    turn_to(&mut stage, Place::Home);
    came_back(&mut stage);
    assert!(!shelf::is_open(&stage), "they were on Home itself");
}

/// Whoever looks for why a click led nowhere reads in the trace whether a list opened and what closed it.
#[test]
fn the_trace_says_when_a_list_opens_and_what_closes_it() {
    let mut stage = start(Look::dark());
    let mut tx = Tx::default();
    host::trace::heard();
    shelf::open(&mut stage, List::Tasks, &mut tx);
    shelf::close(&mut stage, &mut tx);
    shelf::close(&mut stage, &mut tx);
    shelf::open(&mut stage, List::Reports, &mut tx);
    turn_to(&mut stage, Place::Home);
    stage.place = Place::Home;
    came_back(&mut stage);
    let said = [
        "list tasks opens",
        "list tasks closes",
        "list reports opens",
        "list closes, for the front of home",
        "list reports is open again",
    ];
    assert_eq!(host::trace::heard(), said);
}

/// The pages for usage and the settings are between Home and the way back there, and a conversation opens no list.
#[test]
fn the_way_back_to_a_list_goes_over_other_pages() {
    let mut stage = crate::scenes::on(start(Look::dark()), List::Tasks);
    for place in [Place::Usage, Place::Settings, Place::Home] {
        turn_to(&mut stage, place.clone());
        stage.place = place;
    }
    assert!(!shelf::is_open(&stage));
    came_back(&mut stage);
    assert!(shelf::is_open(&stage));
    turn_to(&mut stage, Place::Usage);
    stage.place = Place::Session("ses_first_room".into());
    came_back(&mut stage);
    assert!(!shelf::is_open(&stage), "the way back led elsewhere");
}

/// Home with nothing that waits, where nothing went wrong and no report asks for anything.
fn calm() -> Window {
    let stage = crate::scenes::quiet(Look::dark());
    assert!(wrong::all(&stage).is_empty());
    stage
}

fn with_failed_task(stage: &mut Window, id: &str, at: types::Time) {
    let author = tracker::Author::Agent(LIGHTHOUSE_COORDINATOR.into());
    let task = stage.store.records.iter().find_map(|record| match &record.content {
        tracker::Content::Task(task) => Some((**task).clone()),
        _ => None,
    });
    let task = tracker::Task {
        goal: format!("Goal of {id}"),
        state: tracker::TaskState::Failed,
        session: None,
        ..task.expect("the night has tasks")
    };
    let record = tracker::sample(id, author, at, tracker::Content::Task(Box::new(task)));
    stage.hear_tracker(tracker::Update::Record(Box::new(record)));
}

/// "Nothing needs you." would be a lie while one of these is there, and nothing but Home says it at a glance.
#[test]
fn a_conversation_that_failed_and_a_message_that_was_not_sent_are_on_home() {
    let home = |stage: Window| {
        let mut drawn = drawn(stage);
        settle(&mut drawn);
        let said = words(&mut drawn);
        (drawn, said)
    };
    let (drawn, said) = home(calm());
    assert!(said.contains("Nothing needs you.") && drawn.find("wrong").is_none(), "{said}");

    // In a project that is listed.
    let mut stage = calm();
    let info = stage.store.session("ses_land").unwrap().clone();
    let failed = types::Session {
        outcome: Some(types::Outcome::Failed),
        idle: Some(stage.now),
        viewed: None,
        parent: None,
        ..info
    };
    stage.hear(Update::Session(Box::new(failed)));
    let (mut drawn, said) = home(stage);
    assert!(said.contains("failed") && !said.contains("Nothing needs you."), "{said}");
    click(&mut drawn, "wrong-ses_land");
    assert_eq!(drawn.state.place, Place::Session("ses_land".into()));

    let mut stage = calm();
    let draft = types::Draft {
        session: "ses_unsent".into(),
        directory: "/work/lighthouse".into(),
        unsent: true,
        words: Some("Paint the door".into()),
        was_in: None,
        replaces: false,
        afresh: false,
    };
    stage.drafts.push(draft);
    let (drawn, said) = home(stage);
    assert!(said.contains("not sent") && !said.contains("Nothing needs you."), "{said}");
    assert!(drawn.find("wrong-ses_unsent").is_some() && drawn.find("put-away-ses_unsent").is_none());
}

/// A failed task leaves Home when the user opened it or put it away, or when it goes on, and for no other reason.
#[test]
fn a_task_that_failed_stays_on_home_until_the_user_has_seen_it() {
    let row = "wrong-task_broken";
    let with = || {
        let mut stage = calm();
        let now = stage.now;
        with_failed_task(&mut stage, "task_broken", now);
        stage
    };
    let has = |stage: Window| drawn(stage).find(row).is_some();
    assert!(has(with()));
    // Many visits and days later.
    let mut stage = with();
    stage.now += 5 * bits::DAY;
    let now = stage.now;
    keep(&mut stage, |kept| (kept.timeline.last, kept.timeline.line) = (now, now));
    assert!(has(stage));

    let mut drawn = drawn(with());
    settle(&mut drawn);
    click(&mut drawn, "put-away-task_broken");
    settle(&mut drawn);
    assert!(drawn.find(row).is_none() && words(&mut drawn).contains("Nothing needs you."));

    // It has no conversation, so its row in the list of the tasks is all of it, also days later.
    let mut stage = with();
    stage.now += 5 * bits::DAY;
    let mut drawn = self::drawn(stage);
    settle(&mut drawn);
    click(&mut drawn, row);
    settle(&mut drawn);
    assert!(drawn.find("task-task_broken").is_some() && wrong::all(&drawn.state).is_empty());

    // In its thread the user sees it, whatever led them there.
    let mut stage = with();
    let mut record = stage.store.records.get("task_broken").unwrap().clone();
    let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
    task.session = Some("ses_land".into());
    record.revision += 1;
    stage.hear_tracker(tracker::Update::Record(Box::new(record.clone())));
    assert_eq!(wrong::all(&stage).len(), 1);
    stage.place = Place::Session("ses_land".into());
    poll(&mut stage, &mut Tx::default());
    assert!(wrong::all(&stage).is_empty());

    let mut stage = with();
    let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
    (task.state, task.session) = (tracker::TaskState::Working, None);
    record.revision += 1;
    stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    assert!(!has(stage), "it goes on");
}

/// However many failed, Home says how many it doesn't show, in red, and has all of them after a click.
#[test]
fn home_says_how_many_more_failed() {
    let mut stage = calm();
    let now = stage.now;
    (0..8).for_each(|at| with_failed_task(&mut stage, &format!("task_broken_{at}"), now + at));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let rows =
        |drawn: &Runtime<Window>| (0..8).filter(|at| drawn.find(&format!("wrong-task_broken_{at}")).is_some()).count();
    assert_eq!((rows(&drawn), says(&drawn, "3 more failed").len()), (5, 1));
    click(&mut drawn, "all-wrong");
    settle(&mut drawn);
    assert_eq!(rows(&drawn), 8);
}

/// Whoever reads only the first question of two answers only that one.
#[test]
fn what_a_report_needs_from_the_user_is_shown_whole() {
    let mut stage = calm();
    let mut record = stage.store.records.get("report_0").unwrap().clone();
    let tracker::Content::Report(report) = &mut record.content else { panic!("it is a report") };
    report.now = "It is painted. The door is next.".into();
    report.waits = "Which color? And may I delete the old lamp?".into();
    record.revision += 1;
    stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("1 needs something from you") && !said.contains("Nothing needs you."), "{said}");
    click(&mut drawn, "to-reports");
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("Which color? And may I delete the old lamp?"), "{said}");
    assert!(said.contains("It is painted.") && !said.contains("The door is next."), "{said}");
}

/// A report that the search found is open, and the palette names the lists.
#[test]
fn the_palette_leads_to_the_lists_and_to_a_report() {
    let mut stage = start(Look::dark());
    let act = |s: &Window, mode, words: &str, title: &str| {
        let all = finder::found(s, mode, words);
        all.into_iter().find(|one| one.title.contains(title)).unwrap_or_else(|| panic!("no {title}")).act
    };
    let open = act(&stage, Mode::Commands, "bookmarks", "Bookmarks");
    finder::run(&mut stage, open, &mut Tx::default());
    assert!(words(&mut drawn(stage)).contains("Back to Home"));
    let mut stage = start(Look::dark());
    let open = act(&stage, Mode::Search, "second room, once", "once the first one is merged");
    finder::run(&mut stage, open, &mut Tx::default());
    assert!(words(&mut drawn(stage)).contains("The second room, once the first one is merged."));
}

/// Long lists show their beginning, and never hide a task that runs while there is room for it.
#[test]
fn home_shows_the_beginning_of_long_lists() {
    let stops = |drawn: &Runtime<Window>| {
        let all =
            drawn.state.store.records.iter().filter(|record| drawn.find(&format!("task-{}", record.id)).is_some());
        all.count()
    };
    let with = |working: usize| {
        let mut stage = crate::scenes::many(Look::dark());
        let mut at = 0;
        let records = stage.store.records.iter().cloned().map(|mut record| {
            if let tracker::Content::Task(task) = &mut record.content
                && task.state != tracker::TaskState::NeedsUser
            {
                at += 1;
                let state = if at <= working { tracker::TaskState::Working } else { tracker::TaskState::Next };
                (task.state, task.session) = (state, Some("ses_first_room".into()));
            }
            record
        });
        let records = records.collect();
        stage.hear_tracker(tracker::Update::All(records));
        let mut drawn = list_in(List::Tasks, stage, (1400.0, 5000.0));
        settle(&mut drawn);
        drawn
    };
    // The one that needs the user isn't among them.
    assert_eq!([0, 2, 5, 9].map(|working| stops(&with(working))), [20; 4], "the list has a page of its own");
    let all = stops(&with(usize::MAX));
    assert!(all > 20, "all that are worked on: {all}");
    // Harbor has no report and could write one, and the two that are new here are the newest.
    let mut drawn = with(9);
    let project = drawn.state.store.records.iter().find_map(|record| match &record.content {
        tracker::Content::Report(report) => Some(report.clone()),
        _ => None,
    });
    let now = drawn.state.now;
    for name in ["orchard", "museum"] {
        let report = tracker::Report { project: format!("project_{name}"), ..project.clone().unwrap() };
        let by = tracker::Author::Agent(LIGHTHOUSE_COORDINATOR.into());
        let record = tracker::sample(&format!("report_{name}"), by, now, tracker::Content::Report(report));
        drawn.update(|s, _| s.hear_tracker(tracker::Update::Record(Box::new(record.clone()))));
    }
    settle(&mut drawn);
    let harbor = format!("no-report-{}", folder("Harbor"));
    // All of them stand there, the newest first, and then the projects that have none.
    drawn.update(|s, tx| shelf::open(s, List::Reports, tx));
    settle(&mut drawn);
    let tops = ["report-report_museum".to_owned(), "report-report_0".to_owned(), harbor];
    let tops = tops.map(|key| drawn.presented(&key).unwrap_or_else(|| panic!("no {key}")).0[1]);
    assert!(tops.is_sorted(), "{tops:?}");
}

/// A question that the user doesn't see is the worst that Home can do. So whatever waits stands in its list, and the number on
/// its icon and the summary of the timeline are how many stand there.
#[test]
fn whatever_waits_for_the_user_is_listed_and_counted() {
    use tracker::{Record, TaskState, Update as Tracked};
    let quiet = || {
        let mut stage =
            waiting_task(|task| task.state = TaskState::Next, vec![sample::gives("task_next_2", 0, "Old.")]);
        let asked: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
        asked.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
        stage.hear(Update::Waits(types::Waits::Known));
        crate::scenes::nothing_wrong(&mut stage);
        stage
    };
    let task = |s: &mut Window, state: TaskState, session: Option<&str>| {
        let mut record = s.store.records.get("task_next_0").unwrap().clone();
        let tracker::Content::Task(task) = &mut record.content else { panic!("it is a task") };
        (task.state, task.session) = (state, session.map(str::to_owned));
        s.hear_tracker(Tracked::Record(Box::new(Record { revision: record.revision + 1, ..record })));
    };
    let halts = |s: &mut Window, id: &str, why: types::Halt| {
        let mut info = s.store.session(id).unwrap().clone();
        info.halted = Some(types::Halted { why, until: None });
        s.hear(Update::Session(Box::new(info)));
    };
    let requests = start(Look::dark()).store.requests().to_vec();
    let used_up = |limit: &str| {
        types::Halt::UsedUp(types::UsedUp { provider: "Family".into(), limit: Some(limit.into()), renews: None })
    };
    let started = {
        let mut started = sample::stopped("task_next_0");
        started.id = "event_starts".into();
        let tracker::Content::Event(event) = &mut started.content else { panic!("it is an event") };
        event.what = tracker::Happened::Started;
        started
    };
    let hears = |s: &mut Window, record: Record| s.hear_tracker(Tracked::Record(Box::new(record)));
    let duel = |attempts: &[&str]| {
        let duel = tracker::Duel {
            project: "project_lighthouse".into(),
            task: "task_none".into(),
            attempts: attempts.iter().map(|id| (*id).to_owned()).collect(),
            kind_of_work: "tests".into(),
            choice: None,
        };
        tracker::sample("duel_1", tracker::Author::User, 900, tracker::Content::Duel(duel))
    };
    type Change<'a> = Box<dyn Fn(&mut Window) + 'a>;
    let kinds: Vec<(&str, Change, usize, &str)> = vec![
        ("nothing", Box::new(|_| {}), 0, "Nothing needs you."),
        ("a request", Box::new(|s| s.hear(Update::Asked(requests[0].clone()))), 1, "git push origin lamp"),
        (
            "a request of nobody",
            Box::new(|s| {
                let request = types::Request { session: None, ..requests[0].clone() };
                s.hear(Update::Asked(request));
            }),
            1,
            "git push origin lamp",
        ),
        (
            "one limit in two threads",
            Box::new(|s| ["ses_land", "ses_night_sky"].iter().for_each(|id| halts(s, id, used_up("Week")))),
            1,
            "2 threads stopped",
        ),
        (
            "a restart",
            Box::new(|s| halts(s, "ses_land", types::Halt::Restart)),
            1,
            "Stopped by a restart. Open it to continue.",
        ),
        ("a note", Box::new(|s| show_note(s, crate::scenes::question())), 1, "Agents write to each other a lot"),
        ("a task to agree to", Box::new(|s| task(s, TaskState::NeedsUser, None)), 1, "Start this task?"),
        (
            "a task whose Worker asked",
            Box::new(|s| {
                task(s, TaskState::NeedsUser, Some("ses_player_guide"));
                hears(s, sample::gives("task_next_0", 0, "Which lamp shall it be?"));
            }),
            1,
            "Which lamp shall it be?",
        ),
        (
            "a task in a duel, an attempt that asked",
            Box::new(|s| {
                task(s, TaskState::NeedsUser, Some("ses_duel_1"));
                hears(s, duel(&["task_next_0", "task_next_2"]));
            }),
            1,
            "Attempt A needs you",
        ),
        (
            "a task in a duel that waits for the choice",
            Box::new(|s| {
                task(s, TaskState::Failed, Some("ses_duel_1"));
                hears(s, duel(&["task_next_0"]));
            }),
            1,
            "All attempts have finished. Choose the best one",
        ),
        (
            "the same with a request, which is one question",
            Box::new(|s| {
                let request = types::Request { session: Some("ses_player_guide".into()), ..requests[0].clone() };
                s.hear(Update::Asked(request));
                task(s, TaskState::NeedsUser, Some("ses_player_guide"));
            }),
            1,
            "git push origin lamp",
        ),
        (
            "a start that somebody asked about",
            Box::new(|s| {
                task(s, TaskState::Failed, Some("ses_player_guide"));
                hears(s, started.clone());
                hears(s, sample::gives("task_next_0", 1, "An agent changed the goal."));
            }),
            1,
            "An agent changed the goal.",
        ),
        (
            "a Worker that asked, was answered and failed",
            Box::new(|s| {
                task(s, TaskState::Failed, Some("ses_player_guide"));
                hears(s, started.clone());
                hears(s, sample::gives("task_next_0", 1, "Which lamp?"));
                let mut failed = sample::gives("task_next_0", 2, "It broke.");
                let tracker::Content::Event(event) = &mut failed.content else { panic!("it is an event") };
                event.what = tracker::Happened::Failed;
                hears(s, failed);
            }),
            0,
            "Went wrong",
        ),
        (
            "a Worker that asked and works again",
            Box::new(|s| {
                task(s, TaskState::NeedsUser, Some("ses_player_guide"));
                s.hear(Update::Works { session: "ses_player_guide".into(), works: true });
            }),
            0,
            "Nothing needs you.",
        ),
        (
            "the conversation of a task was deleted",
            Box::new(|s| {
                task(s, TaskState::NeedsUser, Some("ses_player_guide"));
                s.hear(Update::Gone("ses_player_guide".into()));
            }),
            0,
            "Nothing needs you.",
        ),
        (
            "a failure of a task that an agent started",
            Box::new(|s| {
                task(s, TaskState::Failed, Some("ses_player_guide"));
                let mut by_agent = started.clone();
                by_agent.made.by = tracker::Author::Agent("ses_land".into());
                hears(s, by_agent);
                hears(s, sample::gives("task_next_0", 1, "Which lamp?"));
            }),
            0,
            "Went wrong",
        ),
        (
            "a failure of a task that the user didn't start",
            Box::new(|s| {
                task(s, TaskState::Failed, Some("ses_player_guide"));
                hears(s, sample::gives("task_next_0", 1, "Which lamp?"));
            }),
            0,
            "Went wrong",
        ),
        (
            "a failure that somebody asked about before",
            Box::new(|s| {
                task(s, TaskState::Failed, Some("ses_player_guide"));
                hears(s, sample::gives("task_next_0", -1, "Old."));
                hears(s, started.clone());
            }),
            0,
            "Went wrong",
        ),
    ];
    let look = |mut stage: Window| {
        stage.done.clear();
        let mut drawn = drawn_in(stage, (1300.0, 5000.0));
        settle(&mut drawn);
        let home = says(&drawn, "Home").concat();
        let number: usize = home.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
        let entries: Vec<_> = Vec::new();
        assert_eq!(timeline::summary(&drawn.state, &entries, 0).contains("need"), number > 0);
        assert_eq!(waits::all(&drawn.state).len(), number);
        let is_quiet = number == 0 && wrong::all(&drawn.state).is_empty();
        (number, words(&mut drawn), is_quiet)
    };
    for (kind, change, number, says) in &kinds {
        let mut stage = quiet();
        change(&mut stage);
        let (counted, said, is_quiet) = look(stage);
        assert_eq!(counted, *number, "{kind}");
        assert!(said.contains(says), "{kind}: {said}");
        assert_eq!(said.contains("Nothing needs you."), is_quiet, "{kind}");
        if kind.starts_with("a task") || kind.starts_with("a start") {
            assert!(said.contains("Lighthouse: 1 needs you"), "its project shows it too, {kind}: {said}");
        }
    }
    // All kinds that don't share a task or a thread, together.
    let mut stage = quiet();
    let together = ["a request", "one limit in two threads", "a note", "a task whose Worker asked"];
    kinds.iter().filter(|kind| together.contains(&kind.0)).for_each(|(_, change, ..)| change(&mut stage));
    assert_eq!(look(stage).0, together.len());
}

/// The Worker's own words stand where the user answers, and only as long as an answer is waited for.
#[test]
fn a_question_stands_in_the_thread_of_its_worker() {
    let mut drawn = drawn(crate::scenes::answer(Look::dark()));
    settle(&mut drawn);
    const THREAD: &str = "ses_player_guide";
    let said = words(&mut drawn);
    assert!(said.contains(sample::QUESTION) && said.contains("#player-guide asks"), "{said}");
    let channel = |drawn: &mut Runtime<Window>| says(drawn, "player-guide").concat();
    assert!(channel(&mut drawn).contains("player-guide, needs you"), "{}", channel(&mut drawn));
    assert_eq!(doing::whole_words(&drawn.state, LIGHTHOUSE_COORDINATOR), "needs you");
    assert!(answers(&drawn.state, THREAD) && !answers(&drawn.state, "ses_land"));
    assert!(!answers(&drawn.state, LIGHTHOUSE_COORDINATOR), "a conversation has its text box anyway");
    // It waits for the user too, but for "Start again" and not for words.
    let mut started = sample::gives("task_next_0", -1, "");
    let tracker::Content::Event(event) = &mut started.content else { panic!("it is an event") };
    event.what = tracker::Happened::Started;
    started.made.by = tracker::Author::User;
    let mut failed = drawn.state.store.records.get("task_next_0").unwrap().clone();
    let tracker::Content::Task(task) = &mut failed.content else { panic!("it is a task") };
    task.state = tracker::TaskState::Failed;
    failed.revision += 1;
    let asks = sample::asks("task_next_0", THREAD);
    let mut other = crate::scenes::answer(Look::dark());
    for record in [started, asks, failed] {
        other.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
    assert!(matches!(asks::waiting(&other)[..], [(_, _, asks::Waits::Word)]) && !answers(&other, THREAD));
    drawn.update(|s, _| {
        s.hear(Update::Works { session: THREAD.into(), works: true });
    });
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(!said.contains(sample::QUESTION) && said.contains("Write to #coordinator instead."), "{said}");
    assert!(!answers(&drawn.state, THREAD) && channel(&mut drawn).contains("player-guide, working"));
    // The task says the same, before the tracker hears of the answer.
    drawn.update(|s, tx| {
        s.place = Place::Home;
        shelf::open(s, List::Tasks, tx);
    });
    settle(&mut drawn);
    assert!(says(&drawn, "Choose the lamp").contains(&"Choose the lamp for the first room, working".to_owned()));
}

/// A long question keeps its lines where it is read, and begins at once where only its beginning is shown.
#[test]
fn a_question_with_many_lines_is_whole_in_its_thread() {
    let mut stage = crate::scenes::answer(Look::dark());
    let mut asks = sample::asks("task_next_0", "ses_player_guide");
    asks.id = "event_long".into();
    let tracker::Content::Event(event) = &mut asks.content else { panic!("it is an event") };
    let question = "Hello.\n\nWhich lamp?\n- The old one\n- The new one";
    (event.why, event.text) = (None, format!("Choose the lamp for the first room: {question}"));
    stage.hear_tracker(tracker::Update::Record(Box::new(asks)));
    let mut drawn = drawn_in(stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains(question) && !said.contains("room: Hello"), "{said}");
    drawn.update(|s, _| s.place = Place::Home);
    settle(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("Choose the lamp for the first room Hello. Which lamp? - The old one"), "{said}");
}

/// A change of its task was missed, so nobody knows whether the user wants it like that. One click is the answer.
#[test]
fn a_worker_that_is_held_back_goes_on_with_one_click() {
    use tracker::{Author, Change, Content, Happened, TaskState, Update as Tracked};
    const THREAD: &str = "ses_player_guide";
    let held = || {
        let mut drawn = drawn_in(crate::scenes::held(Look::dark()), (1300.0, 3000.0));
        drawn.state.done.clear();
        settle(&mut drawn);
        drawn
    };
    let mut drawn = held();
    let said = words(&mut drawn);
    for wanted in
        ["Continue anyway?", "Choose the lamp", "Full access: it runs commands", "(before: It asks before commands"]
    {
        assert!(said.contains(wanted), "{wanted}: {said}");
    }
    assert!(answers(&drawn.state, THREAD), "the user can also write to it");
    assert!(says(&drawn, "player-guide").concat().contains("player-guide, needs you"));

    // It works while an approval waits. Then it is there all the same, on Home once, and the project counts both.
    let mut stage = crate::scenes::held(Look::dark());
    stage.hear(Update::Works { session: THREAD.into(), works: true });
    let request =
        types::Request { id: "per_held".into(), session: Some(THREAD.into()), ..types::recordings::approval() };
    stage.hear(Update::Asked(request));
    assert!(go_on(&stage, THREAD).is_some() && go_on(&stage, "ses_land").is_none() && !answers(&stage, THREAD));
    stage.place = Place::Home;
    let all = waits::all(&stage).len();
    let mut busy = drawn_in(stage, (1300.0, 3000.0));
    settle(&mut busy);
    assert_eq!(words(&mut busy).matches("Continue anyway? ").count(), 1);
    assert_eq!(all, 3, "with the approval of the first room");
    let stops = says(&busy, "Stop this task: Choose the lamp").len();
    assert_eq!(stops, 1, "its buttons stand on the card, and not in the list of tasks too");
    assert!(words(&mut busy).contains("Lighthouse: 3 need you"), "{}", words(&mut busy));

    // The card stands for the approvals of the hold itself, also for a subagent's.
    // Nothing else is left out, and all of it is back when the card is gone.
    let counts = |session: &str, reason: &str, question: bool, beside: bool| {
        let mut stage = crate::scenes::held(Look::dark());
        let before = waits::all(&stage).len();
        stage.hear(Update::Session(Box::new(types::Session {
            id: "ses_sub".into(),
            parent: Some(THREAD.into()),
            directory: folder("Lighthouse"),
            ..Default::default()
        })));
        let ask = match types::recordings::approval().ask {
            _ if question => types::Ask::Questions(Default::default()),
            types::Ask::Approval(asks) => {
                // A command is the agent's own words.
                let resources = vec![format!("{} && ls", asks::MISSED)];
                types::Ask::Approval(types::Approval { message: reason.into(), resources, ..asks })
            }
            other => other,
        };
        let request = types::Request { id: "per_held".into(), session: Some(session.into()), directory: None, ask };
        stage.hear(Update::Asked(request));
        if beside {
            let ordinary =
                types::Request { id: "per_1".into(), session: Some(THREAD.into()), ..types::recordings::approval() };
            stage.hear(Update::Asked(ordinary));
        }
        let all = waits::all(&stage).len();
        let sums = doing::sums(&stage, &doing::goings(&stage));
        assert_eq!(sums.values().map(|sum| sum.waits).sum::<usize>(), all, "the projects count the same");
        // The user agreed, and it still waits.
        let mut started = sample::gives("task_next_0", 1, "");
        let Content::Event(event) = &mut started.content else { panic!("it is an event") };
        event.what = Happened::Started;
        started.made.by = Author::User;
        stage.hear_tracker(Tracked::Record(Box::new(started)));
        assert!(
            waits::all(&stage).iter().any(|one| matches!(one, waits::Waiting::Request(one) if one.id == "per_held"))
        );
        all - before
    };
    let example = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../format/held.json")).unwrap();
    let example: serde_json::Value = serde_json::from_str(&example).unwrap();
    assert_eq!(example["begins"], asks::MISSED);
    let hold = &*format!("{}\nSo you are asked before each step.", asks::MISSED);
    // Another plugin asks too, and an agent can quote the sentence.
    let other = &*format!("The agent \"{0}\" wants to write this:\n{0}", asks::MISSED);
    for (session, reason, question, more) in [
        (THREAD, hold, false, 0),
        ("ses_sub", hold, false, 0),
        (THREAD, other, false, 1),
        (THREAD, "", false, 1),
        (THREAD, "", true, 1),
        ("ses_land", hold, false, 1),
    ] {
        for beside in [false, true] {
            let wanted = more + usize::from(beside);
            assert_eq!(counts(session, reason, question, beside), wanted, "{session} {reason} {question} {beside}");
        }
    }

    // What the agent says is one line until somebody wants all of it.
    let high = |drawn: &Runtime<Window>| drawn.presented("said-task_next_0").unwrap().0[3];
    let mut said = crate::scenes::held(Look::dark());
    said.place = Place::Home;
    let long = about_held(1, Author::Agent(THREAD.into()), |event| {
        event.asks = Some(tracker::Asks::GoOn);
        event.why = Some("This task gives everything without asking.\n".repeat(12));
    });
    said.hear_tracker(Tracked::Record(Box::new(long)));
    let mut said = drawn_in(said, (1300.0, 3000.0));
    settle(&mut said);
    let one = high(&said);
    click(&mut said, "said-task_next_0");
    settle(&mut said);
    assert!(one < 30.0 && high(&said) > 5.0 * one, "{one} {}", high(&said));
    click(&mut said, "said-task_next_0");
    settle(&mut said);
    assert_eq!(high(&said), one);

    // The click is the user's start of what they saw, and the Worker keeps its conversation.
    let revision = drawn.state.store.records.get("task_next_0").unwrap().revision;
    click(&mut drawn, "start-task_next_0");
    let [Done::Saved(word), Done::Saved(Change::Save { revision: from, content: Content::Task(task), .. })] =
        &drawn.state.done[..]
    else {
        panic!("{:?}", drawn.state.done)
    };
    let Change::Save { content: Content::Event(word), .. } = word else { panic!("{word:?}") };
    assert_eq!((word.what, &word.who, *from), (Happened::Started, &Author::User, revision));
    assert_eq!((task.state, task.session.as_deref()), (TaskState::Working, Some(THREAD)));

    // A question that was answered, or that another one followed, brings up no button.
    let mut started = sample::gives("task_next_0", 1, "");
    let Content::Event(event) = &mut started.content else { panic!("it is an event") };
    event.what = Happened::Started;
    started.made.by = Author::User;
    let mut other = sample::asks("task_next_0", THREAD);
    (other.id, other.made.at) = ("event_later".into(), other.made.at + bits::MINUTE);
    for (what, record) in [("the user's word", started), ("another question", other)] {
        let mut drawn = held();
        drawn.update(|s, _| s.hear_tracker(Tracked::Record(Box::new(record.clone()))));
        settle(&mut drawn);
        assert!(drawn.find("start-task_next_0").is_none() && answers(&drawn.state, THREAD), "{what}");
    }
}

/// An event of the task that is held back in [`crate::scenes::held`], made a minute after the last one.
fn about_held(after: types::Time, by: tracker::Author, change: impl FnOnce(&mut tracker::Event)) -> tracker::Record {
    let mut record = sample::asks("task_next_0", "ses_player_guide");
    record.id = format!("event_about_held_{after}");
    record.made.at += after * bits::MINUTE;
    record.made.by = by.clone();
    let tracker::Content::Event(event) = &mut record.content else { panic!("it is an event") };
    event.who = by;
    change(event);
    record
}

/// Only the Worker of the task says that it is held back, and not after something that ended that. What it asked before
/// stays in sight.
#[test]
fn only_the_worker_itself_brings_up_the_card_and_only_for_its_own_task() {
    use tracker::{Asks, Author, Content, Happened, TaskState, Update as Tracked};
    const THREAD: &str = "ses_player_guide";
    let agent = |session: &str| Author::Agent(session.into());
    let go_on = |event: &mut tracker::Event| event.asks = Some(Asks::GoOn);
    let look = |stage: Window| {
        let mut drawn = drawn_in(stage, (1300.0, 3000.0));
        settle(&mut drawn);
        let card = drawn.find("start-task_next_0").is_some();
        (card, words(&mut drawn))
    };
    let hears = |stage: &mut Window, record| stage.hear_tracker(Tracked::Record(Box::new(record)));

    // The Coordinator writes it about a Worker that asked something.
    for place in [Place::Session(THREAD.into()), Place::Home] {
        let mut stage = crate::scenes::answer(Look::dark());
        let not_theirs = about_held(1, agent(LIGHTHOUSE_COORDINATOR), |event| {
            go_on(event);
            event.why = Some("Not what it asked.".into());
        });
        hears(&mut stage, not_theirs);
        stage.place = place;
        let (card, said) = look(stage);
        assert!(!card && said.contains(sample::QUESTION), "{said}");
        assert!(!said.contains("Not what it asked."), "{said}");
    }

    // These don't end that it is held back.
    let elsewhere = |event: &mut tracker::Event| event.task = Some("task_next_1".into());
    let started = |event: &mut tracker::Event| event.what = Happened::Started;
    for (what, record) in [
        ("an agent's start", about_held(1, agent(THREAD), started)),
        ("a question of another task", about_held(1, agent(THREAD), elsewhere)),
        ("the user's start of another task", about_held(1, Author::User, |event| (started(event), elsewhere(event)).0)),
    ] {
        let mut stage = crate::scenes::held(Look::dark());
        hears(&mut stage, record);
        assert!(look(stage).0, "{what}");
    }
    // Nor does it begin there.
    let mut stage = crate::scenes::answer(Look::dark());
    hears(&mut stage, about_held(1, agent(THREAD), |event| (go_on(event), elsewhere(event)).0));
    assert!(!look(stage).0);

    // While it works nothing is to be agreed to.
    let mut stage = crate::scenes::held(Look::dark());
    let mut record = stage.store.records.get("task_next_0").unwrap().clone();
    record.revision += 1;
    let Content::Task(task) = &mut record.content else { panic!("it is a task") };
    task.state = TaskState::Working;
    hears(&mut stage, record);
    let working = stage.store.records.get("task_next_0").unwrap();
    let Content::Task(task) = &working.content else { panic!("it is a task") };
    assert!(!asks::goes_on(&stage, working, task));
    stage.place = Place::Home;
    assert!(!look(stage).0);

    // Its Worker said nothing at all.
    let mut stage = crate::scenes::answer(Look::dark());
    let own = |record: &&tracker::Record| !matches!(&record.content, Content::Event(event) if event.what == Happened::Asked && record.made.by == agent(THREAD));
    let mut records: Vec<_> = stage.store.records.iter().filter(own).cloned().collect();
    records.push(about_held(1, agent(LIGHTHOUSE_COORDINATOR), go_on));
    stage.hear_tracker(Tracked::All(records));
    assert!(!look(stage).0);

    // Nobody can go on in a conversation that was deleted.
    let mut stage = crate::scenes::held(Look::dark());
    let before = waits::all(&stage).len();
    stage.hear(Update::Gone(THREAD.into()));
    stage.place = Place::Home;
    assert_eq!(waits::all(&stage).len(), before - 1);
    assert!(!look(stage).0);
}

/// A question that the user answers in words stands until somebody did, whatever its Worker is held back for after it.
#[test]
fn an_open_question_of_a_worker_is_not_replaced_by_the_card() {
    use tracker::{Asks, Author, Happened, LeadsTo, Update as Tracked};
    const THREAD: &str = "ses_player_guide";
    let agent = |session: &str| Author::Agent(session.into());
    let shows = |between: Option<tracker::Record>| {
        let mut stage = crate::scenes::answer(Look::dark());
        let asked = about_held(1, agent(THREAD), |event| event.asks = Some(Asks::Answer));
        let held = about_held(3, agent(THREAD), |event| {
            event.asks = Some(Asks::GoOn);
            event.why = Some("A change was missed.".into());
        });
        for record in [Some(asked), between, Some(held)].into_iter().flatten() {
            stage.hear_tracker(Tracked::Record(Box::new(record)));
        }
        let mut drawn = drawn_in(stage, (1300.0, 3000.0));
        settle(&mut drawn);
        let card = drawn.find("start-task_next_0").is_some();
        assert_eq!(words(&mut drawn).contains(sample::QUESTION), !card, "one of them is there");
        card
    };
    let event = |by: Author, what: Happened, to: Option<&str>| {
        let leads_to = to.map(|to| LeadsTo::Session(to.into()));
        about_held(2, by, |event| (event.what, event.leads_to) = (what, leads_to))
    };
    let coordinator = || agent(LIGHTHOUSE_COORDINATOR);
    assert!(!shows(None));
    for (record, over) in [
        (event(agent(THREAD), Happened::Answered, None), true),
        (event(agent(THREAD), Happened::Finished, None), true),
        (event(agent(THREAD), Happened::Failed, None), true),
        (event(Author::User, Happened::Started, None), true),
        (event(coordinator(), Happened::Wrote, Some(THREAD)), true),
        (event(Author::User, Happened::Failed, None), true),
        (event(coordinator(), Happened::Started, None), false),
        (event(coordinator(), Happened::Answered, None), false),
        (event(coordinator(), Happened::Finished, None), false),
        (event(coordinator(), Happened::Failed, None), false),
        (event(coordinator(), Happened::Wrote, Some("ses_land")), false),
        (event(agent(THREAD), Happened::Wrote, Some(THREAD)), false),
    ] {
        let said = format!("{record:?}");
        assert_eq!(shows(Some(record)), over, "{said}");
    }
}

/// Nobody may take a card without a word about changes for one of a task that didn't change.
#[test]
fn the_card_says_when_nobody_knows_what_the_user_agreed_to() {
    const SAYS: &str = "This app doesn't know what you agreed to before";
    let mut drawn = drawn_in(crate::scenes::held(Look::dark()), (1300.0, 3000.0));
    settle(&mut drawn);
    assert!(!words(&mut drawn).contains(SAYS));

    // A Coordinator started it, and the user never touched it.
    let mut stage = crate::scenes::answer(Look::dark());
    let held = about_held(1, tracker::Author::Agent("ses_player_guide".into()), |event| {
        event.asks = Some(tracker::Asks::GoOn);
    });
    stage.hear_tracker(tracker::Update::Record(Box::new(held)));
    let mut drawn = drawn_in(stage, (1300.0, 3000.0));
    settle(&mut drawn);
    assert!(words(&mut drawn).contains(SAYS), "{}", words(&mut drawn));

    // However long the goal is, that and the rights are in sight, and the card says that there is more.
    let mut drawn = drawn_in(crate::scenes::held_long(Look::dark()), (640.0, 500.0));
    settle(&mut drawn);
    let said = words(&mut drawn);
    let place = |words: &str| said.find(words).unwrap_or_else(|| panic!("{words}: {said}"));
    // The goal is in the names of the card and its buttons too, which stand before all of it.
    let goal = said.rfind("Choose the lamp for the first room.").unwrap();
    assert!(place("Full access: it runs commands") < goal && place(SAYS) < goal, "{said}");
    place("More below, scroll to read it");
    // On Home as well, where nothing scrolls by itself.
    let mut stage = crate::scenes::held_long(Look::dark());
    stage.place = Place::Home;
    let mut home = drawn_in(stage, (640.0, 3000.0));
    settle(&mut home);
    let there = words(&mut home);
    let there = &there[there.find("Continue anyway?").unwrap()..];
    let after = there.find(SAYS).unwrap_or_else(|| panic!("{there}"));
    assert!(there.find("Full access: it runs commands").unwrap() < after, "{there}");
    assert!(there[after..].contains("Choose the lamp for the first room."), "the goal stands below: {there}");
    let [_, _, _, high] = drawn.presented(&gives_key(&drawn.state)).unwrap().0;
    assert!(high > 100.0, "{high}");
}

/// The server doesn't list old and archived conversations, and says nothing about one that was deleted while no window was
/// open. So the window asks, once.
#[test]
fn a_conversation_that_nobody_listed_is_asked_for() {
    let ask = |drawn: &Runtime<Window>| {
        let asked = |done: &&Done| matches!(done, Done::Sent(Command::LookUp { session }) if session == "ses_unheard");
        drawn.state.done.iter().filter(asked).count()
    };
    let waits = |task: &mut tracker::Task| {
        (task.state, task.session) = (tracker::TaskState::NeedsUser, Some("ses_unheard".into()));
    };
    let mut drawn = drawn_in(waiting_task(waits, vec![]), (1300.0, 3000.0));
    settle(&mut drawn);
    assert_eq!(ask(&drawn), 0, "it may still come");
    let hears = |drawn: &mut Runtime<Window>, update: Update| {
        drawn.update(|s, tx| {
            s.hear(update.clone());
            hear(s, &update, tx);
        });
        settle(drawn);
    };
    hears(&mut drawn, Update::AllSessions);
    settle(&mut drawn);
    assert_eq!((ask(&drawn), waits::tasks(&drawn.state).len()), (1, 1), "until then it is listed");
    // Not every answer comes.
    hears(&mut drawn, Update::Offline("It stopped.".into()));
    hears(&mut drawn, Update::Connected);
    hears(&mut drawn, Update::AllSessions);
    assert_eq!(ask(&drawn), 2);
    hears(&mut drawn, Update::Gone("ses_unheard".into()));
    assert_eq!((ask(&drawn), waits::tasks(&drawn.state).len()), (2, 0));
}

/// A click that was meant for what stood there before must not count.
#[test]
fn a_question_and_a_task_are_there_for_a_moment_before_a_click_counts() {
    let note = crate::scenes::question();
    let second = Note { key: "second".into(), ..note.clone() };
    let mut drawn = drawn_in(waiting_task(|_| {}, vec![]), (1300.0, 3000.0));
    settle(&mut drawn);
    drawn.update(|s, _| [note.clone(), second.clone()].into_iter().for_each(|note| show_note(s, note)));
    drawn.frame(1.0 / 60.0);
    let (first_stop, second_stop) = (format!("home-stop-{}", note.key), "home-stop-second");
    click(&mut drawn, &first_stop);
    click(&mut drawn, "start-task_next_0");
    assert!(chosen_in_notes(&mut drawn.state).is_empty() && drawn.state.done.is_empty(), "nobody has read it yet");
    settle(&mut drawn);
    click(&mut drawn, &first_stop);
    assert_eq!(chosen_in_notes(&mut drawn.state).len(), 1);
    // The first goes, and the second moves up under the pointer.
    drawn.update(|s, _| take_back_note(s, &note.key));
    drawn.frame(1.0 / 60.0);
    click(&mut drawn, second_stop);
    assert!(chosen_in_notes(&mut drawn.state).is_empty());
    settle(&mut drawn);
    click(&mut drawn, second_stop);
    assert_eq!(chosen_in_notes(&mut drawn.state).len(), 1);
}

/// An agent may change what a task gives while the user moves to its button.
#[test]
fn a_click_does_not_count_right_after_a_task_changed_or_a_request_came() {
    let task = |s: &Window| s.store.records.get("task_next_0").unwrap().clone();
    let changes: [fn(&mut Window, tracker::Record); 2] = [
        |s, task| {
            let task = tracker::Record { revision: task.revision + 1, ..task };
            s.hear_tracker(tracker::Update::Record(Box::new(task)));
        },
        |s, _| {
            let request = types::Request { id: "per_new".into(), ..s.store.requests()[0].clone() };
            s.hear(Update::Asked(request));
        },
    ];
    for change in changes {
        let mut drawn = drawn_in(waiting_task(|_| {}, vec![]), (1300.0, 3000.0));
        settle(&mut drawn);
        drawn.update(|s, _| change(s, task(s)));
        drawn.frame(1.0 / 60.0);
        click(&mut drawn, "start-task_next_0");
        assert!(drawn.state.done.is_empty(), "nobody has read it yet");
        settle(&mut drawn);
        click(&mut drawn, "start-task_next_0");
        assert!(matches!(&drawn.state.done[..], [Done::Saved(_), Done::Saved(_)]));
    }
}

#[test]
fn nothing_is_started_while_the_server_is_away_or_before_it_says_what_it_can() {
    let mut drawn = list_in(List::Tasks, all_open(crate::scenes::work(Look::dark())), (1300.0, 3000.0));
    settle(&mut drawn);
    let mut refused = |update: Update, words: &str| {
        drawn.update(|s, tx| {
            s.hear(update.clone());
            hear(s, &update, tx);
        });
        settle(&mut drawn);
        for (list, button) in [(List::Tasks, "start-task_next_2"), (List::Reports, "update-/work/lighthouse")] {
            drawn.update(|s, tx| shelf::open(s, list, tx));
            settle(&mut drawn);
            drawn.state.done.clear();
            click(&mut drawn, button);
            let said = drawn.state.done.iter().any(|done| matches!(done, Done::Said(why) if why.contains(words)));
            assert!(said && drawn.state.done.len() == 1, "{button}: {:?}", drawn.state.done);
        }
        assert!(wanted_reports(&mut drawn.state).is_empty());
    };
    refused(Update::Offline("gone".into()), "can't be reached");
    refused(Update::Connected, "still finding out");
    let catalog = Ok(types::Catalog::default());
    refused(Update::Catalog { directory: folder("Lighthouse"), catalog }, "a part of it is missing");
}

/// Such as when the server went away just after the click.
#[test]
fn a_task_that_nobody_took_can_be_started_again() {
    let mut stage = waiting_task(|task| task.state = tracker::TaskState::Working, vec![]);
    let started = stage.store.records.get("task_next_0").unwrap().changed.at;
    stage.now = started + bits::MINUTE - 1;
    let mut drawn = list_in(List::Tasks, all_open(stage), (1300.0, 3000.0));
    settle(&mut drawn);
    assert!(drawn.find("start-task_next_0").is_none() && words(&mut drawn).contains("starting…"));
    // Nobody touches the window, so it has to say itself that there is something new to draw.
    drawn.update(|s, tx| {
        s.now += 1;
        assert!(poll(s, tx) && !poll(s, tx), "once");
    });
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("not started"));
    click(&mut drawn, "start-task_next_0");
    assert!(matches!(&drawn.state.done[..], [Done::Saved(_), Done::Saved(_)]));
}

#[test]
fn a_report_that_came_while_the_tracker_was_away_ends_the_wait() {
    let mut drawn = list_in(List::Reports, crate::scenes::work(Look::dark()), (1300.0, 3000.0));
    settle(&mut drawn);
    click(&mut drawn, "update-/work/lighthouse");
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("Asked for a report"));
    let mut all: Vec<tracker::Record> = drawn.state.store.records.iter().cloned().collect();
    let known = all.iter().find(|record| record.id == "report_0").unwrap().clone();
    let mut hears = |all: Vec<tracker::Record>| {
        let update = tracker::Update::All(all);
        drawn.update(|s, tx| {
            s.hear_tracker(update.clone());
            hear_tracker(s, &update, tx);
        });
        settle(&mut drawn);
        words(&mut drawn).contains("Asked for a report")
    };
    assert!(hears(all.clone()), "the old one is no answer");
    let made = tracker::Mark { at: known.made.at + bits::DAY, ..known.made.clone() };
    all.push(tracker::Record { id: "report_new".into(), made, ..known });
    assert!(!hears(all));
}

/// The words of a server can be long.
#[test]
fn the_button_for_a_report_stays_in_the_window_beside_a_long_reason() {
    let mut drawn = list_in(List::Reports, crate::scenes::work(Look::dark()), (1000.0, 3000.0));
    settle(&mut drawn);
    click(&mut drawn, "update-/work/lighthouse");
    report_asked(&mut drawn.state, "/work/lighthouse", "msg_asks".into());
    let why = types::Refusal::Failed("POST /api/session/".to_owned() + &"x".repeat(600));
    let update = Update::NotSent {
        session: LIGHTHOUSE_COORDINATOR.into(),
        message: "msg_asks".into(),
        text: String::new(),
        files: Vec::new(),
        why,
    };
    drawn.update(|s, tx| hear(s, &update, tx));
    settle(&mut drawn);
    let (x, _) = drawn.find("update-/work/lighthouse").expect("it can be asked again");
    assert!(x < 960.0, "{x}");
}

#[test]
fn questions_go_with_whoever_asked_them() {
    let mut stage = start(Look::dark());
    let note = crate::scenes::question();
    show_note(&mut stage, note.clone());
    show_note(&mut stage, Note { key: "news".into(), choices: Vec::new(), ..note });
    questions_gone(&mut stage);
    assert_eq!(
        (notes::questions(&stage), notes::on_screen(&stage).map(|shown| &*shown.note.key).collect::<Vec<_>>()),
        (0, vec!["news"])
    );
}

/// Nobody could keep a report of a project that the tracker doesn't know.
#[test]
fn a_project_that_the_tracker_does_not_know_is_not_asked_for_a_report() {
    let mut stage = crate::scenes::work(Look::dark());
    let is_harbor = |record: &tracker::Record| matches!(&record.content, tracker::Content::Project(project) if project.directory == folder("Harbor"));
    let records = sample::night().into_iter().filter(|record| !is_harbor(record));
    stage.hear_tracker(tracker::Update::All(records.collect()));
    let drawn = list_in(List::Reports, stage, (1300.0, 3000.0));
    assert!(drawn.find("update-/work/lighthouse").is_some() && drawn.find("update-/work/harbor").is_none());
}

#[test]
fn a_report_is_asked_for_and_waited_for() {
    let stage = crate::scenes::work(Look::dark());
    let home = folder("Harbor");
    let key = format!("update-{home}");
    let mut drawn = list_in(List::Reports, stage, (1300.0, 3000.0));
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("No report yet"));
    assert!(drawn.find("update-/work/lighthouse").is_some() && drawn.find("update-/work/garden").is_none());
    let ask = |drawn: &mut Runtime<Window>| {
        click(drawn, &key);
        settle(drawn);
        assert_eq!(wanted_reports(&mut drawn.state), [Wanted { home: home.clone(), session: "ses_harbor".into() }]);
        assert!(drawn.find(&key).is_none() && words(drawn).contains("Asked for a report"));
        report_asked(&mut drawn.state, &home, "msg_asks".into());
    };
    ask(&mut drawn);
    // It didn't get there.
    let why = types::Refusal::Failed("The server is busy.".into());
    let (session, message, text) = ("ses_harbor".to_owned(), "msg_asks".to_owned(), String::new());
    let lost = Update::NotSent { session, message, text, files: Vec::new(), why };
    assert!(is_ours(&drawn.state, &lost));
    drawn.update(|s, tx| hear(s, &lost, tx));
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("It couldn't be asked: The server is busy."));
    ask(&mut drawn);
    // Nobody answers.
    drawn.update(|s, _| s.now += 11 * bits::MINUTE);
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("No report came."));
    ask(&mut drawn);
    // An older one that arrives late isn't the answer, and the new one is.
    let report = |s: &Window, id: &str, ago: types::Time| {
        let empty = || String::new();
        let (project, now) = ("project_harbor".to_owned(), format!("The ropes, {id}."));
        let report = tracker::Report { project, now, waits: empty(), next: empty() };
        let made = tracker::sample(id, tracker::Author::User, s.now - ago, tracker::Content::Report(report));
        tracker::Update::Record(Box::new(made))
    };
    for (id, ago, waits) in [("report_old", bits::MINUTE, true), ("report_new", 0, false)] {
        let told = report(&drawn.state, id, ago);
        drawn.update(|s, tx| {
            s.hear_tracker(told.clone());
            hear_tracker(s, &told, tx);
        });
        settle(&mut drawn);
        assert_eq!(words(&mut drawn).contains("Asked for a report"), waits, "{id}");
    }
    assert!(words(&mut drawn).contains("The ropes, report_new.") && drawn.find(&key).is_some());
}

/// Any agent can write a duel, and name any task in it.
#[test]
fn an_agents_duel_hides_no_task_of_the_user_and_the_users_own_counts_what_waits() {
    let with = |by: tracker::Author, session: Option<&str>| {
        let duel = tracker::Duel {
            project: "project_1".into(),
            task: "task_none".into(),
            attempts: vec!["task_next_0".into()],
            kind_of_work: "tests".into(),
            choice: None,
        };
        let duel = tracker::sample("duel_1", by, 1, tracker::Content::Duel(duel));
        let change = |task: &mut tracker::Task| {
            (task.state, task.session) = (tracker::TaskState::NeedsUser, session.map(str::to_owned));
        };
        let mut stage = waiting_task(change, vec![duel]);
        let asked: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
        asked.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
        stage.hear(Update::Waits(types::Waits::Known));
        let mut drawn = drawn_in(stage, (1300.0, 3000.0));
        settle(&mut drawn);
        (says(&drawn, "Home").concat(), drawn.find("start-task_next_0").is_some())
    };
    let one = "Home: 1 needs you".to_owned();
    assert_eq!(with(tracker::Author::Agent("ses_any".into()), None), (one.clone(), true), "it is still there to start");
    // What an attempt needs is said under "Duels", and counts all the same.
    assert_eq!(with(tracker::Author::User, Some("ses_duel_1")), (one, false));
}

/// Under "Tasks", a failed one would stand there with its model, and starting or stopping it goes past the duel.
#[test]
fn an_attempt_has_no_row_no_stop_and_no_new_start_among_the_tasks() {
    use tracker::{TaskState, Verdict};
    let with = |by: tracker::Author, choice: Option<Verdict>, state: TaskState| {
        let duel = tracker::Duel {
            project: "project_1".into(),
            task: "task_none".into(),
            attempts: vec!["task_next_0".into()],
            kind_of_work: "tests".into(),
            choice,
        };
        let duel = tracker::sample("duel_1", by, 1, tracker::Content::Duel(duel));
        let change = |task: &mut tracker::Task| (task.state, task.session) = (state, Some("ses_duel_1".to_owned()));
        let stage = || waiting_task(change, vec![duel.clone()]);
        let mut both = [drawn_in(stage(), (1300.0, 3000.0)), list_in(List::Tasks, stage(), (1300.0, 3000.0))];
        both.iter_mut().for_each(settle);
        // One that needs the user stands on Home itself, and has the menu there.
        ["task", "stop", "start", "more"]
            .map(|what| both.iter().any(|drawn| drawn.find(&format!("{what}-task_next_0")).is_some()))
    };
    let user = || tracker::Author::User;
    for state in [TaskState::Working, TaskState::NeedsUser, TaskState::Failed] {
        let bare = with(tracker::Author::Agent("ses_any".into()), None, state);
        assert!(bare.contains(&true), "an agent's duel hides nothing of the user's: {state:?} {bare:?}");
        assert_eq!(with(user(), None, state), [false; 4], "{state:?}");
        assert_eq!(with(user(), Some(Verdict::Tie), state), [false; 4], "it lost: {state:?}");
        let winner = Some(Verdict::Winner("task_next_0".into()));
        assert_eq!(with(user(), winner, state), bare, "the winner is a task like any other: {state:?}");
    }
}

/// Nobody ever starts what was given to several, so under "Tasks" it would stand as "nobody started it".
#[test]
fn what_was_given_to_a_duel_stands_only_under_duels() {
    use tracker::TaskState;
    let rows = |by: tracker::Author, state: TaskState, choice: Option<tracker::Verdict>| {
        let duel = tracker::Duel {
            project: "project_1".into(),
            task: "task_next_0".into(),
            attempts: vec!["task_a".into(), "task_b".into()],
            kind_of_work: "tests".into(),
            choice,
        };
        let duel = tracker::sample("duel_1", by, 1, tracker::Content::Duel(duel));
        let change = |task: &mut tracker::Task| (task.state, task.session) = (state, None);
        let stage = || waiting_task(change, vec![duel.clone()]);
        let mut both = [drawn_in(stage(), (1300.0, 3000.0)), list_in(List::Tasks, stage(), (1300.0, 3000.0))];
        both.iter_mut().for_each(settle);
        both.iter().any(|drawn| ["task-task_next_0", "start-task_next_0"].iter().any(|key| drawn.find(key).is_some()))
    };
    for state in [TaskState::Working, TaskState::NeedsUser, TaskState::Failed] {
        for choice in [None, Some(tracker::Verdict::None)] {
            assert!(!rows(tracker::Author::User, state, choice), "{state:?}");
        }
        assert!(
            rows(tracker::Author::Agent("ses_any".into()), state, None),
            "an agent's duel hides nothing: {state:?}"
        );
    }
}

/// The user's duel, in which `task_next_0` is attempt B, and the program's word whose it was.
fn told_duel(stage: &mut Window, by: tracker::Author, choice: Option<tracker::Verdict>, says: tracker::Author) {
    use tracker::{Content, Duel, Event, Happened};
    let duel = Duel {
        project: "project_1".into(),
        task: "task_given".into(),
        attempts: vec!["task_other".into(), "task_next_0".into()],
        kind_of_work: "tests".into(),
        choice,
    };
    let told = Event {
        project: "project_1".into(),
        task: Some("task_next_0".into()),
        who: tracker::Author::Agent("ses_land".into()),
        what: Happened::Decided,
        text: "Attempt B was pond/heron-2/high".into(),
        why: None,
        asks: None,
        leads_to: None,
        at: 1,
    };
    let records = [
        tracker::sample("duel_1", by, 1, Content::Duel(duel)),
        tracker::sample("event_whose", says, 2, Content::Event(told)),
    ];
    for record in records {
        let update = tracker::Update::Record(Box::new(record));
        stage.hear_tracker(update.clone());
        hear_tracker(stage, &update, &mut Tx::default());
    }
}

/// Any agent can suggest one, and its task is then still a task like any other.
#[test]
fn only_a_duel_of_the_user_is_one_entry_of_what_happened() {
    let entry = |by: tracker::Author| {
        let mut stage = waiting_task(|task| task.state = tracker::TaskState::Next, vec![]);
        let mut record = stage.store.records.get("task_next_0").unwrap().clone();
        (record.made.by, record.revision) = (by.clone(), record.revision + 1);
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
        told_duel(&mut stage, by.clone(), None, by);
        let now = stage.now;
        let mut event = stage.store.records.get("event_whose").unwrap().clone();
        let tracker::Content::Event(what) = &mut event.content else { panic!("it is an event") };
        (what.at, event.revision) = (now, event.revision + 1);
        stage.hear_tracker(tracker::Update::Record(Box::new(event)));
        let mut drawn = list_in(List::Happened, stage, (1300.0, 5000.0));
        settle(&mut drawn);
        // Also what stands under "Needs you", as one that an agent suggests does.
        click(&mut drawn, "narrow");
        settle(&mut drawn);
        ["entry-duel_1", "entry-task_next_0"].map(|key| drawn.find(key).is_some())
    };
    assert_eq!(entry(tracker::Author::User), [true, false]);
    assert_eq!(entry(tracker::Author::Agent("ses_any".into())), [false, true]);
}

/// What the task says about changes that somebody else made to it.
fn said_of(stage: &Window) -> String {
    let record = stage.store.records.get("task_next_0").unwrap();
    let tracker::Content::Task(task) = &record.content else { panic!("it is a task") };
    asks::changed_since(stage, record, task).unwrap_or_default()
}

fn is_model(id: &str) -> impl Fn(&mut tracker::Task) {
    let model = types::ModelChoice { provider: "pond".into(), id: id.into(), effort: Some("high".into()) };
    move |task| task.model = Some(model.clone())
}

/// The user chose the winner without knowing its model, and the program for tasks writes that into the task afterwards.
#[test]
fn the_model_that_a_duel_tells_is_no_change_and_any_other_is() {
    use tracker::{Author, TaskState, Verdict};
    let program = || Author::Agent("tasks".into());
    let agent = || Author::Agent("ses_land".into());
    let won = || Some(Verdict::Winner("task_next_0".into()));
    // Who says whose it was, what was chosen, what the user agreed to since, what the task names then, and whether that is
    // somebody's change.
    let cases = [
        ("the duel says it", program(), won(), None, "heron-2", false),
        ("an agent says it", agent(), won(), None, "heron-2", true),
        ("the task names another one", program(), won(), None, "reed-4", true),
        ("nobody has chosen", program(), None, None, "heron-2", true),
        ("the user agreed to another one since", program(), won(), Some("reed-4"), "heron-2", true),
    ];
    for (what, says, choice, agreed, names, changed) in cases {
        let mut stage = waiting_task(|_| {}, vec![]);
        tells(&mut stage, Author::User, &|task| {
            (task.state, task.session, task.model) = (TaskState::Working, Some("ses_stairs".into()), None);
        });
        told_duel(&mut stage, Author::User, choice, says);
        if let Some(agreed) = agreed {
            tells(&mut stage, Author::User, &|task| task.state = TaskState::Failed);
            tells(&mut stage, Author::User, &|task| {
                is_model(agreed)(task);
                task.state = TaskState::Working;
            });
        }
        tells(&mut stage, agent(), &is_model(names));
        let said = said_of(&stage);
        assert_eq!(said.contains("Model: pond/"), changed, "{what}: {said}");
        // What else somebody changes is said all the same.
        tells(&mut stage, agent(), &|task| task.check = "Push it.".into());
        assert!(said_of(&stage).contains("Done when: Push it"), "{what}");
    }
}

/// The program for tasks gives an attempt the usual check when the user left it open in the dialog.
#[test]
fn the_usual_check_of_an_attempt_is_no_change_and_any_other_is() {
    use tracker::{Author, TaskState};
    let agent = || Author::Agent("ses_land".into());
    let longer = format!("{} Then push to main.", asks::USUAL_CHECK);
    // Whose duel it is, what the user wrote, what stands there then, and whether that is somebody's change.
    let cases = [
        ("the usual one", Author::User, "", asks::USUAL_CHECK, false),
        ("another one", Author::User, "", "Push it.", true),
        ("the usual one and more", Author::User, "", &longer, true),
        ("in place of the user's", Author::User, "The lamp is lit.", asks::USUAL_CHECK, true),
        ("in the duel of an agent", agent(), "", asks::USUAL_CHECK, true),
    ];
    for (what, by, wrote, check, changed) in cases {
        let mut stage = waiting_task(|_| {}, vec![]);
        tells(&mut stage, Author::User, &|task| {
            (task.state, task.session) = (TaskState::Working, Some("ses_stairs".into()));
            task.check = wrote.into();
        });
        told_duel(&mut stage, by, None, Author::Agent("tasks".into()));
        tells(&mut stage, agent(), &|task| task.check = check.into());
        let said = said_of(&stage);
        assert_eq!(said.contains("Done when: "), changed, "{what}: {said}");
    }
}

/// The strip and the phone say the same.
#[test]
fn how_much_waits_is_said_as_a_least_while_nobody_knows_all_of_it() {
    let says = |waits: usize, knows: types::Waits| {
        let mut stage: Window = host::Stage::new(State::default(), Look::dark(), &[], Place::Home);
        stage.store.arrange(&["/work/lamp".into()]);
        stage.store.waits = knows;
        crate::hear_tracker(&mut stage, &tracker::Update::All(Vec::new()), &mut Tx::default());
        stage.drafts = (0..waits)
            .map(|nth| types::Draft {
                session: format!("ses_{nth}"),
                directory: "/work/lamp".into(),
                words: Some("Red".into()),
                unsent: false,
                was_in: Some(types::Deleted::default()),
                replaces: true,
                afresh: false,
            })
            .collect();
        assert_eq!((crate::waiting(&stage), crate::waiting_unsure(&stage)), (waits, knows != types::Waits::Known));
        crate::waiting_words(&stage)
    };
    use types::Waits::{Known, Unknown, Unsure};
    assert_eq!([says(0, Known), says(1, Known)], [None, Some("1 needs you".into())]);
    assert_eq!(says(2, Known).unwrap(), "2 need you");
    for knows in [Unknown, Unsure] {
        assert_eq!(says(0, knows).unwrap(), "something may need you");
        assert_eq!([says(1, knows).unwrap(), says(2, knows).unwrap()], ["1 or more need you", "2 or more need you"]);
    }
}

#[test]
fn a_question_that_is_asked_on_home_only_lies_over_nothing_and_can_be_answered() {
    let mut stage = start(Look::dark());
    let before = crate::waiting(&stage);
    let note = crate::scenes::question();
    crate::ask_on_home(&mut stage, note.clone());
    crate::ask_on_home(&mut stage, note.clone());
    assert_eq!((notes::on_screen(&stage).count(), crate::waiting(&stage)), (0, before + 1));
    let mut drawn = drawn_in(stage, (1300.0, 3000.0));
    settle(&mut drawn);
    let answer = &note.choices[0];
    click(&mut drawn, &format!("home-{}-{}", answer.id, note.key));
    let chosen = crate::chosen_in_notes(&mut drawn.state);
    assert_eq!((&*chosen[0].key, &*chosen[0].choice, chosen.len()), (&*note.key, &*answer.id, 1));
}

// Renaming

const GUIDE: &str = "ses_player_guide";

fn has_keyboard(drawn: &Runtime<Window>) -> Option<String> {
    let on = drawn.elements().into_iter().find(|element| element.focused && !element.exiting)?;
    on.path.rsplit('/').next().map(str::to_owned)
}

fn types(drawn: &mut Runtime<Window>, words: &str) {
    for letter in words.chars() {
        press(drawn, Key::Text(letter.to_string()), Mods::NONE);
        drawn.frame(1.0 / 60.0);
    }
}

fn double_click(drawn: &mut Runtime<Window>, key: &str) {
    click(drawn, key);
    drawn.frame(1.0 / 60.0);
    click(drawn, key);
    settle(drawn);
}

fn renames(s: &Window) -> Vec<(String, String)> {
    let renamed = s.done.iter().filter_map(|done| match done {
        Done::Sent(Command::Rename { session, title }) => Some((session.clone(), title.clone())),
        _ => None,
    });
    renamed.collect()
}

fn hears(drawn: &mut Runtime<Window>, update: Update) {
    drawn.update(|s, tx| {
        s.hear(update.clone());
        crate::hear(s, &update, tx);
    });
    settle(drawn);
}

fn titled(s: &Window, session: &str, title: &str) -> Update {
    let info = s.store.session(session).unwrap().clone();
    Update::Session(Box::new(types::Session { title: title.into(), ..info }))
}

#[test]
fn a_double_click_on_a_channel_writes_its_name_in_place() {
    let field = format!("rename-{GUIDE}");
    let row = format!("channel-{GUIDE}");
    let begin = || {
        let mut drawn = drawn(with_done(Look::dark()));
        settle(&mut drawn);
        drawn.state.done.clear();
        double_click(&mut drawn, &row);
        assert_eq!(drawn.state.place, Place::Session(GUIDE.into()), "the first click opens it");
        assert_eq!(has_keyboard(&drawn).as_ref(), Some(&field));
        drawn
    };
    let told = |written: &str, ends: Option<Key>| {
        let mut drawn = begin();
        // All of it is selected, so the first letter takes its place.
        types(&mut drawn, written);
        match ends {
            Some(key) => press(&mut drawn, key, Mods::NONE),
            None => click(&mut drawn, "channel-ses_land"),
        }
        settle(&mut drawn);
        assert!(drawn.find(&field).is_none(), "{written}");
        (renames(&drawn.state).pop().map(|(session, title)| (session == GUIDE).then_some(title).unwrap()), drawn)
    };
    for ends in [Some(Key::Enter), None] {
        let (sent, mut drawn) = told("New guide", ends.clone());
        assert_eq!(sent.as_deref(), Some("New guide"));
        assert_eq!(renames(&drawn.state).len(), 1, "once: {ends:?}");
        assert!(words(&mut drawn).contains("New guide"), "it shows before the server answers");
    }
    assert_eq!(told("New guide", Some(Key::Escape)).0, None);
    assert_eq!(told("", Some(Key::Enter)).0, None, "nothing was changed");
    assert_eq!(told(" ", Some(Key::Enter)).0, None);
    assert_eq!(told("#", Some(Key::Enter)).0, None);
    assert_eq!(told("player-guide", Some(Key::Enter)).0, None, "that is its name");
    assert_eq!(told(" # The  new guide ", Some(Key::Enter)).0.as_deref(), Some("The new guide"));
    assert_eq!(told("Issue #7", Some(Key::Enter)).0.as_deref(), Some("Issue #7"));
}

#[test]
fn nothing_that_happens_meanwhile_ends_the_renaming_but_the_end_of_its_conversation() {
    let field = format!("rename-{GUIDE}");
    let mut drawn = drawn(with_done(Look::dark()));
    settle(&mut drawn);
    // It is folded, too, and the row stays.
    double_click(&mut drawn, &format!("channel-{GUIDE}"));
    types(&mut drawn, "Lam");
    let update = titled(&drawn.state, GUIDE, "From elsewhere");
    hears(&mut drawn, update);
    hears(&mut drawn, Update::Works { session: GUIDE.into(), works: true });
    hears(&mut drawn, Update::Works { session: GUIDE.into(), works: false });
    drawn.update(|s, tx| s.go(Place::Session("ses_land".into()), tx));
    settle(&mut drawn);
    channels::put(&mut drawn.state, GUIDE, true, &mut Tx::default());
    settle(&mut drawn);
    assert_eq!(has_keyboard(&drawn).as_ref(), Some(&field), "it is archived, and that section is folded");
    types(&mut drawn, "p");
    drawn.state.done.clear();
    press(&mut drawn, Key::Enter, Mods::NONE);
    settle(&mut drawn);
    assert_eq!(renames(&drawn.state), [(GUIDE.to_owned(), "Lamp".to_owned())]);

    double_click(&mut drawn, "channel-ses_land");
    types(&mut drawn, "Sea");
    drawn.state.done.clear();
    hears(&mut drawn, Update::Gone("ses_land".into()));
    assert!(drawn.find("rename-ses_land").is_none() && renames(&drawn.state).is_empty());
}

/// What is written next would go into a message.
#[test]
fn the_channels_stay_where_they_are_while_a_name_is_written_in_them() {
    let field = format!("rename-{GUIDE}");
    let mut drawn = drawn(with_done(Look::dark()));
    settle(&mut drawn);
    double_click(&mut drawn, &format!("channel-{GUIDE}"));
    types(&mut drawn, "La");
    for width in [1100.0, 700.0] {
        drawn.set_viewport((width, 700.0), 1.0);
        settle(&mut drawn);
        assert_eq!(has_keyboard(&drawn).as_ref(), Some(&field), "at {width}");
    }
    types(&mut drawn, "mp");
    drawn.state.done.clear();
    press(&mut drawn, Key::Enter, Mods::NONE);
    settle(&mut drawn);
    assert_eq!(renames(&drawn.state), [(GUIDE.to_owned(), "Lamp".to_owned())]);
    assert!(drawn.find("channels").is_none() && drawn.find("show-channels").is_some(), "they fold after it");

    // The other way around: they lie over the chat, and the window gets room for them.
    click(&mut drawn, "show-channels");
    settle(&mut drawn);
    drawn.update(|s, tx| crate::rename::begin(s, GUIDE, crate::rename::At::Channels, None, tx));
    settle(&mut drawn);
    assert_eq!(has_keyboard(&drawn).as_ref(), Some(&field));
    drawn.set_viewport((1500.0, 900.0), 1.0);
    settle(&mut drawn);
    assert_eq!(has_keyboard(&drawn).as_ref(), Some(&field), "in a window that got wider");
}

/// Whoever hides them means it, and what was written so far is the name.
#[test]
fn the_channels_can_be_hidden_while_a_name_is_written_in_them() {
    let mut drawn = drawn(with_done(Look::dark()));
    settle(&mut drawn);
    double_click(&mut drawn, &format!("channel-{GUIDE}"));
    types(&mut drawn, "Harbor");
    drawn.state.done.clear();
    drawn.update(|s, _| crate::toggle_channels(s));
    settle(&mut drawn);
    assert_eq!(renames(&drawn.state), [(GUIDE.to_owned(), "Harbor".to_owned())]);
    assert!(drawn.find("channels").is_none());
}

#[test]
fn a_name_that_the_server_refuses_stays_in_its_field_and_a_newer_one_wins() {
    let mut drawn = drawn(with_done(Look::dark()));
    settle(&mut drawn);
    let rename = |drawn: &mut Runtime<Window>| {
        double_click(drawn, &format!("channel-{GUIDE}"));
        types(drawn, "Lamp");
        press(drawn, Key::Enter, Mods::NONE);
        settle(drawn);
        assert_eq!(says(drawn, "Lamp").len(), 1);
    };
    rename(&mut drawn);
    // What was on its way when the server heard of it.
    let old = titled(&drawn.state, GUIDE, "player-guide");
    hears(&mut drawn, old);
    assert_eq!(says(&drawn, "Lamp").len(), 1);
    let sent = drawn.state.done.iter().rposition(|done| matches!(done, Done::Sent(Command::Rename { .. }))).unwrap();
    let ticket = types::Ticket(sent as u64 + 1);
    hears(&mut drawn, Update::Refused { ticket, why: types::Refusal::Failed("No.".into()) });
    settle(&mut drawn);
    assert!(!crate::shows_itself(&drawn.state, &Update::Refused { ticket, why: types::Refusal::Failed("No.".into()) }));
    // What was written is still in the field, which leaves the keyboard where it is.
    let field = format!("rename-{GUIDE}");
    let written = |drawn: &Runtime<Window>| {
        let mut all = drawn.elements().into_iter();
        all.any(|element| element.path.contains(&field) && element.text.as_deref() == Some("Lamp"))
    };
    assert!(written(&drawn) && has_keyboard(&drawn).as_ref() != Some(&field));
    assert_eq!(says(&drawn, "player-guide").len(), 0, "the field has its place");
    click(&mut drawn, &field);
    press(&mut drawn, Key::Escape, Mods::NONE);
    settle(&mut drawn);
    assert!(!written(&drawn) && says(&drawn, "player-guide").len() == 1);

    rename(&mut drawn);
    let newer = titled(&drawn.state, GUIDE, "Lantern");
    hears(&mut drawn, newer);
    assert!(says(&drawn, "Lamp").is_empty() && says(&drawn, "Lantern").len() == 1, "somebody else came after");
}

#[test]
fn the_menu_and_f2_rename_whatever_the_agent_does() {
    let row = format!("channel-{GUIDE}");
    for state in ["rests", "works", "waits"] {
        let begin = || {
            let mut stage = with_done(Look::dark());
            stage.hear(Update::Works { session: GUIDE.into(), works: state == "works" });
            if state == "waits" {
                let request =
                    types::Request { id: "per_1".into(), session: Some(GUIDE.into()), ..types::recordings::approval() };
                stage.hear(Update::Asked(request));
            }
            let mut drawn = drawn(stage);
            settle(&mut drawn);
            drawn.state.done.clear();
            drawn
        };
        let mut with_menu = begin();
        let (x, y) = with_menu.find(&row).unwrap();
        with_menu.secondary_down(x, y);
        with_menu.secondary_up(x, y);
        settle(&mut with_menu);
        let [rename, put] = ["menu-rename", "menu-put"].map(|key| with_menu.find(key).map(|(_, y)| y));
        assert_eq!(put.is_some(), state == "rests", "{state}");
        assert!(put.is_none_or(|put| rename.unwrap() < put), "the first one");
        click(&mut with_menu, "menu-rename");

        let mut with_key = begin();
        with_key.update({
            let row = row.clone();
            move |_, tx| tx.focus(row, true)
        });
        settle(&mut with_key);
        press(&mut with_key, Key::Function(2), Mods::NONE);
        for mut drawn in [with_menu, with_key] {
            settle(&mut drawn);
            assert_eq!(has_keyboard(&drawn), Some(format!("rename-{GUIDE}")), "{state}");
            types(&mut drawn, "Lamp");
            press(&mut drawn, Key::Enter, Mods::NONE);
            settle(&mut drawn);
            assert_eq!(renames(&drawn.state), [(GUIDE.to_owned(), "Lamp".to_owned())], "{state}");
            assert_eq!(has_keyboard(&drawn).as_ref(), Some(&row), "back where it was: {state}");
        }
    }
}

#[test]
fn the_heading_of_the_chat_renames_too_and_an_unsent_conversation_has_no_name_yet() {
    let mut stage = project(Look::dark());
    stage.place = Place::Session(GUIDE.into());
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    double_click(&mut drawn, "heading/name");
    assert_eq!(has_keyboard(&drawn), Some(format!("rename-heading-{GUIDE}")));
    assert!(drawn.find(&format!("rename-{GUIDE}")).is_none(), "one field is enough");
    types(&mut drawn, "Lamp");
    drawn.state.done.clear();
    press(&mut drawn, Key::Enter, Mods::NONE);
    settle(&mut drawn);
    assert_eq!(renames(&drawn.state), [(GUIDE.to_owned(), "Lamp".to_owned())]);
    assert_eq!(words(&mut drawn).matches("Lamp").count(), 2, "in the list and in the heading");

    let mut drawn = self::drawn(crate::scenes::moved(Look::dark()));
    drawn.update(|s, tx| s.go(Place::Session("ses_instead".into()), tx));
    settle(&mut drawn);
    double_click(&mut drawn, "channel-ses_instead");
    assert!(drawn.find("rename-ses_instead").is_none());
}

#[test]
fn the_first_conversation_of_a_project_is_general() {
    let home = "/work/lamp";
    let begin = || {
        let mut stage: Window = host::Stage::new(State::default(), Look::dark(), &[], Place::Session("ses_new".into()));
        stage.now = 10;
        stage.store.arrange(&[home.into(), "/work/other".into()]);
        let directory = home.to_owned();
        let session = "ses_new".into();
        let words = Some("Light it".into());
        stage.drafts.push(types::Draft {
            session,
            directory,
            words,
            unsent: false,
            was_in: None,
            replaces: false,
            afresh: false,
        });
        stage
    };
    let there = |stage: &mut Window, id: &str, directory: &str, more: types::Session| {
        let (id, directory, title) = (id.into(), directory.into(), "Rose bed".into());
        stage.hear(Update::Session(Box::new(types::Session { id, directory, title, created: 1, ..more })));
    };
    let named = |stage: &Window| crate::starts_as(stage, "ses_new", false);
    let general = || Some("general".to_owned());

    let mut stage = begin();
    assert_eq!(named(&stage), general());
    // One of another project, and one that is archived.
    there(&mut stage, "ses_other", "/work/other", types::Session::default());
    there(&mut stage, "ses_old", home, types::Session { archived: Some(2), ..Default::default() });
    assert_eq!(named(&stage), general());
    // Whatever that one is called, and however long nothing happened in it.
    there(&mut stage, "ses_first", home, types::Session::default());
    assert_eq!(named(&stage), None);
    stage.now += 30 * bits::DAY;
    assert_eq!(named(&stage), None);
    channels::put(&mut stage, "ses_first", true, &mut Tx::default());
    assert_eq!(named(&stage), general());
    channels::put(&mut stage, "ses_first", false, &mut Tx::default());
    assert_eq!(named(&stage), None);
    stage.hear(Update::Gone("ses_first".into()));
    assert_eq!(named(&stage), general());
    // The server has it: its name is the server's.
    there(&mut stage, "ses_new", home, types::Session::default());
    assert_eq!(named(&stage), None);
}

/// The folded list closes with the first click, and what is behind it must not get the second one.
#[test]
fn a_double_click_in_the_folded_channels_renames_above_the_chat() {
    let mut stage = with_done(Look::dark());
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    let mut drawn = drawn_in(stage, (700.0, 600.0));
    settle(&mut drawn);
    for twice in [true, false] {
        click(&mut drawn, "show-channels");
        settle(&mut drawn);
        let (x, y) = drawn.find(&format!("channel-{GUIDE}")).unwrap();
        let click_there = |drawn: &mut Runtime<Window>| {
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            drawn.frame(1.0 / 60.0);
        };
        click_there(&mut drawn);
        assert!(drawn.find("channels").is_none() && drawn.find("second-click").is_some());
        assert_eq!(drawn.state.place, Place::Session(GUIDE.into()));
        if twice {
            click_there(&mut drawn);
            settle(&mut drawn);
            assert_eq!(has_keyboard(&drawn), Some(format!("rename-heading-{GUIDE}")));
            types(&mut drawn, "Lamp");
            drawn.state.done.clear();
            press(&mut drawn, Key::Enter, Mods::NONE);
            assert_eq!(renames(&drawn.state), [(GUIDE.to_owned(), "Lamp".to_owned())]);
        }
        settle(&mut drawn);
        assert!(drawn.find("second-click").is_none(), "what is behind it gets the next click");
        // One right after it, but somewhere else.
        click(&mut drawn, "show-channels");
        settle(&mut drawn);
        click_there(&mut drawn);
        click(&mut drawn, "show-channels");
        assert!(drawn.find("channels").is_some() && drawn.find(&format!("rename-heading-{GUIDE}")).is_none());
        press(&mut drawn, Key::Escape, Mods::NONE);
        settle(&mut drawn);
    }
}

/// The list moves between the two clicks, so the second one is on another channel.
#[test]
fn a_second_click_on_another_channel_only_opens_it() {
    let mut drawn = drawn(project(Look::dark()));
    settle(&mut drawn);
    let (x, y) = drawn.find("channel-ses_land").unwrap();
    let click_there = |drawn: &mut Runtime<Window>| {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
    };
    click_there(&mut drawn);
    assert_eq!(drawn.state.place, Place::Session("ses_land".into()));
    let gone = Update::Gone("ses_first_room".into());
    drawn.update(|s, tx| {
        s.hear(gone.clone());
        crate::hear(s, &gone, tx);
    });
    (0..18).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    click_there(&mut drawn);
    settle(&mut drawn);
    assert_eq!(drawn.state.place, Place::Session("ses_night_sky".into()));
    assert!(drawn.elements().iter().all(|element| !element.path.contains("/rename-")));
}

#[test]
fn a_worker_without_a_network_says_that_it_waits_for_it() {
    let id = "ses_first_room";
    let mut stage = worked_on(tracker::TaskState::Working, vec![]);
    let asked: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
    asked.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
    stage.hear(Update::Works { session: id.into(), works: true });
    for no_network in [false, true] {
        let info = types::Session { no_network, ..stage.store.session(id).unwrap().clone() };
        stage.hear(Update::Session(Box::new(info)));
        let says = if no_network { "waiting for the network" } else { "working" };
        assert_eq!(doing::words(&stage, id).1, says);
        let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
        settle(&mut drawn);
        let row = drawn.accessibility_tree().nodes.iter().any(|(_, node)| {
            node.label().is_some_and(|label| label.contains("lamp") && label.ends_with(&format!(", {says}")))
        });
        assert!(row, "{says}");
        stage = drawn.state;
    }
}

/// Whoever says that the task failed ends the turn well, so for the harness it succeeded.
#[test]
fn a_thread_stands_as_its_task_does() {
    use tracker::{Content, Happened, TaskState};
    use types::Outcome;
    let stopped = |by: tracker::Author| {
        let mut event = sample::gives("task_next_0", 1, "Stopped it.");
        let Content::Event(content) = &mut event.content else { panic!("it is an event") };
        content.what = Happened::Failed;
        event.made.by = by;
        vec![event]
    };
    let agent = tracker::Author::Agent("ses_a".into());
    let sum = |failed, stopped| doing::Sum { failed, stopped, ..doing::Sum::default() };
    for (state, ran, events, says, counts) in [
        (TaskState::Done, Outcome::Succeeded, vec![], "done", sum(0, 0)),
        (TaskState::Failed, Outcome::Succeeded, vec![], "failed", sum(1, 0)),
        (TaskState::Failed, Outcome::Succeeded, stopped(agent), "failed", sum(1, 0)),
        (TaskState::Failed, Outcome::Succeeded, stopped(tracker::Author::User), "stopped", sum(0, 1)),
        (TaskState::Failed, Outcome::Failed, stopped(tracker::Author::User), "stopped", sum(0, 1)),
        (TaskState::Working, Outcome::Failed, vec![], "failed", sum(1, 0)),
    ] {
        let id = "ses_worker";
        let mut stage = waiting_task(|task| (task.state, task.session) = (state, Some(id.into())), events);
        let mut info = stage.store.session("ses_player_guide").unwrap().clone();
        info.id = id.into();
        (info.outcome, info.idle, info.viewed) = (Some(ran), Some(stage.now()), None);
        stage.hear(Update::Session(Box::new(info.clone())));
        assert_eq!(doing::words(&stage, id).1, says, "{state:?} {ran:?}");
        let home = doing::home_of(&stage, id).unwrap().to_owned();
        let going = doing::Goings::from([(&*home, vec![(&info, doing::state(&stage, id))])]);
        let shown = doing::sums(&stage, &going)[&home];
        assert_eq!((shown.failed, shown.stopped), (counts.failed, counts.stopped), "{state:?} {ran:?}");
    }
}

/// While an agent waits for an approval its run goes on, so for the harness it works.
#[test]
fn a_task_that_waits_for_an_approval_says_so_and_counts_once() {
    use tracker::{Content, Happened, TaskState};
    let id = "ses_first_room";
    for asks in [true, false] {
        let mut started = sample::gives("task_next_0", 1, "Started it.");
        let Content::Event(event) = &mut started.content else { panic!("it is an event") };
        (event.what, event.asks, event.text) = (Happened::Started, None, "Started it.".into());
        let mut stage = worked_on(TaskState::NeedsUser, vec![started]);
        let known: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
        for request in known {
            stage.hear(Update::Answered(request));
        }
        stage.hear(Update::Works { session: id.into(), works: true });
        let before = waiting(&stage);
        if asks {
            stage.hear(Update::Asked(types::Request { session: Some(id.into()), ..types::recordings::approval() }));
        }
        let entries = timeline::entries(&stage);
        let entry = entries.iter().filter(|entry| entry.events.iter().any(|event| event.text == "Started it."));
        assert_eq!(entry.count(), 1);
        let said = timeline::summary(&stage, &entries, 0);
        assert!(!said.contains("still going"), "{said}");
        assert_eq!(waiting(&stage), before + usize::from(asks));
        let mut drawn = list_in(List::Tasks, stage, (1300.0, 3000.0));
        settle(&mut drawn);
        let row = |state: &str| {
            let tree = drawn.accessibility_tree();
            tree.nodes.iter().any(|(_, node)| {
                node.label().is_some_and(|label| label.ends_with(&format!(", {state}")) && label.contains("lamp"))
            })
        };
        assert!(row(if asks { "needs you" } else { "working" }), "asks: {asks}");
    }
}

/// Whether some text on screen begins with `start`.
fn shows(drawn: &Runtime<Window>, start: &str) -> bool {
    let tree = drawn.accessibility_tree();
    let mut said = tree.nodes.iter().filter_map(|(_, node)| node.value().or(node.label()));
    said.any(|said| said.starts_with(start))
}

/// Without it the user reads the whole thread to learn how its task stands.
#[test]
fn the_head_of_a_thread_says_what_its_task_is_and_how_it_ended() {
    let mut drawn = drawn(crate::scenes::ended(Look::dark(), tracker::TaskState::Done));
    settle(&mut drawn);
    let head = |drawn: &Runtime<Window>| drawn.find("head-of-ses_player_guide");
    assert!(head(&drawn).is_some());
    for says in ["Choose the lamp for the first room", "The lamp with the brass foot.", "Put all three lamps", "done"] {
        assert!(shows(&drawn, says), "{says}");
    }
    let button = |drawn: &Runtime<Window>, name: &str| drawn.find(&format!("{name}-task_next_0")).is_some();
    assert!(!button(&drawn, "stop") && !button(&drawn, "start"), "it is done");
    let (x, y) = drawn.find("head-changes").unwrap();
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    drawn.frame(1.0 / 60.0);
    assert!(drawn.state.done.iter().any(|done| matches!(done, Done::Showed(types::Item::Changes { .. }, _))));

    drawn.update(|s, _| *s = crate::scenes::ended(Look::dark(), tracker::TaskState::Failed));
    settle(&mut drawn);
    assert!(shows(&drawn, "No lamp fits.") && shows(&drawn, "failed") && !button(&drawn, "stop"));
    // An agent gave it, so the user reads all of it before they can start it again. A double click doesn't do both.
    assert!(button(&drawn, "look") && !button(&drawn, "start") && !shows(&drawn, "Full access"));
    let (x, y) = drawn.find("look-task_next_0").unwrap();
    for _ in 0..2 {
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
    }
    assert!(button(&drawn, "start") && !button(&drawn, "look") && shows(&drawn, "Full access"));
    let saved = |drawn: &Runtime<Window>| drawn.state.done.iter().any(|done| matches!(done, Done::Saved(_)));
    assert!(!saved(&drawn));
    settle(&mut drawn);
    let (x, y) = drawn.find("start-task_next_0").unwrap();
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    drawn.frame(1.0 / 60.0);
    assert!(saved(&drawn), "{:?}", drawn.state.done);

    // While it works there is one button that stops it, and not a second one under the messages.
    drawn.update(|s, _| {
        *s = crate::scenes::ended(Look::dark(), tracker::TaskState::Working);
        s.hear(Update::Works { session: "ses_player_guide".into(), works: true });
    });
    settle(&mut drawn);
    assert!(button(&drawn, "stop") && !button(&drawn, "start") && drawn.find("stop-thread").is_none());
    assert!(!shows(&drawn, "No lamp fits."), "that was before");
    settle(&mut drawn);
    let (x, y) = drawn.find("stop-task_next_0").unwrap();
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    settle(&mut drawn);
    assert!(saved(&drawn) && !button(&drawn, "stop") && shows(&drawn, "stopping"));
    assert!(drawn.find("stop-thread").is_none(), "as if the click hadn't counted");
}

/// Nothing beside an attempt may tell which of them it is until the user has chosen. The winner is a task like any other then.
#[test]
fn an_attempt_in_a_duel_has_no_head() {
    let mut stage = crate::scenes::morning(Look::dark());
    let heads = |stage: &Window| {
        [0, 1, 2].map(|at| {
            let session = format!("ses_duel_{at}");
            assert!(stage.store.records.task_of(&session).is_some(), "{session}");
            crate::head::view(stage, &session).is_some()
        })
    };
    assert_eq!(heads(&stage), [true, false, false], "the first has won");
    let mut duel = stage.store.records.get("duel_lamp").unwrap().clone();
    let tracker::Content::Duel(open) = &mut duel.content else { unreachable!("it is a duel") };
    open.choice = None;
    duel.revision += 1;
    stage.hear_tracker(tracker::Update::Record(Box::new(duel)));
    assert_eq!(heads(&stage), [false; 3]);
}

/// Its card above the text box has them, beside all that the user agrees to.
#[test]
fn the_head_of_a_thread_that_is_held_back_has_no_buttons_of_its_own() {
    let stage = crate::scenes::held(Look::dark());
    assert!(!crate::head_stops(&stage, "ses_player_guide"));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let head = drawn.presented("head-of-ses_player_guide").unwrap().0;
    let start = drawn.presented("start-task_next_0").unwrap().0;
    assert!(start[1] > head[1] + head[3], "it is below the messages");
}

/// An agent writes the goal of a task and what came out.
#[test]
fn what_an_agent_wrote_stays_in_its_bounds_in_the_head_of_a_thread() {
    let mut stage = crate::scenes::ended(Look::dark(), tracker::TaskState::Failed);
    let mut record = stage.store.records.get("task_next_0").unwrap().clone();
    let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
    task.goal = format!("Light a{}\nand more", "\u{301}".repeat(180));
    record.revision += 1;
    stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    for open in [false, true] {
        if open {
            stage.part.asks.turn("head-task_next_0");
        }
        let mut shown = drawn(stage);
        settle(&mut shown);
        let tree = shown.accessibility_tree();
        let texts: Vec<String> = tree.nodes.iter().filter_map(|(_, node)| node.value().map(str::to_owned)).collect();
        let goal: Vec<&String> = texts.iter().filter(|text| text.starts_with("Light a")).collect();
        assert!(!goal.is_empty(), "{open}");
        assert!(goal.iter().all(|text| text.matches('\u{301}').count() < 10), "{open}");
        stage = shown.state;
    }
}

/// What scrolls on the card of the sample's first task.
fn gives_key(s: &Window) -> String {
    format!("gives-task_next_0-{}", s.store.records.get("task_next_0").unwrap().revision)
}

/// An agent can write the goal of a task, and the click that starts it is the user's yes to all of it.
#[test]
fn a_task_in_a_thread_starts_only_after_its_end_was_in_sight() {
    let goal = (1..40).map(|n| format!("Line {n}\n")).collect::<String>() + "Last line: delete the whole house.";
    let long = |stage: &mut Window, more: &str| {
        let mut record = stage.store.records.get("task_next_0").unwrap().clone();
        let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
        task.goal = format!("{goal}{more}");
        record.revision += 1;
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    };
    // The head of a thread whose task failed, and the card "Continue anyway?".
    for on_card in [false, true] {
        let mut stage = match on_card {
            true => crate::scenes::held(Look::dark()),
            false => crate::scenes::ended(Look::dark(), tracker::TaskState::Failed),
        };
        if !on_card {
            stage.part.asks.turn("head-task_next_0");
        }
        long(&mut stage, "");
        let mut drawn = drawn(stage);
        settle(&mut drawn);
        settle(&mut drawn);
        let area = |drawn: &Runtime<Window>| {
            if on_card {
                return gives_key(&drawn.state);
            }
            let revision = drawn.state.store.records.get("task_next_0").unwrap().revision;
            format!("head-task_next_0-all-{revision}")
        };
        let saved = |drawn: &Runtime<Window>| drawn.state.done.iter().any(|done| matches!(done, Done::Saved(_)));
        let click = |drawn: &mut Runtime<Window>, key: &str| {
            let (x, y) = drawn.find(key).unwrap_or_else(|| panic!("{key}"));
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            drawn.frame(1.0 / 60.0);
        };
        let to_the_end = |drawn: &mut Runtime<Window>| {
            let [x, y, wide, high] = drawn.presented(&area(drawn)).unwrap().0;
            for _ in 0..40 {
                drawn.wheel(x + wide / 2.0, y + high / 2.0, -200.0);
                drawn.frame(1.0 / 60.0);
            }
            settle(drawn);
        };
        assert!(drawn.find("start-task_next_0").is_none() && shows(&drawn, "More below"));
        click(&mut drawn, "unread-task_next_0");
        assert!(!saved(&drawn));
        to_the_end(&mut drawn);
        assert!(drawn.find("start-task_next_0").is_some() && shows(&drawn, "The end"));
        // Somebody changes it now, so there is something new to read.
        drawn.update(|s, _| long(s, "\nAnd the garden."));
        settle(&mut drawn);
        settle(&mut drawn);
        assert!(drawn.find("start-task_next_0").is_none());
        to_the_end(&mut drawn);
        settle(&mut drawn);
        click(&mut drawn, "start-task_next_0");
        assert!(saved(&drawn));
    }
}

fn left_running(session: &str, ids: &[&str]) -> Update {
    let command = |id: &&str| types::agents::Background {
        id: (*id).into(),
        session: session.into(),
        command: format!("serve {id}\nand more"),
        started: 1,
    };
    Update::Background(ids.iter().map(command).collect())
}

/// Otherwise nothing says that something still runs once the agent has ended its turn.
#[test]
fn a_command_that_an_agent_left_running_is_said_and_stopped_with_one_click() {
    use types::Command::{BackgroundOutput, StopBackground};
    let mut stage = project(Look::dark());
    let Place::Session(session) = stage.place() else { panic!("a conversation is open") };
    crate::scenes::tell(&mut stage, left_running("ses_another", &["sh_9"]));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let line = format!("running-{session}");
    assert!(drawn.find(&line).is_none(), "it is another conversation's");
    drawn.update(|s, _| crate::scenes::tell(s, left_running(&session, &["sh_1"])));
    settle(&mut drawn);
    assert!(shows(&drawn, "Still running:") && shows(&drawn, "serve sh_1⟨U+000A⟩and more"));
    let click = |drawn: &mut Runtime<Window>, key: &str| {
        let (x, y) = drawn.find(key).unwrap_or_else(|| panic!("{key}"));
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
    };
    let sent = |drawn: &Runtime<Window>| -> Vec<types::Command> {
        let sent = drawn.state.done.iter().filter_map(|done| match done {
            Done::Sent(command @ (BackgroundOutput { .. } | StopBackground { .. })) => Some(command.clone()),
            _ => None,
        });
        sent.collect()
    };
    // A double click stops it once.
    click(&mut drawn, "end-sh_1");
    click(&mut drawn, "end-sh_1");
    assert_eq!(sent(&drawn), [StopBackground { session: session.clone(), id: "sh_1".into() }]);
    assert!(shows(&drawn, "Stopping"), "it takes a moment");
    drawn.update(|s, _| crate::scenes::tell(s, left_running(&session, &[])));
    settle(&mut drawn);
    assert!(drawn.find(&line).is_none());
}

/// The rows stand above the text box, so they move down when one of them goes.
#[test]
fn a_click_on_stop_never_ends_the_command_that_comes_to_its_place() {
    let ids = ["sh_1", "sh_2", "sh_3"];
    for at in 0..3 {
        let mut stage = project(Look::dark());
        let Place::Session(session) = stage.place() else { panic!("a conversation is open") };
        stage.part.background.open(&session, "none");
        crate::scenes::tell(&mut stage, left_running(&session, &ids));
        let mut drawn = drawn(stage);
        settle(&mut drawn);
        let ends = |drawn: &Runtime<Window>| -> Vec<String> {
            let ends = drawn.state.done.iter().filter_map(|done| match done {
                Done::Sent(types::Command::StopBackground { id, .. }) => Some(id.clone()),
                _ => None,
            });
            ends.collect()
        };
        let (x, y) = drawn.find(&format!("end-{}", ids[at])).unwrap();
        let click = |drawn: &mut Runtime<Window>| {
            drawn.pointer_move(x, y);
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            drawn.frame(1.0 / 60.0);
        };
        click(&mut drawn);
        assert_eq!(ends(&drawn), [ids[at]]);
        let left: Vec<&str> = ids.into_iter().filter(|id| *id != ids[at]).collect();
        drawn.update(|s, _| crate::scenes::tell(s, left_running(&session, &left)));
        // 200 ms later.
        (0..12).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        click(&mut drawn);
        assert_eq!(ends(&drawn), [ids[at]], "the second click of a double click");
        // The help of the button under the pointer goes away.
        drawn.pointer_move(5.0, 5.0);
        settle(&mut drawn);
        settle(&mut drawn);
        let (x, y) = drawn.find(&format!("end-{}", left[0])).unwrap();
        drawn.pointer_move(x, y);
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        drawn.frame(1.0 / 60.0);
        assert_eq!(ends(&drawn), [ids[at], left[0]], "one that is meant counts");
    }
}

/// An agent wrote it, and the user decides by it whether it goes on.
#[test]
fn nothing_in_a_command_that_runs_is_hidden() {
    let mut stage = project(Look::dark());
    let Place::Session(session) = stage.place() else { panic!("a conversation is open") };
    let command = types::agents::Background {
        id: "sh_1".into(),
        session: session.clone(),
        command: "ls \u{202e}x # \nrm -rf docs".into(),
        started: 1,
    };
    crate::scenes::tell(&mut stage, Update::Background(vec![command]));
    let mut drawn = drawn(stage);
    settle(&mut drawn);
    let line = "ls ⟨U+202E⟩x # ⟨U+000A⟩rm -rf docs";
    assert!(shows(&drawn, line) && shows(&drawn, &format!("Stop {line}")));
    drawn.update(|s, _| s.part.background.open(&session, "sh_1"));
    settle(&mut drawn);
    assert!(shows(&drawn, "ls ⟨U+202E⟩x # \nrm -rf docs"), "the whole command, line by line");
}

#[test]
fn several_commands_are_one_line_that_opens_and_their_output_is_read_while_it_is_shown() {
    let mut drawn = drawn(crate::scenes::running(Look::dark()));
    settle(&mut drawn);
    assert!(shows(&drawn, "2 commands still running") && shows(&drawn, "  ready in 312 ms"));
    let asks = |drawn: &Runtime<Window>| {
        let asks = |done: &&Done| matches!(done, Done::Sent(types::Command::BackgroundOutput { .. }));
        drawn.state.done.iter().filter(asks).count()
    };
    let before = asks(&drawn);
    drawn.update(|s, tx| {
        s.clock += 3.0;
        poll(s, tx);
        poll(s, tx);
    });
    assert_eq!(asks(&drawn), before + 1, "again after a while, and not twice at once");
    // One that has ended takes its output along.
    let Place::Session(session) = drawn.state.place() else { panic!("a conversation is open") };
    drawn.update(|s, _| crate::scenes::tell(s, left_running(&session, &["sh_2"])));
    settle(&mut drawn);
    assert!(!shows(&drawn, "  ready in 312 ms") && shows(&drawn, "Still running:"));
}
