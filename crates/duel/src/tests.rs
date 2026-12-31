use host::{Done, Field, click, draw, words};
use look::Look;
use types::tracker::{self, Author, Change, Content, Duel, Happened, TaskState, Verdict};
use types::{Command, Refusal, Ticket, Update};

use crate::scenes::{
    self, NAMES, Window, answer, attempt, begin, choice, decide, decided, empty, hear, home, one, page, record, runs,
    session, state, suggest, through, waits,
};
use crate::table::{Score, scores};
use crate::{DuelHost, fields, start, take_field};

const SIZE: (f32, f32) = (1240.0, 1040.0);

fn no_name(shown: &str) {
    for name in NAMES {
        let first = name.split(' ').next().unwrap().to_lowercase();
        // The one line that says who takes part names them in the order of the alphabet.
        let rest: Vec<&str> = shown.lines().filter(|line| !line.starts_with("A duel between")).collect();
        assert!(!rest.join("\n").to_lowercase().contains(&first), "{first} stands in {rest:?}");
    }
}

/// Draws what was changed from outside, which Rune doesn't notice by itself.
fn look(drawn: &mut rune::Runtime<Window>) {
    for _ in 0..2 {
        drawn.update(crate::poll);
        drawn.frame(1.0 / 60.0);
    }
}

/// The user looks at what is there for long enough to have read it.
fn read(drawn: &mut rune::Runtime<Window>) {
    look(drawn);
    drawn.state.clock += 0.6;
}

fn saved(window: &Window) -> Vec<(String, Content, u64)> {
    let saved = window.done.iter().filter_map(|done| match done {
        Done::Saved(Change::Save { id, content, revision }) => Some((id.clone(), content.clone(), *revision)),
        _ => None,
    });
    saved.collect()
}

fn removed(window: &Window) -> Vec<String> {
    let removed = window.done.iter().filter_map(|done| match done {
        Done::Saved(Change::Remove { id, .. }) => Some(id.clone()),
        _ => None,
    });
    removed.collect()
}

fn choices(window: &Window) -> Vec<Verdict> {
    let duels = saved(window).into_iter().filter_map(|(_, content, _)| match content {
        Content::Duel(duel) => duel.choice,
        _ => None,
    });
    duels.collect()
}

#[test]
fn before_the_choice_no_view_names_a_model_and_after_it_all_do() {
    for scene in [runs, waits] {
        let mut drawn = draw(scene(Look::dark()), SIZE, one);
        let shown = words(&mut drawn);
        no_name(&shown);
        assert!(shown.contains("hidden until you choose"), "{shown}");
        for hidden in ["$", "took", "min"] {
            assert!(!shown.lines().any(|line| line.contains(hidden) && !line.contains("minutes")), "{hidden}: {shown}");
        }
        let mut drawn = draw(scene(Look::dark()), SIZE, page);
        no_name(&words(&mut drawn));
    }
    let shown = words(&mut draw(decided(Look::dark()), SIZE, one));
    for (name, time, cost) in [("Heron 2", "took 7 min", "$0.40"), ("Reed 4", "took 25 min", "$2.40")] {
        assert!(shown.contains(name) && shown.contains(time) && shown.contains(cost), "{name}: {shown}");
    }
}

#[test]
fn without_a_result_there_is_no_tie() {
    let offered = |ends: [TaskState; 3]| {
        let mut window = runs(Look::dark());
        ends.into_iter().enumerate().for_each(|(at, ends)| state(&mut window, "lamp", at, "Make it turn", ends));
        let drawn = draw(window, SIZE, one);
        ["duel-tie", "duel-none"].map(|key| drawn.find(key).is_some())
    };
    assert_eq!(offered([TaskState::Failed; 3]), [false, true]);
    assert_eq!(offered([TaskState::Failed, TaskState::Done, TaskState::Failed]), [true, true]);
}

/// The winner's task goes on after the choice. What it said as an attempt stays, and the rest stands for itself. The events of
/// that are made as the program for tasks makes them, in the name of the Worker and of the Coordinator.
#[test]
fn what_becomes_of_the_winner_is_said_apart_from_its_attempt() {
    use TaskState::{Done, Failed, NeedsUser, Working};
    let (worker, lead) = (crate::scenes::session("lamp", 0), "ses_coordinator".to_owned());
    let (chat, user) = ("ses_chat".to_owned(), "user".to_owned());
    let long = "Make the lamp turn once every ten seconds. ".repeat(9);
    type Says<'a> = Option<(&'a String, Happened)>;
    type Goes<'a> = &'a [(TaskState, Says<'a>)];
    let shown = |goal: &str, goes: Goes| {
        let mut window = decided(Look::dark());
        for (now, says) in goes {
            state(&mut window, "lamp", 0, goal, *now);
            if let Some((by, what)) = says {
                let cut: String = goal.chars().take(120).collect();
                let goal = if cut == goal { cut } else { format!("{}…", cut.trim_end()) };
                let text = format!("{goal}: The branch is protected.");
                crate::scenes::says_as(&mut window, by, "lamp", 0, *what, &text, None);
            }
        }
        let mut drawn = draw(window, SIZE, one);
        let shown = words(&mut drawn);
        assert_eq!(shown.matches("didn't finish").count(), 1, "only the second attempt failed: {goes:?}\n{shown}");
        assert_eq!(shown.matches("finished").count(), 2, "{goes:?}\n{shown}");
        (shown, drawn.find("duel-next").is_some())
    };
    let done = (Done, Some((&worker, Happened::Finished)));
    let review = "the work waits for the review and the merge.";
    let failed = "But its agent couldn't bring the work to the review: The branch is protected.";
    let cases: [(Goes, &str, bool); 11] = [
        (&[], "You chose A. Its work goes on to review.", false),
        (&[(Working, None)], "You chose A. Its agent prepares the work for the review now.", false),
        (&[(NeedsUser, None)], "prepares the work for the review and needs you.", true),
        (&[(Failed, Some((&worker, Happened::Failed)))], failed, true),
        (&[done], review, false),
        (&[done, (Done, Some((&lead, Happened::Merged)))], "You chose A. Its work is merged.", false),
        (
            &[done, (Done, Some((&lead, Happened::Merged))), (Done, Some((&lead, Happened::Undone)))],
            "taken back",
            false,
        ),
        // Every agent can write that, and only the Coordinator merges.
        (&[done, (Done, Some((&worker, Happened::Merged)))], review, false),
        (&[done, (Done, Some((&chat, Happened::Merged)))], review, false),
        (
            &[(Failed, Some((&user, Happened::Failed)))],
            "Then you stopped its agent, so the work isn't at the review.",
            true,
        ),
        (&[(Done, Some((&"ses_other".to_owned(), Happened::Finished)))], "Its work goes on to review.", false),
    ];
    for goal in ["Make the lamp turn", &long] {
        for (goes, wanted, leads) in cases {
            let (shown, next) = shown(goal, goes);
            assert!(shown.contains(wanted), "{wanted}: {shown}");
            assert_eq!(next, leads, "{wanted}");
        }
    }
}

/// Another attempt is picked while the question about the first one stands there.
#[test]
fn a_changed_mind_can_be_confirmed() {
    let mut drawn = draw(waits(Look::dark()), SIZE, one);
    read(&mut drawn);
    for best in ["duel-best-A", "duel-best-C"] {
        click(&mut drawn, best);
        look(&mut drawn);
    }
    click(&mut drawn, "duel-sure");
    assert_eq!(choices(&drawn.state), [], "it had just appeared");
    read(&mut drawn);
    click(&mut drawn, "duel-sure");
    assert_eq!(choices(&drawn.state), [Verdict::Winner(attempt("lamp", 2))]);
}

/// No note comes for it while the duel is on screen.
#[test]
fn an_attempt_that_needs_the_user_says_so_when_it_is_out_of_sight() {
    let mut drawn = draw(runs(Look::dark()), (620.0, 760.0), one);
    look(&mut drawn);
    let said = words(&mut drawn);
    assert!(said.contains("Go to attempt C needs you") && !said.contains("attempt A needs you"), "{said}");
}

#[test]
fn a_name_in_a_change_is_hidden_until_the_choice() {
    let window = waits(Look::dark());
    let crate::Changes::Here(state, _) = &window.part.state.changes[&attempt("lamp", 0)] else { panic!("not here") };
    let text = format!("{:?}", state.files());
    assert!(text.contains("Written by [hidden]") && !text.contains("Heron"), "{text}");
}

#[test]
fn after_the_choice_the_changes_are_read_again_with_all_names() {
    let mut drawn = draw(waits(Look::dark()), SIZE, one);
    decide(&mut drawn.state, "lamp", [1, 2, 0], Verdict::Tie);
    look(&mut drawn);
    answer(&mut drawn.state);
    let crate::Changes::Here(state, _) = &drawn.state.part.state.changes[&attempt("lamp", 0)] else {
        panic!("not here")
    };
    assert!(format!("{:?}", state.files()).contains("Written by Heron 2"));
    look(&mut drawn);
    let shown = words(&mut drawn);
    assert!(shown.contains("Written by Heron 2") && !shown.contains("Written by [hidden]"), "{shown}");
}

#[test]
fn what_one_attempt_did_is_shown_only_when_all_are_through() {
    let mut window = empty(Look::dark());
    begin(&mut window, "lamp", "Turn it", "bug", [0, 1, 2]);
    state(&mut window, "lamp", 1, "Turn it", TaskState::Done);
    window.part.state.seen.insert("duel_lamp".into());
    crate::poll(&mut window, &mut rune::Tx::default());
    assert_eq!(window.done, [], "asking for its changes would show that it is through");
    let mut drawn = draw(window, SIZE, one);
    let shown = words(&mut drawn);
    assert_eq!(shown.lines().filter(|line| *line == "working").count(), 3, "{shown}");
    assert!(drawn.find("duel-best-B").is_none() && drawn.find("duel-tie").is_none());
    through(&mut drawn.state, "lamp", "Turn it");
    look(&mut drawn);
    let asked = drawn.state.done.iter().filter(|done| matches!(done, Done::Sent(Command::Changes { .. }))).count();
    assert_eq!(asked, 3);
    answer(&mut drawn.state);
    look(&mut drawn);
    assert!(drawn.find("duel-best-A").is_some() && drawn.find("duel-best-C").is_some());
    assert!(drawn.find("duel-best-B").is_none(), "one that didn't finish can't win");
}

#[test]
fn a_choice_takes_two_clicks_that_were_meant_and_is_made_once() {
    let mut drawn = draw(waits(Look::dark()), SIZE, one);
    click(&mut drawn, "duel-best-A");
    look(&mut drawn);
    assert!(drawn.find("duel-sure").is_none(), "it had just appeared");
    read(&mut drawn);
    click(&mut drawn, "duel-best-A");
    look(&mut drawn);
    click(&mut drawn, "duel-sure");
    assert_eq!(choices(&drawn.state), [], "the question had just appeared");
    click(&mut drawn, "duel-back");
    look(&mut drawn);
    read(&mut drawn);
    click(&mut drawn, "duel-best-C");
    look(&mut drawn);
    read(&mut drawn);
    click(&mut drawn, "duel-sure");
    let winner = Verdict::Winner(attempt("lamp", 2));
    assert_eq!(choices(&drawn.state), std::slice::from_ref(&winner));
    let revision = drawn.state.store.records.get("duel_lamp").unwrap().revision;
    // Another click is made from the same revision with the same words, which the tracker takes once.
    click(&mut drawn, "duel-sure");
    assert!(saved(&drawn.state).iter().all(|(id, _, from)| id == "duel_lamp" && *from == revision));
    // The other window chose first.
    decide(&mut drawn.state, "lamp", [1, 2, 0], Verdict::Tie);
    let before = drawn.state.done.len();
    crate::choose(&mut drawn.state, "duel_lamp", winner);
    assert_eq!(drawn.state.done.len(), before, "a changed mind isn't offered after the names were shown");
    look(&mut drawn);
    for key in ["duel-sure", "duel-tie", "duel-best-A"] {
        assert!(drawn.find(key).is_none(), "{key}");
    }
}

/// Each click comes sooner than the half second after the one before, and none was meant for the question.
#[test]
fn many_clicks_in_a_row_choose_nobody() {
    let mut drawn = draw(waits(Look::dark()), SIZE, one);
    read(&mut drawn);
    click(&mut drawn, "duel-best-A");
    look(&mut drawn);
    for _ in 0..8 {
        drawn.state.clock += 0.2;
        click(&mut drawn, "duel-sure");
        look(&mut drawn);
    }
    assert_eq!(choices(&drawn.state), []);
    read(&mut drawn);
    click(&mut drawn, "duel-sure");
    assert_eq!(choices(&drawn.state).len(), 1);
}

#[test]
fn a_tie_and_none_are_choices_too() {
    for (key, verdict) in [("duel-tie", Verdict::Tie), ("duel-none", Verdict::None)] {
        let mut drawn = draw(waits(Look::dark()), SIZE, one);
        read(&mut drawn);
        click(&mut drawn, key);
        look(&mut drawn);
        read(&mut drawn);
        click(&mut drawn, "duel-sure");
        assert_eq!(choices(&drawn.state), [verdict]);
    }
    let mut drawn = draw(runs(Look::dark()), SIZE, one);
    read(&mut drawn);
    click(&mut drawn, "duel-give-up");
    look(&mut drawn);
    assert!(words(&mut drawn).contains("Whoever still works is stopped"));
}

#[test]
fn an_attempt_that_needs_the_user_says_what_it_needs() {
    let mut drawn = draw(runs(Look::dark()), SIZE, one);
    let shown = words(&mut drawn);
    assert!(shown.contains("cargo add gears") && shown.contains("Should the lamp also stop"), "{shown}");
    click(&mut drawn, "duel-request-per_1");
    assert_eq!(drawn.state.done.last(), Some(&Done::Went(host::Place::Request("per_1".into()))));
    // The answer goes to the agent as it was written, and names no model.
    let id = attempt("lamp", 2);
    drawn.state.part.state.answers.insert(id.clone(), rune::TextEdit::new("Yes, also then."));
    look(&mut drawn);
    click(&mut drawn, &format!("duel-send-{id}"));
    let Some(Done::Sent(Command::Send { session: to, prompt, .. })) = drawn.state.done.last() else { panic!() };
    assert_eq!((to, &*prompt.text, &prompt.model), (&session("lamp", 2), "Yes, also then.", &None));
    // It comes back when it didn't get there.
    let why = Refusal::Failed("The server is gone.".into());
    let lost = Update::NotSent {
        session: session("lamp", 2),
        message: prompt.id.clone(),
        text: prompt.text.clone(),
        files: Vec::new(),
        why,
    };
    hear(&mut drawn.state, lost);
    look(&mut drawn);
    assert_eq!(drawn.state.part.state.answers[&id].text, "Yes, also then.");
    assert!(words(&mut drawn).contains("It didn't work. The reason is hidden until you have chosen"));
}

#[test]
fn a_used_up_limit_is_said_without_which_one_it_is() {
    let mut window = runs(Look::dark());
    let used_up = types::UsedUp { provider: "meadow".into(), limit: Some("Week".into()), renews: Some(9) };
    let halted = Some(types::Halted { why: types::Halt::UsedUp(used_up), until: None });
    let raw = types::Session {
        id: session("lamp", 2),
        directory: "/trees/lamp/2".into(),
        model: Some(choice(2)),
        halted,
        ..types::Session::default()
    };
    hear(&mut window, Update::Session(Box::new(raw)));
    let mut drawn = draw(window, SIZE, one);
    let shown = words(&mut drawn);
    assert!(shown.contains("refuses to go on now") && !shown.to_lowercase().contains("meadow"), "{shown}");
    read(&mut drawn);
    click(&mut drawn, &format!("duel-again-{}", attempt("lamp", 2)));
    let go_on = Command::GoOn { session: session("lamp", 2), model: None, at: None };
    assert_eq!(drawn.state.done.last(), Some(&Done::Sent(go_on)));
    let ticket = Ticket(drawn.state.done.len() as u64);
    let go_on = Command::GoOn { session: session("lamp", 2), model: None, at: None };
    drawn.state.part.blind.asked(ticket, &go_on);
    hear(&mut drawn.state, Update::Refused { ticket, why: Refusal::Failed("Not now.".into()) });
    look(&mut drawn);
    assert!(words(&mut drawn).contains("It didn't work. The reason is hidden until you have chosen"));
    click(&mut drawn, &format!("duel-stop-{}", attempt("lamp", 2)));
    let [.., (_, Content::Event(event), 0), (id, Content::Task(task), _)] = &saved(&drawn.state)[..] else { panic!() };
    assert_eq!((&event.who, event.what), (&Author::User, Happened::Failed), "the user's word comes first");
    assert_eq!((id, task.state), (&attempt("lamp", 2), TaskState::Failed));
    assert!(task.session.is_some());
}

#[test]
fn a_duel_starts_only_with_its_button_which_says_what_it_uses_up() {
    let mut window = empty(Look::dark());
    suggest(&mut window);
    let mut drawn = draw(window, SIZE, page);
    let shown = words(&mut drawn);
    assert!(shown.contains("Nothing has started"), "{shown}");
    click(&mut drawn, "duel-see-duel_bell");
    look(&mut drawn);
    assert_eq!(saved(&drawn.state), []);
    let shown = words(&mut drawn);
    for part in
        ["2 times", "The Pond for Heron 2 and Wagtail 3", "38% of \"5 hours\" is left and 69% of \"Week\" is left"]
    {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    click(&mut drawn, "duel-model-meadow/reed-4");
    look(&mut drawn);
    let shown = words(&mut drawn);
    assert!(shown.contains("3 times") && shown.contains("Meadow for Reed 4: paid by use"), "{shown}");
    click(&mut drawn, "duel-begin");
    assert_eq!(saved(&drawn.state), [], "the dialog had just appeared");
    read(&mut drawn);
    click(&mut drawn, "duel-begin");
    assert_eq!(saved(&drawn.state).len(), 1, "its tasks wait until the tracker has taken the duel");
    click(&mut drawn, "duel-begin");
    assert_eq!(saved(&drawn.state).len(), 1);
    assert_eq!(removed(&drawn.state), [""; 0]);
    drawn.update(|s, tx| {
        let ticket = last(s);
        crate::hear_tracker(s, &tracker::Update::Done(ticket));
        crate::poll(s, tx);
    });
    let saved = saved(&drawn.state);
    let [
        (duel_id, Content::Duel(duel), 0),
        (given_id, Content::Task(given), 0),
        attempts @ ..,
        (_, Content::Event(event), 0),
    ] = &saved[..]
    else {
        panic!("{saved:?}")
    };
    assert_eq!((given_id, &event.who, &event.task), (&duel.task, &Author::User, &Some(duel.task.clone())));
    assert_eq!((duel.choice.as_ref(), given.model.as_ref()), (None, None));
    assert_eq!(attempts.iter().map(|(id, ..)| id).collect::<Vec<_>>(), duel.attempts.iter().collect::<Vec<_>>());
    let mut models = Vec::new();
    for (id, content, _) in attempts {
        let Content::Task(task) = content else { panic!() };
        // Each gets exactly what was given, with the rights that the user saw.
        let same = types::tracker::Task { model: None, ..(**task).clone() };
        assert_eq!(same, **given);
        // The suggestion asks to change files freely, and nobody knows that the project's Coordinator may.
        assert_eq!(task.permissions, None);
        let model = task.model.clone().unwrap();
        assert!(!id.contains(&model.id));
        models.push(model.id);
    }
    models.sort();
    assert_eq!(models, ["heron-2", "reed-4", "wagtail-3"]);
    assert_eq!(removed(&drawn.state), ["task_bell_0", "task_bell_1", "task_bell", "duel_bell"]);
    assert_eq!(drawn.state.part.opened, std::slice::from_ref(duel_id));
}

/// The ticket of what was sent last.
fn last(window: &Window) -> types::Ticket {
    types::Ticket(window.done.len() as u64)
}

/// A window of its own in which the suggestion was just started, also with Reed 4 when it is `more`.
fn started(more: bool) -> rune::Runtime<Window> {
    let mut window = empty(Look::dark());
    suggest(&mut window);
    start::from_suggestion(&mut window, "duel_bell");
    let mut drawn = draw(window, SIZE, page);
    if more {
        click(&mut drawn, "duel-model-meadow/reed-4");
    }
    read(&mut drawn);
    click(&mut drawn, "duel-begin");
    drawn
}

#[test]
fn two_windows_that_start_the_same_suggestion_make_one_duel() {
    let first = started(false);
    let mut other = started(true);
    let ids = |drawn: &rune::Runtime<Window>| saved(&drawn.state).into_iter().map(|(id, ..)| id).collect::<Vec<_>>();
    assert_eq!(ids(&other), ids(&first), "the tracker takes each id once");
    assert_eq!(ids(&other).len(), 1);
    other.update(|s, _| {
        let ticket = last(s);
        let (_, content, _) = saved(s).remove(0);
        record(s, &ids_of(s)[0], Author::User, content);
        let why = types::Refusal::Failed("It was changed since.".into());
        crate::hear_tracker(s, &tracker::Update::Refused { ticket, why });
    });
    look(&mut other);
    // Neither a task that would run by itself, nor a word that something began.
    assert_eq!((ids(&other).len(), removed(&other.state)), (1, Vec::new()));
    let shown = words(&mut other);
    assert!(shown.contains("It was started already, maybe in another window. Nothing more was started."), "{shown}");
    assert_eq!(other.state.part.opened, [""; 0]);
}

fn ids_of(window: &Window) -> Vec<String> {
    saved(window).into_iter().map(|(id, ..)| id).collect()
}

#[test]
fn a_duel_that_the_tracker_refuses_starts_nothing_and_can_be_tried_again() {
    let mut drawn = started(false);
    drawn.update(|s, _| {
        let ticket = last(s);
        let why = types::Refusal::Failed("Its disk is full.".into());
        crate::hear_tracker(s, &tracker::Update::Refused { ticket, why });
    });
    look(&mut drawn);
    let shown = words(&mut drawn);
    assert!(shown.contains("so nothing was started. Its disk is full."), "{shown}");
    click(&mut drawn, "duel-begin");
    assert_eq!(saved(&drawn.state).len(), 2, "the duel's record alone, twice");
}

#[test]
fn nobody_can_work_out_whose_an_attempt_is_from_the_ids() {
    let mut seen = std::collections::BTreeSet::new();
    let mut lots = std::collections::BTreeSet::new();
    for _ in 0..40 {
        let mut drawn = started(false);
        drawn.update(|s, _| {
            let ticket = last(s);
            crate::hear_tracker(s, &tracker::Update::Done(ticket));
        });
        let all = saved(&drawn.state);
        let Content::Duel(duel) = &all[0].1 else { panic!() };
        for id in duel.attempts.iter().chain([&duel.task]) {
            assert!(seen.insert(id.clone()), "each start draws new ids");
        }
        let of = |id: &String| match &all.iter().find(|(other, ..)| other == id).unwrap().1 {
            Content::Task(task) => task.model.clone().unwrap().id,
            _ => panic!(),
        };
        lots.insert(duel.attempts.iter().map(of).collect::<Vec<_>>());
    }
    assert_eq!(lots.len(), 2, "either one can be A");
}

/// The dialog with a suggestion for which an agent asked for the rights `asked`, while the project's Coordinator `has` others.
fn opens(asked: types::agents::PermissionMode, has: Option<types::agents::PermissionMode>) -> rune::Runtime<Window> {
    let mut window = empty(Look::dark());
    let talk = types::Session {
        id: "ses_coordinator".into(),
        project: Some("p".into()),
        directory: crate::scenes::HOME.into(),
        agent: Some("coordinator".into()),
        permissions: has,
        ..types::Session::default()
    };
    crate::scenes::hear(&mut window, Update::Session(Box::new(talk)));
    suggest(&mut window);
    for id in ["task_bell", "task_bell_0", "task_bell_1"] {
        let Some(Content::Task(task)) = window.store.records.get(id).map(|record| record.content.clone()) else {
            panic!()
        };
        let task = types::tracker::Task { permissions: Some(asked), ..*task };
        record(&mut window, id, Author::Agent("ses_coordinator".into()), Content::Task(Box::new(task)));
    }
    start::from_suggestion(&mut window, "duel_bell");
    // As small as a window gets, where the rest of the form has to be scrolled to.
    draw(window, (1280.0, 720.0), page)
}

#[test]
fn rights_stand_above_the_button_and_an_agent_presets_no_more_than_the_coordinator_has() {
    use types::agents::PermissionMode::*;
    for (asked, has, set) in [
        (FullAccess, Some(AskFirst), None),
        (FullAccess, Some(AcceptEdits), None),
        (FullAccess, None, None),
        (AcceptEdits, Some(AcceptEdits), Some(AcceptEdits)),
        (FullAccess, Some(FullAccess), Some(FullAccess)),
        (AskFirst, None, Some(AskFirst)),
    ] {
        let mut drawn = opens(asked, has);
        read(&mut drawn);
        let rect = |key: &str| {
            let is = |element: &rune::ElementInfo| element.key.as_deref() == Some(key);
            drawn.elements().into_iter().find(is).unwrap_or_else(|| panic!("{key} isn't drawn")).rect
        };
        let ([_, may, _, high], [_, button, _, low]) = (rect("duel-may"), rect("duel-begin"));
        assert!(may > 0.0 && may + high <= button && button + low <= 720.0, "{may} {high} {button} {low}");
        let shown = words(&mut drawn);
        assert_eq!(shown.contains("so it isn't set"), set.is_none(), "{asked:?} {has:?}: {shown}");
        click(&mut drawn, "duel-begin");
        drawn.update(|s, _| {
            let ticket = last(s);
            crate::hear_tracker(s, &tracker::Update::Done(ticket));
        });
        let Content::Task(task) = saved(&drawn.state).remove(1).1 else { panic!() };
        assert_eq!(task.permissions, set, "{asked:?} {has:?}");
    }
}

#[test]
fn nobody_speaks_for_an_attempt() {
    let mut window = waits(Look::dark());
    let forged = types::tracker::Event {
        project: "project_lighthouse".into(),
        task: Some(attempt("lamp", 0)),
        who: Author::Agent(crate::scenes::session("lamp", 0)),
        what: types::tracker::Happened::Finished,
        text: "Forged.".into(),
        why: None,
        asks: None,
        leads_to: None,
        at: 1,
    };
    record(&mut window, "event_forged", Author::Agent("ses_stranger".into()), Content::Event(forged));
    let shown = words(&mut draw(window, SIZE, one));
    assert!(!shown.contains("Forged") && shown.contains("The lamp turns once every ten seconds."), "{shown}");
}

#[test]
fn a_duel_that_is_only_partly_there_says_so_and_can_be_taken_away() {
    let mut window = empty(Look::dark());
    let duel = Duel {
        project: "project_lighthouse".into(),
        task: "task_gone".into(),
        attempts: vec!["task_gone_0".into(), "task_gone_1".into()],
        kind_of_work: "bug".into(),
        choice: None,
    };
    record(&mut window, "duel_gone", Author::User, Content::Duel(duel));
    let mut drawn = draw(window, SIZE, page);
    look(&mut drawn);
    let shown = words(&mut drawn);
    assert!(shown.contains("An incomplete duel"), "{shown}");
    read(&mut drawn);
    click(&mut drawn, "duel-away-duel_gone");
    assert_eq!(removed(&drawn.state), ["duel_gone"]);
}

#[test]
fn a_suggestion_can_be_waved_away() {
    let mut window = empty(Look::dark());
    suggest(&mut window);
    let mut drawn = draw(window, SIZE, page);
    click(&mut drawn, "duel-no-duel_bell");
    assert_eq!(removed(&drawn.state), [""; 0], "it had just appeared");
    read(&mut drawn);
    click(&mut drawn, "duel-no-duel_bell");
    assert_eq!(removed(&drawn.state).len(), 4);
}

#[test]
fn the_table_counts_wins_ties_and_none_and_says_when_that_means_little() {
    let window = home(Look::dark());
    let (all, unknown) = scores(&window, None);
    let score = |won, tied, lost, none| Score { duels: won + tied + lost + none, won, tied, lost, none };
    assert_eq!(unknown, 0);
    let wanted = [(0, score(2, 1, 1, 1)), (2, score(0, 1, 3, 1)), (1, score(1, 1, 2, 1))];
    assert_eq!(all, wanted.map(|(at, score)| (choice(at), score)), "by their names, whoever won most");
    let (bugs, _) = scores(&window, Some("bug"));
    assert_eq!(bugs[0], (choice(0), score(2, 0, 0, 0)));
    assert_eq!(crate::won(&window, &choice(0)).as_deref(), Some("won 2 of 5 duels, which isn't much"));
    assert_eq!(crate::won(&window, &types::ModelChoice::default()), None);
    let shown = words(&mut draw(window, SIZE, page));
    assert!(shown.contains("Based on only 5 duels."), "{shown}");
    for word in ["best", "winner", "recommend"] {
        assert!(!shown.to_lowercase().replace("no winner", "").contains(word), "{word}: {shown}");
    }
}

/// The program for tasks (`team/config/tasks/duels.ts`) says it, and events that were saved before keep its older words.
#[test]
fn what_became_of_the_copies_is_said_in_the_old_words_and_in_the_new() {
    for copy in ["The separate copy", "The worktree"] {
        let mut window = decided(Look::dark());
        let text = format!("{copy} of attempt B stays for now");
        scenes::says(&mut window, "lamp", 1, Happened::Decided, &text, Some("Something in it isn't committed"));
        let shown = words(&mut draw(window, SIZE, one));
        assert!(shown.contains(&format!("{text}. Something in it isn't committed")), "{shown}");
        assert!(!shown.contains("are kept for a week"), "{shown}");
    }
}

#[test]
fn a_duel_whose_models_nobody_knows_and_one_that_an_agent_decided_are_not_counted() {
    let mut window = empty(Look::dark());
    begin(&mut window, "lamp", "Turn it", "bug", [0, 1, 2]);
    let Some(Content::Duel(duel)) = window.store.records.get("duel_lamp").map(|record| record.content.clone()) else {
        panic!()
    };
    let choice = Some(Verdict::Tie);
    let lost = types::tracker::Duel { choice: choice.clone(), ..duel.clone() };
    scenes::record(&mut window, "duel_lamp", Author::User, Content::Duel(lost));
    let forged = types::tracker::Duel { choice, ..duel };
    scenes::record(&mut window, "duel_forged", Author::Agent("ses_x".into()), Content::Duel(forged));
    assert_eq!(scores(&window, None), (Vec::new(), 1));
    assert!(!window.duels().table);
}

#[test]
fn an_agents_duel_that_names_a_strangers_task_takes_nothing_away() {
    let mut window = empty(Look::dark());
    suggest(&mut window);
    // The user's own task, which waits for them.
    let Some(Content::Task(task)) = window.store.records.get("task_bell").map(|record| record.content.clone()) else {
        panic!()
    };
    let task = types::tracker::Task { state: TaskState::NeedsUser, ..*task };
    scenes::record(&mut window, "task_users", Author::User, Content::Task(Box::new(task)));
    let Some(Content::Duel(duel)) = window.store.records.get("duel_bell").map(|record| record.content.clone()) else {
        panic!()
    };
    let duel = types::tracker::Duel { attempts: vec!["task_bell_0".into(), "task_users".into()], ..duel };
    scenes::record(&mut window, "duel_bell", Author::Agent("ses_coordinator".into()), Content::Duel(duel));
    assert!(!types::blind::parts(&window.store.records).contains_key("task_users"));
    assert_eq!(window.part.blind.role("task_users"), None);
    let mut drawn = draw(window, SIZE, page);
    assert!(!words(&mut drawn).contains("suggests"), "it isn't a whole suggestion");
    crate::list::remove(&mut drawn.state, "duel_bell");
    assert_eq!(removed(&drawn.state), ["task_bell_0", "task_bell", "duel_bell"], "the user's task stays");
}

#[test]
fn cancel_takes_a_start_back_that_is_on_its_way() {
    for escape in [false, true] {
        let mut drawn = started(false);
        if escape {
            drawn.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
            drawn.frame(1.0 / 60.0);
        } else {
            click(&mut drawn, "duel-cancel");
        }
        let ticket = last(&drawn.state);
        // The dialog is open again when the answer comes, and stays.
        drawn.update(|s, tx| {
            start::from_suggestion(s, "duel_bell");
            let (id, content, _) = saved(s).remove(0);
            record(s, &id, Author::User, content);
            crate::hear_tracker(s, &tracker::Update::Done(ticket));
            crate::poll(s, tx);
        });
        let id = ids_of(&drawn.state).remove(0);
        assert_eq!((saved(&drawn.state).len(), removed(&drawn.state)), (1, vec![id.clone()]), "{escape}");
        assert_eq!(drawn.state.part.opened, [""; 0]);
        // And it can be started after all, on top of the removal.
        drawn.update(|s, _| {
            let gone = tracker::Update::Removed { id: id.clone(), revision: 900 };
            s.store.records.apply(gone);
        });
        read(&mut drawn);
        click(&mut drawn, "duel-begin");
        let (again, _, revision) = saved(&drawn.state).pop().unwrap();
        assert_eq!((again, revision), (id, 900));
    }
}

#[test]
fn a_refusal_that_comes_before_the_other_windows_record_says_the_same() {
    let mut drawn = started(false);
    drawn.update(|s, _| {
        let (ticket, why) = (last(s), Refusal::Changed("It was changed since.".into()));
        crate::hear_tracker(s, &tracker::Update::Refused { ticket, why });
    });
    look(&mut drawn);
    assert!(words(&mut drawn).contains("It was started already, maybe in another window."));
}

#[test]
fn a_second_press_before_the_next_frame_finds_nothing_and_ends_nothing() {
    for key in ["duel-model-meadow/reed-4", "duel-mode-1", "duel-kind-tests", "duel-begin", "duel-goal"] {
        let mut window = empty(Look::dark());
        suggest(&mut window);
        start::from_suggestion(&mut window, "duel_bell");
        let mut drawn = draw(window, SIZE, page);
        read(&mut drawn);
        for key in ["duel-cancel", key] {
            let (x, y) = drawn.find(key).unwrap_or_else(|| panic!("{key} is drawn"));
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
        }
        drawn.key(rune::KeyEvent { key: rune::Key::Text("x".into()), mods: rune::Mods::NONE });
        drawn.frame(1.0 / 60.0);
        assert_eq!(saved(&drawn.state), [], "{key}");
    }
}

/// The key of what has the keyboard.
fn has_keyboard(drawn: &rune::Runtime<Window>) -> String {
    let on = drawn.elements().into_iter().find(|one| one.focused && !one.exiting);
    on.and_then(|one| one.key).unwrap_or_default().to_string()
}

fn goes_to(drawn: &mut rune::Runtime<Window>, button: &str) {
    let to = button.to_owned();
    drawn.update(move |_, tx| tx.focus(to, true));
    look(drawn);
    assert_eq!(has_keyboard(drawn), button);
}

/// Presses a key and lets it go, and waits until nothing moves any more.
fn press(drawn: &mut rune::Runtime<Window>, key: rune::Key, mods: rune::Mods) {
    drawn.key(rune::KeyEvent { key: key.clone(), mods });
    drawn.key_up(rune::KeyEvent { key, mods });
    look(drawn);
    for _ in 0..40 {
        drawn.frame(1.0 / 60.0);
    }
}

fn space(drawn: &mut rune::Runtime<Window>) {
    press(drawn, rune::Key::Text(" ".into()), rune::Mods::NONE);
}

#[test]
fn a_question_has_the_keyboard_on_back_and_back_gives_it_to_the_button_that_asked() {
    type Scene = fn(Look) -> Window;
    let all: [(Scene, &str); 4] =
        [(waits, "duel-tie"), (waits, "duel-none"), (waits, "duel-best-C"), (runs, "duel-give-up")];
    for (scene, button) in all {
        let mut drawn = draw(scene(Look::dark()), SIZE, one);
        read(&mut drawn);
        goes_to(&mut drawn, button);
        space(&mut drawn);
        assert_eq!(has_keyboard(&drawn), "duel-back", "{button}");
        drawn.state.clock += 0.6;
        space(&mut drawn);
        assert_eq!((has_keyboard(&drawn).as_str(), choices(&drawn.state)), (button, vec![]));
        drawn.state.clock += 0.6;
        space(&mut drawn);
        drawn.state.clock += 0.6;
        press(&mut drawn, rune::Key::Tab, rune::Mods::NONE);
        assert_eq!(has_keyboard(&drawn), "duel-sure");
        space(&mut drawn);
        assert_eq!(choices(&drawn.state).len(), 1, "{button}");
    }
}

/// As large as a window of 1200 by 800 is with everything at 150 % and at 200 %, a wide one of 720, and between them.
const SIZES: [(f32, f32); 6] =
    [(800.0, 533.0), (600.0, 400.0), (640.0, 360.0), (1280.0, 720.0), (800.0, 640.0), (900.0, 470.0)];

/// What has the keyboard, and whether the dialog shows all of it.
fn on(drawn: &rune::Runtime<Window>) -> (String, bool) {
    let all = drawn.elements();
    let on = all.iter().find(|one| one.focused && !one.exiting).expect("the dialog keeps the keyboard");
    // What is focused in a field is its whole text, also the lines that the field doesn't show.
    let field = ["duel-goal", "duel-check"].into_iter().find(|field| on.path.contains(field));
    let key = |key: &str| all.iter().find(|one| one.key.as_deref() == Some(key)).expect("it is there");
    let [_, top, _, high] = field.map_or(on, key).rect;
    let [_, from, _, room] = key("duel-form").rect;
    let is_shown = !on.path.contains("duel-form") || (top >= from - 0.5 && top + high <= from + room + 0.5);
    (on.path.to_string(), is_shown)
}

/// The dialog with a suggestion, in a project with many models of several providers.
fn suggested(size: (f32, f32)) -> rune::Runtime<Window> {
    let mut drawn = draw(empty(Look::dark()), size, page);
    suggest(&mut drawn.state);
    scenes::more_models(&mut drawn.state);
    drawn.update(|s, _| start::from_suggestion(s, "duel_bell"));
    look(&mut drawn);
    (0..40).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    drawn
}

#[test]
fn whatever_has_the_keyboard_in_the_dialog_is_in_sight() {
    let shift = rune::Mods { shift: true, ..rune::Mods::NONE };
    for size in SIZES {
        let mut drawn = suggested(size);
        // Longer than the field gets.
        change(&mut drawn, |form| {
            form.goal = rune::TextEdit::new("Look there\n".repeat(12).trim_end());
            form.check = form.goal.clone();
        });
        let mut seen = std::collections::BTreeSet::new();
        for mods in std::iter::repeat_n(rune::Mods::NONE, 45).chain(std::iter::repeat_n(shift, 45)) {
            press(&mut drawn, rune::Key::Tab, mods);
            let (path, is_shown) = on(&drawn);
            assert!(is_shown, "{path} at {size:?}");
            // What it uses up stands below, and takes more room with each provider.
            if path.contains("duel-model-") && !path.contains("effort") {
                for _ in 0..if mods == shift { 1 } else { 2 } {
                    space(&mut drawn);
                    let (after, is_shown) = on(&drawn);
                    assert!(is_shown && after == path, "{path} after it was picked at {size:?}");
                }
            }
            seen.insert(path);
        }
        for part in ["duel-goal", "duel-check", "duel-kind-bug", "duel-model-", "-effort", "duel-mode-3", "duel-begin"]
        {
            assert!(seen.iter().any(|path| path.contains(part)), "{part}: {seen:#?}");
        }

        // Also when the wheel scrolled the form away under it.
        goes_to(&mut drawn, "duel-model-pond/heron-2");
        let form = drawn.elements().into_iter().find(|one| one.key.as_deref() == Some("duel-form")).unwrap();
        let [x, y, ..] = form.rect;
        drawn.wheel(x + 5.0, y + 5.0, 2000.0);
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        press(&mut drawn, rune::Key::Tab, rune::Mods::NONE);
        assert!(on(&drawn).1, "at {size:?}");
    }
}

#[test]
fn whoever_opens_the_dialog_writes_what_to_do_and_sees_it() {
    for size in SIZES {
        let mut drawn = suggested(size);
        for again in [None, Some("with a key"), Some("with the mouse")] {
            if let Some(how) = again {
                goes_to_field(&mut drawn, "duel-kind");
                match how {
                    "with a key" => press(&mut drawn, rune::Key::Escape, rune::Mods::NONE),
                    _ => click(&mut drawn, "duel-cancel"),
                }
                drawn.update(|s, _| start::from_suggestion(s, "duel_bell"));
                look(&mut drawn);
                (0..40).for_each(|_| _ = drawn.frame(1.0 / 60.0));
            }
            let (path, is_shown) = on(&drawn);
            assert!(path.contains("duel-goal") && is_shown, "{path} at {size:?}, again: {again:?}");
            press(&mut drawn, rune::Key::Text("!".into()), rune::Mods::NONE);
            let form = drawn.state.part.state.start.as_ref().unwrap();
            assert!(
                form.goal.text.ends_with('!') && form.kind_of_work() == "bug",
                "{} | {}",
                form.goal.text,
                form.kind.text
            );
        }
    }
}

/// The rights stand at its end.
#[test]
fn all_that_a_duel_uses_up_can_be_read_with_the_keyboard() {
    for (size, fits) in [((640.0, 360.0), false), ((600.0, 400.0), false), (SIZE, true)] {
        let mut drawn = suggested(size);
        for model in ["meadow/reed-4", "brook-0/minnow-0", "brook-1/minnow-3", "brook-2/minnow-6"] {
            goes_to(&mut drawn, &format!("duel-model-{model}"));
            space(&mut drawn);
        }
        let place = |drawn: &rune::Runtime<Window>, key: &str| {
            let all = drawn.elements();
            all.iter().find(|one| one.key.as_deref() == Some(key)).expect("it is there").rect
        };
        let is_read = |drawn: &rune::Runtime<Window>| {
            let ([_, top, _, high], [_, from, _, room]) = (place(drawn, "duel-may"), place(drawn, "duel-uses"));
            top >= from - 0.5 && top + high <= from + room + 0.5
        };
        assert_eq!(is_read(&drawn), fits, "{size:?}");
        let [_, top, _, high] = place(&drawn, "duel-begin");
        assert!(top + high <= size.1, "{size:?}");
        let there = (0..45).any(|_| {
            press(&mut drawn, rune::Key::Tab, rune::Mods::NONE);
            has_keyboard(&drawn) == "duel-uses"
        });
        assert!(there);
        (0..10).for_each(|_| press(&mut drawn, rune::Key::Down, rune::Mods::NONE));
        assert!(is_read(&drawn), "{size:?}");
    }
}

#[test]
fn a_duel_starts_with_two_models_at_least_and_says_so() {
    let mut drawn = draw(home(Look::dark()), SIZE, page);
    drawn.update(start::open);
    look(&mut drawn);
    change(&mut drawn, |form| (form.goal, form.kind) = (rune::TextEdit::new("Paint"), rune::TextEdit::new("bug")));
    for (model, words, starts) in [
        ("", "Start", false),
        ("duel-model-pond/heron-2", "Start", false),
        ("duel-model-pond/wagtail-3", "Start 2 attempts", true),
        ("duel-model-meadow/reed-4", "Start 3 attempts", true),
    ] {
        if !model.is_empty() {
            goes_to(&mut drawn, model);
            space(&mut drawn);
        }
        let shown = shown(&mut drawn);
        assert!(shown.lines().any(|line| line == words), "{words}: {shown}");
        assert_eq!(!shown.contains("Pick at least two models."), starts, "{shown}");
        read(&mut drawn);
        if !starts {
            click(&mut drawn, "duel-begin");
            assert_eq!(saved(&drawn.state), []);
        }
    }
}

/// It was the one thing that kept a duel from starting without saying what it is for.
#[test]
fn the_kind_of_work_can_be_left_as_it_is() {
    let mut drawn = draw(empty(Look::dark()), SIZE, page);
    drawn.update(crate::open_start);
    read(&mut drawn);
    assert!(words(&mut drawn).contains("Home counts which model wins at what"));
    change(&mut drawn, |form| {
        form.goal = rune::TextEdit::new("Paint the lamp");
        form.models = vec![crate::scenes::choice(0), crate::scenes::choice(1)];
    });
    read(&mut drawn);
    click(&mut drawn, "duel-begin");
    let [(_, Content::Duel(duel), _)] = &saved(&drawn.state)[..] else { panic!("{:?}", saved(&drawn.state)) };
    assert_eq!(duel.kind_of_work, "other");

    // Their own words count before what is picked, and picking something else takes them away.
    let mut form = draw(empty(Look::dark()), SIZE, page);
    form.update(crate::open_start);
    let kind = |form: &rune::Runtime<Window>| form.state.part.state.start.as_ref().unwrap().kind_of_work().to_owned();
    read(&mut form);
    click(&mut form, "duel-kind-tests");
    assert_eq!(kind(&form), "tests");
    change(&mut form, |form| form.kind = rune::TextEdit::new("a color"));
    assert_eq!(kind(&form), "a color");
    read(&mut form);
    click(&mut form, "duel-kind-bug");
    assert_eq!(kind(&form), "bug");
}

#[test]
fn where_not_all_attempts_fit_it_says_how_many_there_are_and_leads_to_each() {
    let in_sight = |drawn: &rune::Runtime<Window>, letter: char| {
        let all = drawn.elements();
        let place = |key: &str| all.iter().find(|one| one.key.as_deref() == Some(key)).unwrap().rect;
        let ([x, _, wide, _], [from, _, room, _]) =
            (place(&format!("duel-attempt-{letter}")), place("duel-columns-duel_lamp"));
        x >= from - 0.5 && x + wide <= from + room + 0.5
    };
    for (scene, wide) in [(waits as fn(Look) -> Window, 620.0), (runs, 900.0), (decided, 620.0)] {
        let mut drawn = draw(scene(Look::dark()), (wide, 800.0), one);
        read(&mut drawn);
        assert!(shown(&mut drawn).contains("3 attempts, and not all fit here"));
        assert!(in_sight(&drawn, 'A') && !in_sight(&drawn, 'C'));
        for letter in ['C', 'B', 'A'] {
            goes_to(&mut drawn, &format!("duel-to-{letter}"));
            space(&mut drawn);
            assert!(in_sight(&drawn, letter), "{letter} at {wide}");
        }
        assert_eq!(choices(&drawn.state), []);
    }
    let mut drawn = draw(waits(Look::dark()), SIZE, one);
    read(&mut drawn);
    assert!(('A'..='C').all(|letter| in_sight(&drawn, letter)) && drawn.find("duel-leads").is_none());
}

fn shown(drawn: &mut rune::Runtime<Window>) -> String {
    look(drawn);
    words(drawn)
}

/// With Tab, as somebody who has only the keyboard.
fn goes_to_field(drawn: &mut rune::Runtime<Window>, field: &str) {
    let there = (0..60).any(|_| {
        press(drawn, rune::Key::Tab, rune::Mods::NONE);
        on(drawn).0.contains(&format!("/{field}/"))
    });
    assert!(there, "{field}");
}

#[test]
fn what_is_written_in_the_dialog_is_there_the_next_time() {
    let mut drawn = draw(home(Look::dark()), SIZE, page);
    let open = |drawn: &mut rune::Runtime<Window>| {
        drawn.update(start::open);
        look(drawn);
    };
    open(&mut drawn);
    for (field, words) in [("duel-goal", "Paint the door"), ("duel-kind", "color")] {
        click(&mut drawn, field);
        press(&mut drawn, rune::Key::Text(words.into()), rune::Mods::NONE);
    }
    click(&mut drawn, "duel-model-pond/heron-2");
    // "Auto" can't be picked until it is complete, so "Full access" is the last one.
    assert!(drawn.find("duel-mode-3").is_some() && drawn.find("duel-mode-4").is_none());
    click(&mut drawn, "duel-mode-2");
    let there = |drawn: &rune::Runtime<Window>| {
        let form = drawn.state.part.state.start.as_ref().expect("it is open");
        format!("{} | {} | {:?} | {:?}", form.goal.text, form.kind.text, form.models, form.permissions)
    };
    let before = there(&drawn);
    assert!(before.contains("Paint the door") && before.contains("color") && before.contains("heron-2"), "{before}");
    press(&mut drawn, rune::Key::Escape, rune::Mods::NONE);
    assert!(drawn.state.part.state.start.is_none());
    // A suggestion is something else, and keeps its own.
    drawn.update(|s, _| start::from_suggestion(s, "duel_bell"));
    look(&mut drawn);
    let suggested = there(&drawn);
    assert!(!suggested.contains("Paint"), "{suggested}");
    click(&mut drawn, "duel-model-meadow/reed-4");
    let changed = there(&drawn);
    drawn.pointer_down(4.0, 4.0);
    drawn.pointer_up(4.0, 4.0);
    look(&mut drawn);
    assert!(drawn.state.part.state.start.is_none(), "a click beside it");
    open(&mut drawn);
    assert_eq!(there(&drawn), before);
    click(&mut drawn, "duel-cancel");
    drawn.update(|s, _| start::from_suggestion(s, "duel_bell"));
    look(&mut drawn);
    assert_eq!(there(&drawn), changed);
    assert!(!words(&mut drawn).contains("The agent has changed its suggestion"));
    click(&mut drawn, "duel-cancel");
    // The agent has another idea, which is in the task and not in the duel.
    let Some(Content::Task(task)) = drawn.state.store.records.get("task_bell").map(|record| record.content.clone())
    else {
        panic!()
    };
    let task = types::tracker::Task { goal: "Take the bell off".into(), ..*task };
    record(&mut drawn.state, "task_bell", Author::Agent("ses_coordinator".into()), Content::Task(Box::new(task)));
    drawn.update(|s, _| start::from_suggestion(s, "duel_bell"));
    look(&mut drawn);
    assert!(there(&drawn).starts_with("Take the bell off") && !there(&drawn).contains("reed-4"));
    assert!(words(&mut drawn).contains("The agent has changed its suggestion"));
    click(&mut drawn, "duel-cancel");

    // Whoever empties it finds it empty, and rights alone are kept too.
    open(&mut drawn);
    change(&mut drawn, |form| {
        (form.goal, form.kind) = (rune::TextEdit::new(""), rune::TextEdit::new(" "));
        form.models.clear();
    });
    click(&mut drawn, "duel-cancel");
    open(&mut drawn);
    assert!(there(&drawn).ends_with("| [] | Some(AcceptEdits)"), "{}", there(&drawn));
    change(&mut drawn, |form| form.permissions = None);
    click(&mut drawn, "duel-cancel");
    assert!(!drawn.state.part.state.kept.contains_key(scenes::HOME));
}

fn change(drawn: &mut rune::Runtime<Window>, change: fn(&mut start::Form)) {
    change(drawn.state.part.state.start.as_mut().expect("it is open"));
    look(drawn);
}

#[test]
fn a_duel_that_was_started_leaves_an_empty_dialog() {
    let mut drawn = draw(home(Look::dark()), SIZE, page);
    drawn.update(|s, _| start::from_suggestion(s, "duel_bell"));
    read(&mut drawn);
    click(&mut drawn, "duel-begin");
    drawn.update(|s, tx| {
        let ticket = last(s);
        crate::hear_tracker(s, &tracker::Update::Done(ticket));
        crate::poll(s, tx);
    });
    assert!(drawn.state.part.state.start.is_none() && drawn.state.part.state.kept.is_empty());
}

/// What an earlier window left is in the dialog when it opens again, and an answer in its field.
#[test]
fn what_is_written_is_there_in_the_next_window() {
    let window = || {
        let mut drawn = suggested(SIZE);
        click(&mut drawn, "duel-cancel");
        drawn.update(|s, _| s.part.state.kept.clear());
        drawn
    };
    let mut before = window();
    before.update(start::open);
    change(&mut before, |form| (form.goal, form.kind) = (rune::TextEdit::new("Paint"), rune::TextEdit::new("bug")));
    // Also in one that was closed.
    before.update(start::close);
    before.update(|s, _| start::from_suggestion(s, "duel_bell"));
    change(&mut before, |form| form.goal = rune::TextEdit::new("Mine"));
    before.state.part.state.answers.insert("task_1".into(), rune::TextEdit::new("Yes."));
    let left = fields(&before.state.part.state);
    let take = |left: &[Field]| {
        let mut next = window();
        next.update(|s, _| left.iter().for_each(|field| take_field(&mut s.part.state, field.clone()).unwrap()));
        next
    };
    let mut next = take(&left);
    assert_eq!(fields(&next.state.part.state).len(), left.len(), "nobody opened it yet, and it can close again");
    assert_eq!(next.state.part.state.answers["task_1"].text, "Yes.");
    next.update(|s, _| start::from_suggestion(s, "duel_bell"));
    let texts = |s: &Window| {
        let form = s.part.state.start.as_ref().unwrap();
        format!("{} | {}", form.goal.text, form.kind.text)
    };
    assert!(texts(&next.state).starts_with("Mine | ") && !words(&mut next).contains("changed"));
    next.update(start::close);
    next.update(start::open);
    assert_eq!(texts(&next.state), "Paint | bug");
    // What was written about an older suggestion doesn't come back as if it were about this one.
    let older: Vec<Field> = left
        .iter()
        .cloned()
        .map(|mut field| {
            if field.of[1] == "duel_bell" {
                field.of[2] = "0".into();
            }
            field
        })
        .collect();
    let mut next = take(&older);
    next.update(|s, _| start::from_suggestion(s, "duel_bell"));
    assert!(!texts(&next.state).starts_with("Mine"));
    assert!(take_field(&mut next.state.part.state, Field::new(&["goal"], "x").unwrap()).is_err());
}

/// Models, permissions and the kind of work are the user's wish as much as the texts are.
#[test]
fn what_was_picked_is_picked_in_the_next_window() {
    let picked = |s: &Window| {
        let form = s.part.state.start.as_ref().unwrap();
        let models: Vec<_> = form.models.iter().map(|model| (&*model.id, model.effort.as_deref())).collect();
        format!("{} | {models:?} | {:?}", form.kind_of_work(), form.permissions)
    };
    let model = |id: &str, effort: Option<&str>| types::ModelChoice {
        provider: "p".into(),
        id: id.into(),
        effort: effort.map(str::to_owned),
    };
    type Opens = fn(&mut Window, &mut rune::Tx);
    let ways: [Opens; 2] = [start::open, |s, _| start::from_suggestion(s, "duel_bell")];
    for opens in ways {
        let mut before = draw(home(Look::dark()), SIZE, page);
        before.update(opens);
        let first = picked(&before.state);
        let nothing = fields(&before.state.part.state);
        assert!(nothing.iter().all(|field| field.of[0] != "picks"), "nobody picked anything: {nothing:?}");
        look(&mut before);
        click(&mut before, "duel-kind-tests");
        click(&mut before, "duel-mode-1");
        before.state.part.state.start.as_mut().unwrap().models = vec![model("a", Some("high")), model("b", None)];
        let left = fields(&before.state.part.state);
        let wanted = r#"tests | [("a", Some("high")), ("b", None)] | Some(AskFirst)"#;
        assert_eq!(picked(&before.state), wanted);

        // Whether the dialog opens before that comes, after it or both.
        for (early, again) in [(false, false), (true, false), (false, true)] {
            let mut next = draw(home(Look::dark()), SIZE, page);
            if early {
                next.update(opens);
            }
            next.update(|s, _| left.iter().for_each(|field| take_field(&mut s.part.state, field.clone()).unwrap()));
            if again {
                assert_eq!(fields(&next.state.part.state), left, "nobody opened it, and the window closes");
            }
            if !early {
                next.update(opens);
            }
            assert_eq!(picked(&next.state), wanted, "early: {early}");
            assert_eq!(fields(&next.state.part.state).last(), left.last());
        }

        // What was picked here since then counts, and what wasn't comes back.
        let mut next = draw(home(Look::dark()), SIZE, page);
        next.update(opens);
        next.state.part.state.start.as_mut().unwrap().models = vec![model("c", None)];
        next.update(|s, _| left.iter().for_each(|field| take_field(&mut s.part.state, field.clone()).unwrap()));
        assert_eq!(picked(&next.state), r#"tests | [("c", None)] | Some(AskFirst)"#);

        // Of two windows the one that was opened last counts.
        let mut next = draw(home(Look::dark()), SIZE, page);
        let older =
            Field { words: r#"{"kind":"bug","permissions":null,"models":[]}"#.into(), ..left.last().unwrap().clone() };
        next.update(|s, tx| {
            left.iter().chain([&older]).for_each(|field| take_field(&mut s.part.state, field.clone()).unwrap());
            opens(s, tx);
        });
        assert_eq!(picked(&next.state), wanted);
        assert_ne!(first, wanted);
        let broken = Field { words: "{".into(), ..older };
        assert!(take_field(&mut next.state.part.state, broken).is_err());
    }
}

/// What an agent suggested isn't the user's wish, and the Coordinator may have fewer rights in the next window.
#[test]
fn only_what_the_user_picked_is_kept_and_not_the_rights_that_an_agent_asked_for() {
    use types::agents::PermissionMode::*;
    let models = |s: &mut Window| s.part.state.start.as_mut().unwrap().models.truncate(1);
    for picks_rights in [false, true] {
        let mut before = opens(AcceptEdits, Some(FullAccess));
        assert_eq!(before.state.part.state.start.as_ref().unwrap().permissions, Some(AcceptEdits));
        before.update(|s, _| models(s));
        if picks_rights {
            before.state.part.state.start.as_mut().unwrap().permissions = None;
        }
        let left = fields(&before.state.part.state);

        let mut next = opens(AcceptEdits, Some(AskFirst));
        next.update(|s, _| left.iter().for_each(|field| take_field(&mut s.part.state, field.clone()).unwrap()));
        let form = next.state.part.state.start.as_ref().unwrap();
        assert_eq!((form.permissions, form.models.len()), (None, 1));
        read(&mut next);
        assert!(words(&mut next).contains("so it isn't set"));

        // Where the agent may ask for it, the user's own word still counts.
        let mut next = opens(AcceptEdits, Some(FullAccess));
        next.update(|s, _| left.iter().for_each(|field| take_field(&mut s.part.state, field.clone()).unwrap()));
        let wanted = if picks_rights { None } else { Some(AcceptEdits) };
        assert_eq!(next.state.part.state.start.as_ref().unwrap().permissions, wanted);
    }
}

/// The Coordinator can lose rights while the dialog is closed, or open.
#[test]
fn rights_that_an_agent_asked_for_are_looked_at_until_the_duel_starts() {
    use types::agents::PermissionMode::*;
    let rights = |s: &Window| s.part.state.start.as_ref().unwrap().permissions;
    let loses = |s: &mut Window| {
        let known = s.store.session("ses_coordinator").unwrap().clone();
        let talk = types::Session { permissions: Some(AskFirst), ..known };
        crate::scenes::hear(s, Update::Session(Box::new(talk)));
    };
    for (picks, wanted) in [(None, None), (Some(FullAccess), Some(FullAccess))] {
        for closed in [true, false] {
            let mut drawn = opens(AcceptEdits, Some(FullAccess));
            assert_eq!(rights(&drawn.state), Some(AcceptEdits));
            if let Some(picks) = picks {
                drawn.state.part.state.start.as_mut().unwrap().permissions = Some(picks);
            }
            if closed {
                drawn.update(start::close);
            }
            drawn.update(|s, _| loses(s));
            if closed {
                drawn.update(|s, _| start::from_suggestion(s, "duel_bell"));
                assert_eq!(rights(&drawn.state), wanted, "closed");
            }
            read(&mut drawn);
            click(&mut drawn, "duel-begin");
            // It started when nothing changed under the user's eyes. Otherwise they read that first.
            let has_begun = drawn.state.part.state.begins.is_some();
            assert_eq!(has_begun, closed || picks.is_some(), "{picks:?} {closed}");
            assert_eq!(rights(&drawn.state), wanted);
            assert!(picks.is_some() || words(&mut drawn).contains("so it isn't set"));
            if !has_begun {
                click(&mut drawn, "duel-begin");
                assert!(drawn.state.part.state.begins.is_none(), "too soon to have read it");
                read(&mut drawn);
                click(&mut drawn, "duel-begin");
                assert!(drawn.state.part.state.begins.is_some());
            }
        }
    }
}

/// Nothing of what two windows left, or of what is typed before the older words are back, takes the place of the other.
#[test]
fn two_texts_for_the_dialog_are_both_there() {
    let goal = |words: &str| Field::new(&["goal", scenes::HOME, ""], words).unwrap();
    let words = |s: &Window| s.part.state.start.as_ref().unwrap().goal.text.clone();
    let mut drawn = draw(runs(Look::dark()), SIZE, one);
    drawn.update(|s, tx| {
        take_field(&mut s.part.state, goal("newer")).unwrap();
        take_field(&mut s.part.state, goal("older")).unwrap();
        assert_eq!(fields(&s.part.state), [goal("newer\n\nolder")]);
        start::open(s, tx);
    });
    assert_eq!(words(&drawn.state), "newer\n\nolder");
    // The dialog is open, or was closed, when they come.
    for closed in [false, true] {
        let mut drawn = draw(runs(Look::dark()), SIZE, one);
        drawn.update(start::open);
        change(&mut drawn, |form| form.goal = rune::TextEdit::new("typed now"));
        if closed {
            drawn.update(start::close);
        }
        drawn.update(|s, _| take_field(&mut s.part.state, goal("from before")).unwrap());
        let both = "from before\n\ntyped now";
        assert_eq!(fields(&drawn.state.part.state), [goal(both)], "closed: {closed}");
        if closed {
            drawn.update(start::open);
        }
        assert_eq!(words(&drawn.state), both, "closed: {closed}");
    }
}
