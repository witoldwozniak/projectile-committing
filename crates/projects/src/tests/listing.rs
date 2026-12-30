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
    assert_eq!(waiting(&drawn.state), waits, "nothing that waits is lost");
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
    assert_eq!(waiting(&stage), before);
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

/// Whoever writes only a name gets the folder with it, and never one that wasn't shown.
#[test]
fn a_folder_is_added_by_its_name() {
    let here = env!("CARGO_MANIFEST_DIR");
    let mut drawn = drawn(start(Look::dark()));
    drawn.update(|s, tx| finder::open(s, Mode::Folder, tx));
    settle(&mut drawn);
    write(&mut drawn, "sr");
    let found = format!("{here}/src");
    drawn.update(|s, _| finder::offers(s, &[], &[&found]));
    settle(&mut drawn);
    assert!(words(&mut drawn).contains("projects/src"), "{}", words(&mut drawn));
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::New(found.clone()))));
    assert!(drawn.state.part.finder.is_none());

    // A name that nothing has is refused, and says where it was looked for.
    drawn.update(|s, tx| finder::open(s, Mode::Folder, tx));
    settle(&mut drawn);
    write(&mut drawn, "nothing-has-this-name");
    let before = drawn.state.done.len();
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert!(words(&mut drawn).contains("in your home folder or beside your projects"), "{}", words(&mut drawn));
    assert_eq!(drawn.state.done.len(), before);

    // What the user goes to with the keyboard counts more than what is written, and Tab writes it.
    drawn.update(|s, tx| finder::open(s, Mode::Folder, tx));
    settle(&mut drawn);
    write(&mut drawn, here);
    let tests = format!("{here}/src/tests");
    drawn.update(|s, _| finder::offers(s, &[&found], &[&tests]));
    press(&mut drawn, Key::Down, Mods::NONE);
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::New(tests))));
    drawn.update(|s, tx| finder::open(s, Mode::Folder, tx));
    settle(&mut drawn);
    write(&mut drawn, "s");
    drawn.update(|s, _| finder::offers(s, &[], &[&found]));
    settle(&mut drawn);
    press(&mut drawn, Key::Tab, Mods::NONE);
    assert!(drawn.state.part.finder.as_ref().unwrap().query.text.ends_with("projects/src/"));
}

#[test]
fn a_folder_without_git_is_taken_and_git_begins_only_with_a_click() {
    let folder = std::env::temp_dir().join(format!("projectile-no-git-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.canonicalize().unwrap().to_str().unwrap().to_owned();
    let mut drawn = drawn(start(Look::dark()));
    drawn.update(|s, tx| {
        finder::open(s, Mode::Folder, tx);
        finder::write(s, &path);
    });
    settle(&mut drawn);
    click(&mut drawn, "finder-field");
    press(&mut drawn, Key::Enter, Mods::NONE);
    settle(&mut drawn);
    assert!(homes_of(&drawn.state).contains(&path));
    let said = words(&mut drawn);
    assert!(said.contains("has no Git") && said.contains("can't show you what they change"), "{said}");
    let begins = Done::Said(format!("Starts Git in {path}"));
    assert!(!drawn.state.done.contains(&begins));
    click(&mut drawn, &format!("undo-no-git-{path}"));
    assert!(drawn.state.done.contains(&begins));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_project_whose_folder_is_gone_says_so_and_goes_on_in_the_new_one() {
    let (old, new) = (folder("Lighthouse"), env!("CARGO_MANIFEST_DIR").to_owned());
    let mut stage = crate::scenes::folder_gone(Look::dark());
    list::rename(&mut stage, &old, "The tower");
    let at = homes_of(&stage).iter().position(|home| *home == old);
    let begun: Vec<String> = stage.store.conversations(&old).iter().map(|info| info.id.clone()).collect();
    assert!(!begun.is_empty());
    let mut drawn = drawn(stage);
    let said = words(&mut drawn);
    assert!(said.contains("can't be found, so agents can't work here"), "{said}");
    click(&mut drawn, "find-again");
    settle(&mut drawn);
    write(&mut drawn, &new);
    press(&mut drawn, Key::Enter, Mods::NONE);
    settle(&mut drawn);
    let stage = &drawn.state;
    for session in begun {
        let goes = Done::Sent(Command::WorkIn { session, directory: new.clone() });
        assert!(stage.done.contains(&goes), "{goes:?}");
    }
    assert!(stage.done.contains(&Done::Said(format!("Moved {old} to {new}"))));
    let stays = Done::Went(Place::Session(LIGHTHOUSE_COORDINATOR.into()));
    assert_eq!(stage.done.last(), Some(&stays), "the user stays in the conversation");
    assert_eq!(stage.store.projects.name(&new), "The tower");
    let kept = stage.part.kept();
    assert!(!kept.places.contains_key(&old) && kept.places.contains_key(&new) && kept.colors.contains_key(&new));
    assert_eq!(at, Some(0), "it stands first in the sample");
    assert_eq!(kept.shown(&[new.clone(), folder("Harbor")])[0], Item::Project(new), "and still does");
}

/// The folder was renamed, and the user opened it by its new name. What was said before stands there too.
#[test]
fn an_old_conversation_can_go_on_in_the_folder_of_its_project() {
    let home = folder("Lighthouse");
    let mut stage = project(Look::dark());
    let mut info = stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone();
    info.directory = "/work/before".into();
    stage.hear(Update::Session(Box::new(info)));
    stage.part.folders.insert("/work/before".into(), OnDisk::Gone);
    stage.part.folders.insert(home.clone(), OnDisk::There { git: true });
    let mut drawn = drawn(stage);
    click(&mut drawn, "work-in-project");
    let goes = Command::WorkIn { session: LIGHTHOUSE_COORDINATOR.into(), directory: home };
    assert_eq!(drawn.state.done.last(), Some(&Done::Sent(goes)));
}

/// The disk answers later than the letter is typed.
#[test]
fn folders_that_are_found_later_are_drawn_at_once() {
    let mut stage = start(Look::dark());
    let (told, hears) = std::sync::mpsc::channel();
    stage.part.attach(std::sync::Arc::new(move || _ = told.send(())));
    let mut drawn = drawn(stage);
    drawn.update(|s, tx| finder::open(s, Mode::Folder, tx));
    settle(&mut drawn);
    while hears.try_recv().is_ok() {}
    write(&mut drawn, concat!(env!("CARGO_MANIFEST_DIR"), "/sr"));
    // The pictures of the sample wake the window too.
    for _ in 0..100 {
        _ = hears.recv_timeout(std::time::Duration::from_millis(100));
        drawn.frame(1.0 / 60.0);
        if drawn.presented("found-0").is_some() {
            return;
        }
    }
    panic!("nothing was drawn: {}", words(&mut drawn));
}
