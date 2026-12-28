//! The window used like a person uses it: with the pointer and the keyboard.

use host::{Done, click, words};
use look::Look;
use rune::{AppSpec, Env, KeyEvent, Mods, Runtime};
use types::Command;
use types::recordings::LIGHTHOUSE_COORDINATOR;

use super::*;
use crate::kept::Spot;
use crate::sample::{self, folder};
use crate::scenes::{Window, draw, project, start, usage};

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
        ..AppSpec::new("test", size, || unreachable!("the state is made below"), draw)
    };
    let mut drawn = spec.with_state(stage).headless_runtime(size, Env::new(true, 1.0));
    drawn.frame(0.0);
    drawn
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
    let one = |spot: &Spot| match spot {
        Spot::Project(home) => short(home),
        Spot::Folder(folder) => format!("({})", folder.projects.iter().map(short).collect::<String>()),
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
    assert!(drawn.state.part.drag.is_none(), "nothing is dragged any more");
    // It is there in the next window.
    let kept: Kept = serde_json::from_value(drawn.state.kept[kept::PART].clone()).unwrap();
    assert_eq!(kept.strip, drawn.state.part.kept.strip);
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
    click(&mut drawn, "folder-name");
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
    assert_eq!((found.workers.len(), found.others.len(), found.away.len()), (5, 0, 12));
    let mut drawn = drawn(stage);
    let (_, main) = drawn.find(&format!("channel-{LIGHTHOUSE_COORDINATOR}")).unwrap();
    let (_, worker) = drawn.find("channel-ses_land").unwrap();
    assert!(main < worker);
    click(&mut drawn, "channel-ses_land");
    assert_eq!(drawn.state.done, [Done::Went(Place::Session("ses_land".into()))]);
}

#[test]
fn a_finished_thread_is_put_away_brought_back_and_returns_when_something_happens() {
    let home = folder("Lighthouse");
    let away = |s: &Window| channels::channels(s, &home).away.contains(&"ses_player_guide".to_owned());
    let mut drawn = drawn(project(Look::dark()));
    assert!(!away(&drawn.state));
    assert!(drawn.find("put-ses_land").is_none(), "one that works can't be put away");
    click(&mut drawn, "put-ses_player_guide");
    settle(&mut drawn);
    assert!(away(&drawn.state));
    assert!(drawn.find("channel-ses_player_guide").is_none());
    click(&mut drawn, "section-away");
    settle(&mut drawn);
    click(&mut drawn, "put-ses_player_guide");
    assert!(!away(&drawn.state));

    // Put away again, it comes back by itself once it has worked.
    let mut stage = drawn.state;
    channels::put(&mut stage, "ses_player_guide", true, &mut Tx::default());
    assert!(away(&stage));
    let guide = stage.store.session("ses_player_guide").unwrap().clone();
    stage.hear(Update::Works { session: guide.id.clone(), works: true });
    assert!(!away(&stage));
    stage.hear(Update::Works { session: guide.id.clone(), works: false });
    stage.hear(Update::Session(Box::new(types::Session { idle: guide.idle.map(|idle| idle + 1), ..guide })));
    assert!(!away(&stage), "it has something new to say");
    // Nobody has to put away what has been quiet for long.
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
    // The first is its channel, and the project comes after it.
    press(&mut drawn, Key::Down, Mods::NONE);
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done, [Done::Went(Place::Project(folder("Garden")))]);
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
    let compact = Command::Compact { session: here.clone() };
    assert_eq!(act(&mut stage, "/compact"), Some(Done::Sent(compact)));
    let words = host::Insert::Text("/model ".into());
    assert_eq!(act(&mut stage, "/model"), Some(Done::Inserted(here, words)));
    assert_eq!(act(&mut stage, "/usage"), Some(Done::Went(Place::Usage)));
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
}

#[test]
fn a_folder_becomes_a_project_by_its_whole_path() {
    let mut drawn = drawn(project(Look::dark()));
    click(&mut drawn, "add-project");
    write(&mut drawn, "notes");
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert!(words(&mut drawn).contains("Write the whole path"));
    let mut drawn = self::drawn(drawn.state);
    drawn.update(|s, tx| {
        finder::open(s, Mode::Folder, tx);
        s.part.finder.as_mut().unwrap().write("/work/new/");
    });
    drawn.frame(0.1);
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done, [Done::Went(Place::New("/work/new".into()))]);
}

#[test]
fn a_night_becomes_entries_below_a_count_and_above_the_line() {
    let night = sample::night();
    let events = night.iter().filter(|record| matches!(record.content, tracker::Content::Event(_)));
    assert_eq!(events.count(), sample::EVENTS);
    let mut stage = start(Look::dark());
    let entries = timeline::entries(&stage);
    assert_eq!(entries.iter().map(|entry| entry.events.len()).sum::<usize>(), sample::EVENTS);
    assert!(entries.len() < sample::EVENTS / 2, "a task is one entry");
    let line = stage.part.kept.looked - 6 * bits::HOUR;
    let said = timeline::summary(&stage, &entries, line);
    assert!(said.contains("merged") && said.contains("failed") && said.ends_with("1 waits for you"), "{said}");

    // The line stays while the user looks and for a short absence, and moves after a long one.
    let shown = |s: &Window| words(&mut drawn(project_again(s))).contains("You left off here");
    assert!(shown(&stage));
    let looked = stage.part.kept.looked;
    stage.place = Place::Settings;
    poll(&mut stage, &mut Tx::default());
    stage.now += bits::MINUTE;
    stage.place = Place::Home;
    assert!(!timeline::poll(&mut stage), "it was only a minute");
    stage.place = Place::Settings;
    poll(&mut stage, &mut Tx::default());
    stage.now += bits::HOUR;
    stage.place = Place::Home;
    assert!(timeline::poll(&mut stage));
    let entries = timeline::entries(&stage);
    assert!(timeline::summary(&stage, &entries, looked + bits::MINUTE).starts_with("1 waits"), "nothing is new");
}

/// The same window, for a second drawing.
fn project_again(s: &Window) -> Window {
    let mut stage = start(Look::dark());
    stage.now = s.now;
    stage
}

#[test]
fn the_timeline_can_be_narrowed_and_an_entry_leads_to_its_message() {
    let mut drawn = drawn_in(start(Look::dark()), (1300.0, 3000.0));
    let count = |drawn: &mut Runtime<Window>| {
        let said = words(drawn);
        said.lines().filter(|line| line.ends_with("steps") || line.starts_with("Told #coordinator")).count()
    };
    let all = count(&mut drawn);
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
    let mut drawn = self::drawn(stage);
    assert!(words(&mut drawn).contains("Nothing fits."));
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
    let said = words(&mut drawn);
    for title in ["Waits for you", "Projects", "Tasks", "Reports", "Bookmarks", "Reminders"] {
        assert!(said.contains(title), "{title} is missing from:\n{said}");
    }
    assert!(!said.contains("What happened") && !said.contains("Overview"), "an empty place has no heading");
    click(&mut drawn, "done-reminder_1");
    let Some(Done::Saved(tracker::Change::Save { content, .. })) = drawn.state.done.pop() else { panic!("not saved") };
    assert!(matches!(content, tracker::Content::Reminder(reminder) if reminder.done));
}

#[test]
fn every_switch_on_the_settings_page_changes_its_setting() {
    let mut stage = project(Look::dark());
    turn_to(&mut stage, Place::Settings);
    stage.place = Place::Settings;
    let mut drawn = drawn_in(stage, (1300.0, 2400.0));
    let keys = [
        "colors-1",
        "less-motion",
        "enter-1",
        "web-links-1",
        "file-links-1",
        "notifications-2",
        "notes",
        "all-sounds",
        "stay-awake",
        "go-on",
        "updates",
        "rest",
        "mute-/work/garden",
    ];
    for key in keys {
        let before = drawn.state.settings.clone();
        click(&mut drawn, key);
        assert_ne!(drawn.state.settings, before, "{key}");
    }
    assert!(drawn.state.done.contains(&Done::Sent(Command::GoOnAfterRestart(false))));
    assert!(drawn.state.settings.muted.contains(&folder("Garden")));
    click(&mut drawn, "all-sounds");
    click(&mut drawn, "sound-Merge");
    assert!(drawn.state.settings.silent.contains(&types::Sound::Merge));
}

#[test]
fn a_model_is_picked_for_one_project() {
    let mut stage = project(Look::dark());
    let model = types::Model { provider: "p".into(), id: "m".into(), name: "M".into(), ..Default::default() };
    let catalog = types::Catalog { models: vec![model], ..Default::default() };
    stage.hear(Update::Catalog { directory: folder("Lighthouse"), catalog: Ok(catalog) });
    turn_to(&mut stage, Place::Settings);
    stage.place = Place::Settings;
    let mut drawn = drawn_in(stage, (1300.0, 2400.0));
    click(&mut drawn, "model-/work/garden");
    settle(&mut drawn);
    click(&mut drawn, "menu-model-1");
    let choice = types::ModelChoice { provider: "p".into(), id: "m".into(), effort: None };
    assert_eq!(drawn.state.settings.project_models, [(folder("Garden"), choice)].into());
    assert!(drawn.state.part.menu.is_none());
}

#[test]
fn a_banked_reset_is_entered_on_the_usage_page() {
    let mut drawn = drawn(usage(Look::dark()));
    click(&mut drawn, "add-reset-claude");
    settle(&mut drawn);
    write(&mut drawn, "2001-01-31");
    click(&mut drawn, "save-reset");
    assert!(words(&mut drawn).contains("Write the last day as"), "it is over already");
    drawn.state.part.usage.write_date("2030-01-31");
    drawn.frame(0.2);
    click(&mut drawn, "save-reset");
    settle(&mut drawn);
    assert_eq!(drawn.state.settings.resets["claude"].len(), 1);
    assert!(drawn.find("add-reset-chatgpt").is_none(), "this one tells its resets itself");
    click(&mut drawn, "drop-reset-claude-0");
    assert!(drawn.state.settings.resets["claude"].is_empty());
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
    };
    let mut stage = project(Look::dark());
    for key in ["a", "b", "c", "d", "d"] {
        show_note(&mut stage, note(key));
    }
    let keys = |s: &Window| s.part.notes.iter().map(|shown| shown.note.key.clone()).collect::<String>();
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
    assert!(poll(&mut stage, &mut Tx::default()) && stage.part.notes.is_empty());
}

#[test]
fn what_cannot_be_read_is_said_and_left_alone() {
    let mut stage = project(Look::dark());
    stage.part = State::default();
    let broken = serde_json::json!({ "strip": 5 });
    stage.kept.insert(kept::PART.into(), broken.clone());
    poll(&mut stage, &mut Tx::default());
    assert!(matches!(stage.done.last(), Some(Done::Said(_))));
    columns::swap(&mut stage);
    assert_eq!(stage.kept[kept::PART], broken);
    assert!(stage.part.kept.swapped, "it holds until the window closes");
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

#[test]
fn a_finger_can_hit_everything_that_can_be_pressed() {
    let look = || Look::dark().for_touch();
    let stages = [
        project(look()),
        start(look()),
        usage(look()),
        crate::scenes::settings(look()),
        crate::scenes::palette(look()),
    ];
    for stage in stages {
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
        assert!(found > 5, "{found} on {place:?}");
    }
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
fn a_card_is_never_wider_than_the_page() {
    for width in [240.0, 390.0, 900.0] {
        // The page alone, as the phone shows it, which large text makes narrower still.
        let page = |s: &Window, _: &mut rune::Cx<Window>| view_page(s, Places::default());
        let drawn = host::draw(start(Look::dark()), (width, 3000.0), page);
        let tree = drawn.accessibility_tree();
        let cards = tree.nodes.iter().filter(|(_, node)| node.label().is_some_and(|says| says.starts_with("Open ")));
        let places: Vec<_> = cards.filter_map(|(_, node)| node.bounds()).collect();
        assert_eq!(places.len(), 5);
        let widths: Vec<f64> = places.iter().map(|at| at.width().round() + 2.0 * f64::from(look::space::XS)).collect();
        let room = f64::from(width - 2.0 * look::space::XL);
        assert!(widths.iter().all(|one| *one <= room), "{widths:?} in {room}");
        assert!(widths[0] >= room.min(240.0), "squeezed: {widths:?} in {room}");
        assert!(widths.iter().all(|one| *one == widths[0]), "all are as wide: {widths:?}");
    }
}
