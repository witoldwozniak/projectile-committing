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
        let mut drawn = drawn_in(crate::scenes::on(stage, List::Tasks), (1600.0, 4000.0));
        let listed = tasks.into_iter().filter(|(id, _)| drawn.presented(&format!("task-{id}")).is_some());
        let listed: Vec<String> = listed.map(|(_, goal)| goal).collect();
        drawn.update(|s, tx| shelf::open(s, List::Reports, tx));
        settle(&mut drawn);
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
    assert!(!words(&mut drawn).contains("has no Git"), "this folder is in a repository");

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
    let begins = Done::Sent(Command::StartGit { directory: path.clone() });
    assert!(!drawn.state.done.contains(&begins));
    click(&mut drawn, &format!("undo-no-git-{path}"));
    assert!(drawn.state.done.contains(&begins));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_project_whose_folder_is_gone_says_so_and_goes_on_in_the_new_one() {
    let (old, all) = (folder("Lighthouse"), Folders::new("moved", &["pier"]));
    let new = all.at("pier");
    let mut stage = crate::scenes::folder_gone(Look::dark());
    list::rename(&mut stage, &old, "The tower");
    list::add(&mut stage, &old);
    // The user isn't in the latest one.
    let of = stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone();
    let later = types::Session { id: "ses_later".into(), idle: Some(stage.now), created: stage.now, agent: None, ..of };
    stage.hear(Update::Session(Box::new(later)));
    assert_eq!(stage.store.conversations(&old)[0].id, "ses_later");
    let at = homes_of(&stage).iter().position(|home| *home == old);
    let begun: Vec<String> = stage.store.conversations(&old).iter().map(|info| info.id.clone()).collect();
    stage.settings.muted.insert(old.clone());
    let model = types::ModelChoice { provider: "garden".into(), id: "wide".into(), effort: None };
    stage.settings.project_models.insert(old.clone(), model.clone());
    // It worked in a folder of the project that isn't in the new place.
    let mut deeper = stage.store.session("ses_later").unwrap().clone();
    deeper.directory = format!("{old}/nowhere");
    stage.hear(Update::Session(Box::new(deeper)));
    assert!(!begun.is_empty());
    let mut drawn = drawn(stage);
    let said = words(&mut drawn);
    assert!(said.contains("can't be found, so agents can't work here"), "{said}");
    click(&mut drawn, "find-again");
    settle(&mut drawn);
    write(&mut drawn, &new);
    press(&mut drawn, Key::Enter, Mods::NONE);
    let moves = |s: &Window| s.done.iter().any(|done| matches!(done, Done::Sent(Command::WorkIn { .. })));
    let said = words(&mut drawn);
    assert!(said.contains(&format!("continue in {new} instead of {old}")) && !moves(&drawn.state), "{said}");
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert!(!moves(&drawn.state), "that was the same haste");
    settle(&mut drawn);
    press(&mut drawn, Key::Enter, Mods::NONE);
    settle(&mut drawn);
    let stage = &drawn.state;
    assert_eq!(stage.settings.muted, [new.clone()].into());
    assert_eq!(stage.settings.project_models, [(new.clone(), model)].into());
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
    assert!(!kept.added.contains_key(&old) && kept.added.contains_key(&new), "the old one doesn't come back");
    assert_eq!(at, Some(0), "it stands first in the sample");
    assert_eq!(kept.shown(&[new.clone(), folder("Harbor")])[0], Item::Project(new), "and still does");
}

/// Its agents would change the files of the other one, and nothing brings them back in one step.
#[test]
fn a_project_joins_another_one_only_after_a_question() {
    let all = Folders::new("joins", &["other/.git", "other/src", "pier"]);
    let mut drawn = drawn(crate::scenes::folder_gone(Look::dark()));
    let info = types::Session { id: "ses_other".into(), directory: all.at("other"), ..Default::default() };
    drawn.update(|s, _| s.hear(Update::Session(Box::new(info))));
    click(&mut drawn, "find-again");
    settle(&mut drawn);
    // A folder in it belongs to it too.
    write(&mut drawn, &all.at("other/src"));
    press(&mut drawn, Key::Enter, Mods::NONE);
    let said = words(&mut drawn);
    assert!(said.contains("is another project already") && said.contains("Move it there"), "{said}");
    settle(&mut drawn);
    // Another folder is another question.
    drawn.update(|s, _| finder::write(s, &all.at("pier")));
    drawn.frame(1.0 / 60.0);
    assert!(!words(&mut drawn).contains("Move it there"));
    press(&mut drawn, Key::Enter, Mods::NONE);
    let goes = |s: &Window| {
        let to = s.done.iter().find_map(|done| match done {
            Done::Sent(Command::WorkIn { directory, .. }) => Some(directory.clone()),
            _ => None,
        });
        to.filter(|_| s.part.finder.is_none())
    };
    assert_eq!(goes(&drawn.state), None);
    settle(&mut drawn);
    click(&mut drawn, "move-it");
    assert_eq!(goes(&drawn.state), Some(all.at("pier")));
}

/// The harness takes no conversation back to a folder that is gone, so whoever was wrong says where it is instead.
#[test]
fn a_move_to_the_wrong_folder_is_taken_back() {
    let there = types::Session { id: "ses_yard".into(), ..Default::default() };
    // Into an empty folder, and into another project.
    for joins in [false, true] {
        let all = Folders::new(&format!("back-{joins}"), &["yard", "pier"]);
        let (old, wrong, right) = (folder("Lighthouse"), all.at("yard"), all.at("pier"));
        let mut stage = crate::scenes::folder_gone(Look::dark());
        let ours: Vec<String> = stage.store.conversations(&old).iter().map(|info| info.id.clone()).collect();
        let colors = |s: &Window, home: &str| s.part.kept().colors.get(home).copied();
        if joins {
            let info = types::Session { directory: wrong.clone(), created: stage.now, ..there.clone() };
            stage.hear(Update::Session(Box::new(info)));
        }
        let mut drawn = drawn(stage);
        drawn.update(|s, _| list::rename(s, &old, "The tower"));
        let color = colors(&drawn.state, &old);
        let picks = |drawn: &mut Runtime<Window>, folder: &str| {
            settle(drawn);
            drawn.update(|s, _| finder::write(s, folder));
            press(drawn, Key::Enter, Mods::NONE);
            settle(drawn);
            let from = drawn.state.done.len();
            click(drawn, "move-it");
            let sent = drawn.state.done[from..].iter().filter_map(|done| match done {
                Done::Sent(Command::WorkIn { session, directory }) => Some((session.clone(), directory.clone())),
                _ => None,
            });
            let sent: Vec<(String, String)> = sent.collect();
            for (session, directory) in &sent {
                let info = drawn.state.store.session(session).unwrap().clone();
                let info = types::Session { directory: directory.clone(), project: None, ..info };
                drawn.update(|s, _| s.hear(Update::Session(Box::new(info.clone()))));
            }
            sent.into_iter().map(|(session, _)| session).collect::<std::collections::BTreeSet<_>>()
        };
        click(&mut drawn, "find-again");
        let first = picks(&mut drawn, &wrong);
        assert!(ours.iter().all(|id| first.contains(id)) && !first.contains("ses_yard"), "{first:?}");
        let name = drawn.state.store.projects.name(&wrong).to_owned();
        assert_eq!(name, if joins { "yard" } else { "The tower" }, "another project keeps its own name");
        click(&mut drawn, &format!("undo-moved-{wrong}"));
        settle(&mut drawn);
        let said = words(&mut drawn);
        assert!(said.contains(&format!("Nothing can go back to {old}")), "{said}");
        assert_eq!(picks(&mut drawn, &right), first, "the same go on, and nobody else");
        let s = &drawn.state;
        assert_eq!((s.store.projects.name(&right), colors(s, &right)), ("The tower", color));
        assert_eq!(s.store.conversations(&wrong).len(), usize::from(joins));
    }
}

/// When the first folder is there again, such as on a disk that is back, everything goes there at once.
#[test]
fn a_move_is_undone_at_once_when_the_first_folder_is_back() {
    let all = Folders::new("undone", &["first", "second"]);
    let mut stage = crate::scenes::folder_gone(Look::dark());
    let took = Some(vec![(LIGHTHOUSE_COORDINATOR.to_owned(), all.at("second"))]);
    let parts = vec![moves::Part { home: all.at("second"), rest: String::new(), took, away: false }];
    let back = moves::Move { from: all.at("first"), wrong: Some(all.at("second")), parts };
    moves::undo(&mut stage, &back, &mut Tx::default());
    let goes = Command::WorkIn { session: LIGHTHOUSE_COORDINATOR.into(), directory: all.at("first") };
    assert!(stage.done.contains(&Done::Sent(goes)), "{:?}", stage.done);
    // Only the last move can be undone: an earlier one would begin where the project isn't any more.
    let what = moves::of(&stage, &all.at("first"));
    moves::start(&mut stage, &what, &all.at("second"), &mut Tx::default());
    let mut drawn = drawn(stage);
    drawn.frame(1.0 / 60.0);
    let undoes = |folder: &str| drawn.presented(&format!("undo-moved-{}", all.at(folder))).is_some();
    assert_eq!((undoes("first"), undoes("second")), (false, true));
}

/// All that `done` moved: each conversation, and the folder where it goes.
fn sent_to(done: &[Done]) -> std::collections::BTreeMap<String, String> {
    let sent = done.iter().filter_map(|done| match done {
        Done::Sent(Command::WorkIn { session, directory }) => Some((session.clone(), directory.clone())),
        _ => None,
    });
    sent.collect()
}

/// The harness tells of conversations in these folders.
fn talks_in(stage: &mut Window, all: &[(&str, &str)]) {
    for (id, directory) in all {
        let info = types::Session { id: (*id).into(), directory: (*directory).into(), ..Default::default() };
        stage.hear(Update::Session(Box::new(info)));
    }
}

/// Whoever renames a folder may just open it by its new name. The harness counts the old channels to it then, but what
/// their agents may do stands under the old folder, and new channels would begin without it.
#[test]
fn a_renamed_folder_that_was_opened_gets_all_that_was_kept_for_the_old_one() {
    let (old, new) = (folder("Lighthouse"), "/work/beacon");
    // In an old channel, and in one that was begun in the new folder.
    for here in [LIGHTHOUSE_COORDINATOR, "ses_begun"] {
        let mut stage = crate::scenes::left_behind(Look::dark());
        stage.go(Place::Session(here.into()), &mut Tx::default());
        let ours: Vec<String> = stage.store.conversations(new).iter().map(|info| info.id.clone()).collect();
        assert!(!ours.is_empty() && stage.store.conversations(&old).is_empty());
        let what = moves::of(&stage, &old);
        let plan = moves::plan(&stage, &what, new);
        assert!(!plan.steps[0].joins, "nobody else works there");
        let went: Vec<&str> = plan.steps[0].goes.iter().map(|one| &*one.session).collect();
        assert!(ours.iter().all(|id| went.contains(&&**id)), "{went:?}");
        if here == "ses_begun" {
            let of = stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone();
            let info = types::Session { id: here.into(), directory: new.into(), ..of };
            stage.hear(Update::Session(Box::new(info)));
        }
        let mut drawn = drawn(stage);
        click(&mut drawn, "bring-here");
        settle(&mut drawn);
        let said = words(&mut drawn);
        assert!(said.contains(&format!("in {new} instead of {old}")), "{here}: {said}");
        assert!(sent_to(&drawn.state.done).is_empty(), "only after the question");
    }
    // A project that has nothing to do with it isn't told of it.
    let mut stage = crate::scenes::left_behind(Look::dark());
    let garden = stage.store.conversations("/work/garden")[0].id.clone();
    assert!(moves::folder_note(&stage, &garden).is_none());
    stage.part.rules.clear();
    // Whoever took the old one off the list doesn't want to hear of it.
    let mut stage = crate::scenes::left_behind(Look::dark());
    let begun = types::Session {
        id: "ses_begun".into(),
        directory: new.into(),
        ..stage.store.session(LIGHTHOUSE_COORDINATOR).unwrap().clone()
    };
    stage.hear(Update::Session(Box::new(begun)));
    assert!(moves::folder_note(&stage, "ses_begun").is_some());
    let mut there = crate::scenes::left_behind(Look::dark());
    there.kept = stage.kept.clone();
    let begun = stage.store.session("ses_begun").unwrap().clone();
    there.hear(Update::Session(Box::new(begun)));
    for here in ["ses_begun", LIGHTHOUSE_COORDINATOR] {
        there.place = Place::Session(here.into());
        let what = moves::of(&there, &old);
        let plan = moves::plan(&there, &what, new);
        moves::finish(&mut there, &plan, &mut Tx::default());
        assert_eq!(there.place, Place::Session(here.into()), "the user stays where they are");
    }
    // What stands there already stays apart, so that undoing it takes nothing away.
    let joins = |stage: &Window| moves::plan(stage, &moves::of(stage, &old), new).steps[0].joins;
    assert!(!joins(&stage));
    stage.part.rules.push(new.into());
    assert!(joins(&stage));
    stage.part.rules.pop();
    list::rename(&mut stage, new, "Beacon");
    assert!(joins(&stage));
    stage.go(Place::Session("ses_begun".into()), &mut Tx::default());
    let mut asks = drawn(stage);
    click(&mut asks, "old-is-deleted");
    let stage = asks.state;
    assert!(moves::folder_note(&stage, "ses_begun").is_none());
    // Once all of it is there, nothing is said any more.
    let mut stage = crate::scenes::left_behind(Look::dark());
    let what = moves::of(&stage, &old);
    moves::start(&mut stage, &what, new, &mut Tx::default());
    assert_eq!(stage.part.rules, [new]);
    for (id, directory) in sent_to(&stage.done) {
        let info = types::Session { directory, ..stage.store.session(&id).unwrap().clone() };
        stage.hear(Update::Session(Box::new(info)));
    }
    assert!(moves::folder_note(&stage, LIGHTHOUSE_COORDINATOR).is_none());
}

/// Each has rules of its own for its agents, and channels of its own.
#[test]
fn a_project_inside_of_another_one_goes_along_with_what_is_its_own() {
    let all = Folders::new("inside", &["pier/inner", "pier/deep", "garden", "quay/inner/src", "quay/deep"]);
    let [old, inner] = ["harbor", "harbor/inner"].map(|name| all.at(name));
    let mut stage = start(Look::dark());
    let source = format!("{inner}/src");
    talks_in(
        &mut stage,
        &[("ses_out", &old), ("ses_deep", &all.at("harbor/deep")), ("ses_in", &inner), ("ses_src", &source)],
    );
    stage.part.rules = vec![old.clone(), inner.clone()];
    let to = |stage: &Window, what: &moves::Move, name: &str| {
        let plan = moves::plan(stage, what, &all.at(name));
        plan.steps.into_iter().map(|step| (step.part.home, step.to)).collect::<Vec<_>>()
    };
    let what = moves::of(&stage, &old);
    let [pier, there] = ["pier", "pier/inner"].map(|name| all.at(name));
    assert_eq!(to(&stage, &what, "pier"), [(old.clone(), pier.clone()), (inner.clone(), there.clone())]);
    let plan = moves::plan(&stage, &what, &pier);
    assert!(moves::question(&stage, &plan).contains("With it goes what is inside: \u{201c}inner\u{201d}."));
    let plan = moves::plan(&stage, &what, &all.at("garden"));
    let asks = moves::question(&stage, &plan);
    assert!(asks.contains("Not there, and so not moved: \u{201c}inner\u{201d}."), "{asks}");
    assert!(asks.contains("Nothing can go back to the old folder"), "{asks}");
    // In a wrong folder there is no such project, so the inner one stays, and comes along to the right one.
    moves::start(&mut stage, &what, &all.at("garden"), &mut Tx::default());
    let goes = sent_to(&stage.done);
    let garden = all.at("garden");
    let wanted = [("ses_out".to_owned(), garden.clone()), ("ses_deep".to_owned(), garden.clone())];
    assert_eq!(goes, wanted.into());
    assert_eq!(stage.part.rules, [garden, inner]);
    let back = stage.part.notes.last_move().expect("it can be undone");
    stage.done.clear();
    moves::start(&mut stage, &back, &all.at("quay"), &mut Tx::default());
    let quay = |name: &str| all.at(&format!("quay{name}"));
    let wanted = [("ses_out", ""), ("ses_deep", "/deep"), ("ses_in", "/inner"), ("ses_src", "/inner/src")];
    assert_eq!(sent_to(&stage.done), wanted.map(|(id, name)| (id.to_owned(), quay(name))).into());
    assert_eq!(stage.part.rules, [quay(""), quay("/inner")]);
}

/// What is kept for the project never left its folder then, and only its channels are in the other one.
#[test]
fn a_project_that_joined_another_one_comes_back_when_its_folder_does() {
    // At once, and when the user picks it.
    for picks in [false, true] {
        let all = Folders::new(&format!("joined-{picks}"), &["garden/deep"]);
        let [old, garden] = ["harbor", "garden"].map(|name| all.at(name));
        let deep = format!("{old}/deep");
        let mut stage = start(Look::dark());
        talks_in(&mut stage, &[("ses_out", &old), ("ses_deep", &deep), ("ses_there", &garden)]);
        stage.part.rules = vec![old.clone()];
        let what = moves::of(&stage, &old);
        let plan = moves::plan(&stage, &what, &garden);
        assert!(plan.steps[0].joins);
        moves::finish(&mut stage, &plan, &mut Tx::default());
        assert_eq!(sent_to(&stage.done).len(), 2);
        let back = stage.part.notes.last_move().expect("it can be undone");
        stage.done.clear();
        if picks {
            moves::undo(&mut stage, &back, &mut Tx::default());
            assert!(sent_to(&stage.done).is_empty(), "the folder isn't there yet");
        }
        std::fs::create_dir_all(&deep).unwrap();
        if picks {
            finder::ask(&mut stage, &back, old.clone(), &mut Tx::default());
        } else {
            moves::undo(&mut stage, &back, &mut Tx::default());
        }
        let wanted = [("ses_out".to_owned(), old.clone()), ("ses_deep".to_owned(), deep)];
        assert_eq!(sent_to(&stage.done), wanted.into(), "{:?}", stage.done);
        assert_eq!(stage.part.rules, std::slice::from_ref(&old));
        assert!(stage.part.kept().added.contains_key(&old));
        assert_eq!(stage.part.notes.last_move(), None, "there is nothing to undo any more");
    }
}

/// The older ones come page by page, and nobody would find those that stayed in a folder that is gone.
#[test]
fn nothing_moves_before_all_channels_are_here() {
    let all = Folders::new("loads", &["pier"]);
    let mut stage = crate::scenes::folder_gone(Look::dark());
    let what = moves::of(&stage, &folder("Lighthouse"));
    stage.part.unlisted = true;
    moves::start(&mut stage, &what, &all.at("pier"), &mut Tx::default());
    assert!(sent_to(&stage.done).is_empty());
    assert!(matches!(stage.done.last(), Some(Done::Said(words)) if words.contains("still loading your channels")));
    stage.part.unlisted = false;
    moves::start(&mut stage, &what, &all.at("pier"), &mut Tx::default());
    assert!(!sent_to(&stage.done).is_empty());
}

/// Its own record and picture would be taken for those of another project.
#[test]
fn a_project_that_is_there_again_goes_nowhere() {
    let all = Folders::new("again", &["harbor"]);
    let mut stage = start(Look::dark());
    let home = all.at("harbor");
    talks_in(&mut stage, &[("ses_out", &home)]);
    let what = moves::of(&stage, &home);
    finder::ask(&mut stage, &what, home, &mut Tx::default());
    assert!(stage.part.finder.is_none() && sent_to(&stage.done).is_empty());
    assert!(matches!(stage.done.last(), Some(Done::Said(words)) if words.contains("nothing has to be moved")));
}

/// Folders on the disk for one test, gone with it.
struct Folders(std::path::PathBuf);

impl Folders {
    fn new(name: &str, folders: &[&str]) -> Folders {
        let all = std::env::temp_dir().join(format!("projectile-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&all).ok();
        folders.iter().for_each(|folder| std::fs::create_dir_all(all.join(folder)).unwrap());
        Folders(all.canonicalize().unwrap())
    }
    fn at(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Under both names it would be two projects.
#[cfg(unix)]
#[test]
fn a_folder_is_one_project_also_through_a_link() {
    let all = Folders::new("link", &["lamp"]);
    std::os::unix::fs::symlink(all.at("lamp"), all.at("link")).unwrap();
    let mut drawn = drawn(start(Look::dark()));
    drawn.update(|s, tx| finder::open(s, Mode::Folder, tx));
    settle(&mut drawn);
    write(&mut drawn, "li");
    drawn.update(|s, _| finder::offers(s, &[], &[&all.at("link")]));
    settle(&mut drawn);
    press(&mut drawn, Key::Enter, Mods::NONE);
    assert_eq!(drawn.state.done.last(), Some(&Done::Went(Place::New(all.at("lamp")))));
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

/// A task's worktree goes with it, and nobody is asked to look for that.
#[test]
fn a_thread_whose_worktree_is_gone_says_nothing_of_it() {
    let mut stage = project(Look::dark());
    let thread = stage.store.sessions().find(|info| info.parent.is_some()).unwrap().clone();
    let there = types::Session { directory: "/trees/done".into(), ..thread.clone() };
    stage.hear(Update::Session(Box::new(there)));
    stage.part.folders.insert("/trees/done".into(), OnDisk::Gone);
    assert!(folder_note(&stage, &thread.id).is_none());
}

#[test]
fn git_can_begin_later_from_the_menu() {
    for (is, has) in
        [(OnDisk::There { git: false }, true), (OnDisk::There { git: true }, false), (OnDisk::Unknown, false)]
    {
        let mut stage = start(Look::dark());
        stage.part.folders.insert("/work/garden".into(), is);
        let mut drawn = drawn(stage);
        let garden = menu::Of::Project("/work/garden".into());
        drawn.update(|s, tx| menu::open(s, garden, "project-/work/garden".into(), rune::Side::Right, tx));
        settle(&mut drawn);
        assert_eq!(drawn.presented("menu-start-git").is_some(), has, "{is:?}");
        if has {
            click(&mut drawn, "menu-start-git");
            assert_eq!(
                drawn.state.done.last(),
                Some(&Done::Sent(Command::StartGit { directory: "/work/garden".into() }))
            );
        }
    }
}

/// The answer goes to the folder that was clicked, and is said once.
#[test]
fn how_starting_git_ended_is_said_once() {
    let mut drawn = drawn(start(Look::dark()));
    let starts = |drawn: &mut Runtime<Window>| {
        drawn.update(|s, _| list::start_git(s, "/work/garden"));
        types::agents::Ticket(drawn.state.done.len() as u64)
    };
    let refused = |ticket| Update::Refused { ticket, why: types::Refusal::Failed("The disk is full.".into()) };
    let ticket = starts(&mut drawn);
    assert!(crate::shows_itself(&drawn.state, &refused(ticket)));
    drawn.update(|s, tx| crate::hear(s, &refused(ticket), tx));
    let why = "Git didn't start in \u{201c}Garden\u{201d}: The disk is full.";
    assert_eq!(drawn.state.done.last(), Some(&Done::Said(why.into())));
    assert!(!crate::shows_itself(&drawn.state, &refused(ticket)));
    assert!(!words(&mut drawn).contains("Git was started"));
    for place in [Place::Home, Place::Project("/work/garden".into())] {
        drawn.update(|s, tx| s.go(place.clone(), tx));
        let ticket = starts(&mut drawn);
        drawn.update(|s, tx| crate::hear(s, &Update::Done(ticket), tx));
        settle(&mut drawn);
        assert!(words(&mut drawn).contains("Git was started in \u{201c}Garden\u{201d}"), "{place:?}");
    }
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
