//! Which projects are on the list, and what they are called.

use super::*;

/// Takes the project off the list with its menu, as a person does.
fn taken_off(home: &str, stage: Window) -> Runtime<Window> {
    let mut drawn = drawn(stage);
    menu::open(
        &mut drawn.state,
        menu::Of::Project(home.into()),
        format!("project-{home}"),
        rune::Side::Right,
        &mut Tx::default(),
    );
    drawn.frame(1.0 / 60.0);
    click(&mut drawn, "menu-remove");
    drawn
}

#[test]
fn a_project_goes_from_the_list_and_comes_back_to_its_place() {
    let before = homes_of(&start(Look::dark()));
    let home = "/work/garden";
    assert!(before.contains(&home.to_owned()));
    let mut drawn = taken_off(home, start(Look::dark()));
    assert!(!homes_of(&drawn.state).contains(&home.to_owned()));
    let said = words(&mut drawn);
    assert!(said.contains("is off the list") && said.contains("Nothing was deleted"), "{said}");
    let only_kept = |done: &Done| !matches!(done, Done::Sent(_));
    assert!(drawn.state.done.iter().all(only_kept), "the harness hears nothing: {:?}", drawn.state.done);

    // What is new there doesn't bring it back, and neither does the next window.
    drawn.state.arrange();
    let mut next = start(Look::dark());
    next.kept = drawn.state.kept.clone();
    next.part = State::default();
    poll(&mut next, &mut Tx::default());
    assert!(!homes_of(&next).contains(&home.to_owned()));

    click(&mut drawn, &format!("undo-removed-{home}"));
    assert_eq!(homes_of(&drawn.state), before);
    assert!(!words(&mut drawn).contains("is off the list"));
}

fn homes_of(s: &Window) -> Vec<String> {
    let spots = s.part.kept().shown(s.store.projects.order());
    spots.into_iter().flat_map(kept::Item::projects).collect()
}

#[test]
fn whoever_removes_a_project_hears_of_its_agents_and_still_gets_what_they_ask() {
    let home = "/work/lighthouse";
    let works = doing::working(&start(Look::dark()), home);
    assert!(works > 0, "somebody works in the sample");
    let waits = waiting(&start(Look::dark()));
    let mut drawn = taken_off(home, start(Look::dark()));
    let said = words(&mut drawn);
    assert!(said.contains("still working there") && said.contains("what needs you comes to Home"), "{said}");
    let failed = goings_of(&drawn.state, home, types::State::Failed).len();
    assert_eq!(waiting(&drawn.state), waits + failed, "nothing that waits is lost, and what failed is said here now");
    assert!(!drawn.state.done.iter().any(|done| matches!(done, Done::Sent(Command::Stop { .. }))));
}

#[test]
fn whoever_removes_the_open_project_comes_to_home() {
    let mut stage = project(Look::dark());
    let home = open(&stage).expect("a project is open");
    list::remove(&mut stage, &home, &mut Tx::default());
    assert_eq!(stage.place, Place::Home);
}

#[test]
fn an_added_project_stays_and_brings_back_a_removed_one() {
    let mut stage = start(Look::dark());
    list::add(&mut stage, "/work/new");
    stage.store.arrange(&[]);
    assert!(homes_of(&stage).contains(&"/work/new".to_owned()), "without a conversation");
    let mut next = start(Look::dark());
    next.kept = stage.kept.clone();
    next.part = State::default();
    poll(&mut next, &mut Tx::default());
    assert!(homes_of(&next).contains(&"/work/new".to_owned()), "in the next window");
    list::remove(&mut next, "/work/new", &mut Tx::default());
    assert!(!homes_of(&next).contains(&"/work/new".to_owned()));
    list::add(&mut next, "/work/new");
    assert!(homes_of(&next).contains(&"/work/new".to_owned()));
}

#[test]
fn a_new_name_is_seen_everywhere_and_can_be_taken_back() {
    let home = "/work/garden";
    let mut drawn = drawn(start(Look::dark()));
    let opens = |drawn: &mut Runtime<Window>, of: menu::Of| {
        drawn.update(|s, tx| menu::open(s, of, "project-/work/garden".into(), rune::Side::Right, tx));
        settle(drawn);
    };
    opens(&mut drawn, menu::Of::Project(home.into()));
    click(&mut drawn, "menu-rename");
    assert_eq!(drawn.state.part.menu.as_ref().expect("the field is there").name.text, "Garden");
    settle(&mut drawn);
    write(&mut drawn, "Orchid house ");
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert!(drawn.state.part.menu.is_none());
    assert_eq!(drawn.state.store.projects.name(home), "Orchid house");
    assert_eq!(drawn.state.store.projects.own_name(home), "Garden", "agents know it by this one");
    let said = words(&mut drawn);
    assert!(said.contains("Orchid house") && !said.contains("Garden"), "{said}");
    opens(&mut drawn, menu::Of::Name(home.into()));
    click(&mut drawn, "menu-own-name");
    assert_eq!(drawn.state.store.projects.name(home), "Garden");
}

#[test]
fn escape_and_an_empty_name_leave_the_name_as_it_was() {
    for (name, key) in [("Other", Key::Escape), ("  ", Key::Enter)] {
        let mut drawn = drawn(start(Look::dark()));
        drawn.update(|s, tx| {
            menu::open(s, menu::Of::Name("/work/garden".into()), "project-/work/garden".into(), rune::Side::Right, tx);
        });
        settle(&mut drawn);
        click(&mut drawn, "menu-name");
        drawn.state.part.menu.as_mut().unwrap().name = rune::TextEdit::new(name);
        press(&mut drawn, key, Mods::NONE);
        settle(&mut drawn);
        assert!(drawn.state.part.menu.is_none(), "{name}");
        assert_eq!(drawn.state.store.projects.name("/work/garden"), "Garden", "{name}");
    }
}

#[test]
fn undo_puts_a_project_that_never_moved_back_between_its_neighbors() {
    let mut stage: Window = host::Stage::new(State::default(), Look::dark(), &[], Place::Home);
    for folder in ["/a", "/b", "/c"] {
        list::add(&mut stage, folder);
        stage.now += 1;
    }
    assert_eq!(homes_of(&stage), ["/a", "/b", "/c"]);
    list::remove(&mut stage, "/b", &mut Tx::default());
    assert_eq!(homes_of(&stage), ["/a", "/c"]);
    list::undo(&mut stage, "/b");
    assert_eq!(homes_of(&stage), ["/a", "/b", "/c"]);
}

/// What is over there, or could begin, is nobody's business on Home any more. What needs the user is.
#[test]
fn home_shows_of_a_removed_project_only_what_needs_the_user_or_is_worked_on() {
    let with = |home: Option<&str>| {
        let mut stage = start(Look::dark());
        if let Some(home) = home {
            list::remove(&mut stage, home, &mut Tx::default());
        }
        stage.part.asks.all = true;
        // The note about it has the project's name too.
        stage.part.notes = Default::default();
        let task = |record: &tracker::Record| match &record.content {
            tracker::Content::Task(task) => Some((record.id.clone(), task.goal.clone())),
            _ => None,
        };
        let tasks: Vec<_> = stage.store.records.iter().filter_map(task).collect();
        let mut drawn = drawn_in(stage, (1600.0, 4000.0));
        // The timeline names some of them too.
        let listed = tasks.into_iter().filter(|(id, _)| drawn.presented(&format!("task-{id}")).is_some());
        let listed: Vec<String> = listed.map(|(_, goal)| goal).collect();
        (listed, words(&mut drawn))
    };
    let has = |listed: &[String], goal: &str| listed.iter().any(|one| one == goal);
    let (next, failed, works) =
        ("Record the sound of the bell", "Draw the map of the coast", "Paint the sky behind the tower");
    let (listed, said) = with(None);
    assert!([next, failed, works].iter().all(|goal| has(&listed, goal)), "{listed:?}");
    assert_eq!(said.matches("Two Workers draw the land").count(), 2, "both have a report");
    let (listed, said) = with(Some("/work/garden"));
    assert!(has(&listed, next) && !has(&listed, failed), "{listed:?}");
    assert_eq!(said.matches("Two Workers draw the land").count(), 1);
    let (listed, said) = with(Some("/work/lighthouse"));
    assert!(!has(&listed, next) && has(&listed, works), "{listed:?}");
    assert!(said.contains("Which lamp stands in the first room?"), "its report asks something: {said}");
}

#[test]
fn what_the_user_wrote_in_a_removed_project_still_waits_on_home() {
    let mut stage = crate::scenes::moved(Look::dark());
    let before = waiting(&stage);
    let written = |stage: &Window| waits::all(stage).iter().any(|one| matches!(one, waits::Waiting::Moved(..)));
    assert!(written(&stage));
    let homes = homes_of(&stage);
    for home in homes {
        list::remove(&mut stage, &home, &mut Tx::default());
    }
    assert!(written(&stage));
    assert!(waiting(&stage) >= before);
}

#[test]
fn the_picture_that_the_user_chose_comes_first() {
    let mut stage = start(Look::dark());
    let shown = |stage: &Window| stage.part.pictures.shown("/work/garden");
    let own = shown(&stage).expect("the sample has one");
    let bytes: std::sync::Arc<[u8]> = b"<svg xmlns='http://www.w3.org/2000/svg' width='8' height='8'/>"[..].into();
    chose_picture(&mut stage, "/work/garden", "mark".into(), Some(bytes));
    poll(&mut stage, &mut Tx::default());
    let chosen = shown(&stage).expect("it is there");
    assert_ne!(chosen, own);
    chose_picture(&mut stage, "/work/garden", String::new(), None);
    poll(&mut stage, &mut Tx::default());
    assert_eq!(shown(&stage), Some(own));
}

/// The harness has one project for all clones. An agent that works in one must not look as if it worked in the other.
#[test]
fn two_clones_are_told_apart_and_a_chat_names_a_folder_that_is_not_its_projects() {
    let mut drawn = drawn(crate::scenes::clones(Look::dark()));
    let name = |drawn: &Runtime<Window>, home: &str| drawn.state.store.projects.name(home).to_owned();
    assert_eq!(name(&drawn, "/work/garden"), "Garden (work)");
    assert_eq!(name(&drawn, "/copies/garden"), "garden (copies)");
    let ours = |s: &Window, home: &str| -> Vec<String> {
        s.store.conversations(home).iter().map(|info| info.id.clone()).collect()
    };
    assert_eq!(ours(&drawn.state, "/copies/garden").len(), 2);
    assert!(!ours(&drawn.state, "/work/garden").iter().any(|id| id == "ses_copy" || id == "ses_tree"));
    let said = words(&mut drawn);
    assert!(said.contains("in garden-paths"), "{said}");
    drawn.update(|s, tx| s.go(Place::Session("ses_copy".into()), tx));
    drawn.frame(1.0 / 60.0);
    assert!(drawn.presented("works-in").is_none(), "it is the project's own folder");
}

/// On the list its project would say it.
#[test]
fn what_failed_or_was_not_sent_in_a_removed_project_comes_to_home() {
    let home = folder("Lighthouse");
    let mut stage = start(Look::dark());
    let unsent = types::Draft {
        session: LIGHTHOUSE_COORDINATOR.into(),
        directory: home.clone(),
        words: Some("Paint the door.".into()),
        unsent: true,
        was_in: None,
        replaces: false,
        afresh: false,
    };
    stage.drafts.push(unsent);
    let failed = goings_of(&stage, &home, types::State::Failed);
    assert!(!failed.is_empty(), "one failed in the sample");
    let before = waiting(&stage);
    list::remove(&mut stage, &home, &mut Tx::default());
    assert_eq!(waiting(&stage), before + 1 + failed.len());
    let mut drawn = drawn(stage);
    let said = words(&mut drawn);
    assert!(said.contains("Your message wasn't sent") && said.contains("The agent failed"), "{said}");
    click(&mut drawn, &format!("waits-{LIGHTHOUSE_COORDINATOR}"));
    assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::Session(LIGHTHOUSE_COORDINATOR.into()))));
    drawn.update(|s, _| list::undo(s, &home));
    assert_eq!(waiting(&drawn.state), before, "the project says it again");
}

fn goings_of(s: &Window, home: &str, state: types::State) -> Vec<String> {
    let ours = s.store.sessions().filter(|info| doing::home_of(s, &info.id) == Some(home));
    let ours = ours.filter(|info| doing::state(s, &info.id) == state && doing::fresh(s, &info.id));
    ours.map(|info| info.id.clone()).collect()
}

#[test]
fn a_note_with_undo_stays_longer_than_others() {
    let mut drawn = drawn(start(Look::dark()));
    drawn.update(|s, tx| list::remove(s, "/work/garden", tx));
    let seconds = |drawn: &mut Runtime<Window>, seconds: usize| {
        (0..60 * seconds).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        drawn.presented("undo-removed-/work/garden").is_some()
    };
    assert!(seconds(&mut drawn, 18));
    assert!(!seconds(&mut drawn, 3));
}

/// Nobody may take a conversation for one of a project before it is known where its agent works.
#[test]
fn what_is_not_known_yet_stands_under_no_project() {
    let mut drawn = drawn(crate::scenes::loading(Look::dark()));
    let said = words(&mut drawn);
    assert!(said.contains("Loading more conversations") && !said.contains("paths"), "{said}");
    let none = |s: &Window, home: &str| !s.store.conversations(home).iter().any(|info| info.id == "ses_tree");
    assert!(none(&drawn.state, "/work/garden") && none(&drawn.state, "/copies/garden"));
    assert!(!homes_of(&drawn.state).contains(&"/trees/garden-paths".to_owned()), "nor is it a project");
    assert!(!drawn.state.store.is_loading("/work/harbor"), "that one is known");
}
