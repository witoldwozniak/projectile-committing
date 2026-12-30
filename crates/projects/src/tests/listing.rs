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
