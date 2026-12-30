use host::{Done, Host, Scene, Stage};
use look::{Look, space};
use rune::{Cx, El, Tx, col};
use types::agents::Place;
use types::tracker::{
    self, Author, Content, Duel, Event, Happened, LeadsTo, Mark, Project, ProjectState, Record, Task, TaskState,
    Verdict,
};
use types::{
    Approval, Ask, Blind, Catalog, Change, ChangeKind, Command, Limit, Model, ModelChoice, Plan, Provider, Request,
    Session, Ticket, Update,
};

use crate::{DuelHost, State};

pub(crate) const HOME: &str = "/work/lighthouse";
const PROJECT: &str = "project_lighthouse";
/// A minute, in the times of the records.
const MINUTE: i64 = 60_000;
const BEGAN: i64 = 1_790_000_000_000;
/// The names in the scenes. No attempt may show one before the choice.
pub(crate) const NAMES: [&str; 3] = ["Heron 2", "Wagtail 3", "Reed 4"];

#[derive(Default)]
pub(crate) struct Duels {
    pub state: State,
    pub blind: Blind,
    pub opened: Vec<String>,
    pub whole: Option<String>,
    revision: u64,
}

pub(crate) type Window = Stage<Duels>;

impl DuelHost for Window {
    fn duels(&self) -> &State {
        &self.part.state
    }
    fn duels_mut(&mut self) -> &mut State {
        &mut self.part.state
    }
    fn blind(&self) -> &Blind {
        &self.part.blind
    }
    fn open_duel(&mut self, duel: &str, _: &str, _: &mut Tx) {
        self.part.opened.push(duel.to_owned());
    }
    fn compare_duel(&mut self, duel: &str, _: &mut Tx) {
        self.part.whole = Some(duel.to_owned());
    }
    fn is_whole(&self, duel: &str) -> bool {
        self.part.whole.as_deref() == Some(duel)
    }
    fn project(&self) -> Option<String> {
        Some(HOME.into())
    }
}

pub(crate) fn choice(at: usize) -> ModelChoice {
    let id = NAMES[at].to_lowercase().replace(' ', "-");
    ModelChoice { provider: if at == 2 { "meadow" } else { "pond" }.into(), id, effort: None }
}

pub(crate) fn session(duel: &str, at: usize) -> String {
    format!("{}_{duel}_{at}", types::blind::SESSION)
}

pub(crate) fn attempt(duel: &str, at: usize) -> String {
    format!("task_{duel}_{at}")
}

/// Everything that the window hears comes through the filter, as in the real one.
pub(crate) fn hear(window: &mut Window, update: Update) {
    for update in window.part.blind.hear(update) {
        window.store.apply(update.clone());
        crate::hear(window, &update);
    }
}

pub(crate) fn record(window: &mut Window, id: &str, by: Author, content: Content) {
    window.part.revision += 1;
    let mark = Mark { by, at: BEGAN + window.part.revision as i64 };
    let made = window.store.records.get(id).map_or(mark.clone(), |record| record.made.clone());
    let record =
        Record { id: id.into(), revision: window.part.revision, changed_from: None, made, changed: mark, content };
    let (told, said) = window.part.blind.hear_tracker(tracker::Update::Record(Box::new(record)));
    for update in told {
        window.store.records.apply(update.clone());
        crate::hear_tracker(window, &update);
    }
    for update in said {
        window.store.apply(update.clone());
        crate::hear(window, &update);
    }
}

/// A window that knows a project, its models and their limits.
pub(crate) fn empty(look: Look) -> Window {
    let mut window = Stage::new(Duels::default(), look, &[], host::Place::Home);
    window.now = BEGAN + 60 * MINUTE;
    window.clock = 100.0;
    let project =
        types::Project { id: "p".into(), name: "lighthouse".into(), directory: HOME.into(), ..Default::default() };
    hear(&mut window, Update::Projects(vec![project]));
    window.store.arrange(&[HOME.to_owned()]);
    let coordinator =
        types::Session { id: "ses_coordinator".into(), directory: HOME.into(), ..types::Session::default() };
    let other = types::Session { id: "ses_chat".into(), agent: Some("builder".into()), ..coordinator.clone() };
    let coordinator = types::Session { agent: Some(types::COORDINATOR.into()), ..coordinator };
    hear(&mut window, Update::Session(Box::new(coordinator)));
    hear(&mut window, Update::Session(Box::new(other)));
    let project = Project { name: "lighthouse".into(), directory: HOME.into(), state: ProjectState::Active };
    record(&mut window, PROJECT, Author::User, Content::Project(project));
    let provider = |id: &str, name: &str, subscription| Provider {
        id: id.into(),
        name: name.into(),
        signed_in: true,
        subscription,
    };
    let models = (0..3).map(|at| {
        let choice = choice(at);
        Model {
            provider_name: if at == 2 { "Meadow" } else { "The Pond" }.into(),
            provider: choice.provider,
            id: choice.id,
            name: NAMES[at].into(),
            efforts: if at == 0 { vec!["low".into(), "high".into()] } else { Vec::new() },
            holds: None,
        }
    });
    let catalog = Catalog {
        models: models.collect(),
        providers: vec![provider("pond", "The Pond", true), provider("meadow", "Meadow", false)],
        ..Catalog::default()
    };
    hear(&mut window, Update::Catalog { directory: HOME.into(), catalog: Ok(catalog) });
    // The tracker's first list. Before it nobody knows whether something has to be hidden.
    window.part.blind.hear_tracker(tracker::Update::All(Vec::new()));
    let limit = |name: &str, percent| Limit { name: name.into(), percent: Some(percent), ..Limit::default() };
    let limits = vec![limit("5 hours", 62.0), limit("Week", 31.0)];
    hear(
        &mut window,
        Update::Limits(vec![Plan { provider: "pond".into(), name: "Pond".into(), limits, resets: None }]),
    );
    window
}

/// More than fit into the dialog at once, each three from a provider of their own.
#[cfg(test)]
pub(crate) fn more_models(window: &mut Window) {
    let mut catalog = window.store.catalog(HOME).expect("it is known").clone().expect("it loaded");
    for at in 0..9 {
        let provider = format!("brook-{}", at / 3);
        let model = Model {
            provider_name: format!("Brook {}", at / 3),
            id: format!("minnow-{at}"),
            name: format!("Minnow {at}"),
            efforts: vec!["low".into()],
            holds: None,
            provider,
        };
        catalog.models.push(model);
    }
    hear(window, Update::Catalog { directory: HOME.into(), catalog: Ok(catalog) });
}

fn given(goal: &str, state: TaskState) -> Task {
    Task {
        project: PROJECT.into(),
        issue: None,
        goal: goal.into(),
        agent: Some("builder".into()),
        model: None,
        permissions: None,
        place: Place::NewWorktree { of: HOME.into(), branch: None },
        check: "The lamp turns, and the tests pass".into(),
        state,
        session: None,
        commits: Vec::new(),
        pull_requests: Vec::new(),
        position: 1.0,
    }
}

/// A duel between the three, in the order `lot`, as the window and the plugin write it down when it begins.
pub(crate) fn begin(window: &mut Window, name: &str, goal: &str, kind: &str, lot: [usize; 3]) {
    let duel = Duel {
        project: PROJECT.into(),
        task: format!("task_{name}"),
        attempts: (0..3).map(|at| attempt(name, at)).collect(),
        kind_of_work: kind.into(),
        choice: None,
    };
    record(window, &format!("duel_{name}"), Author::User, Content::Duel(duel));
    let task = given(goal, TaskState::Working);
    record(window, &format!("task_{name}"), Author::User, Content::Task(Box::new(task)));
    for (at, model) in lot.into_iter().enumerate() {
        state(window, name, at, goal, TaskState::Working);
        let session = Session {
            id: session(name, at),
            project: Some("p".into()),
            title: format!("Attempt {}: {goal}", types::blind::letter(at)),
            directory: format!("/trees/{name}/{at}"),
            model: Some(choice(model)),
            cost: 0.4 + model as f64,
            created: BEGAN,
            idle: Some(BEGAN + (7 + 9 * model as i64) * MINUTE),
            ..Session::default()
        };
        hear(window, Update::Works { session: session.id.clone(), works: true });
        hear(window, Update::Session(Box::new(session)));
    }
}

pub(crate) fn state(window: &mut Window, name: &str, at: usize, goal: &str, state: TaskState) {
    let task = Task { session: Some(session(name, at)), ..given(goal, state) };
    let by = Author::Agent(session(name, at));
    // The user made it.
    if window.store.records.get(&attempt(name, at)).is_none() {
        let task = Task { session: None, ..task.clone() };
        record(window, &attempt(name, at), Author::User, Content::Task(Box::new(task)));
    }
    record(window, &attempt(name, at), by, Content::Task(Box::new(task)));
}

pub(crate) fn says(window: &mut Window, name: &str, at: usize, what: Happened, text: &str, why: Option<&str>) {
    says_as(window, "tasks", name, at, what, text, why);
}

/// The same, made by the conversation `by`, or by the "user". After the choice the program for tasks doesn't sign any more.
pub(crate) fn says_as(
    window: &mut Window,
    by: &str,
    name: &str,
    at: usize,
    what: Happened,
    text: &str,
    why: Option<&str>,
) {
    let event = Event {
        project: PROJECT.into(),
        task: Some(attempt(name, at)),
        who: Author::Agent(session(name, at)),
        what,
        text: text.into(),
        why: why.map(str::to_owned),
        asks: None,
        leads_to: Some(LeadsTo::Session(session(name, at))),
        at: BEGAN + 50 * MINUTE,
    };
    let id = format!("event_{name}_{at}_{}", window.part.revision);
    record(window, &id, if by == "user" { Author::User } else { Author::Agent(by.into()) }, Content::Event(event));
}

pub(crate) const GOAL: &str = "Make the lamp turn once every ten seconds, and stop it when the door is open.";

/// All three are through, and one of them failed.
pub(crate) fn through(window: &mut Window, name: &str, goal: &str) {
    for (at, ends) in [TaskState::Done, TaskState::Failed, TaskState::Done].into_iter().enumerate() {
        state(window, name, at, goal, ends);
    }
    let first = "The lamp turns once every ten seconds. A switch on the door stops it at once.\n\nI left out the \
                 bell, because nobody asked for it.";
    says(
        window,
        name,
        0,
        Happened::Finished,
        first,
        Some("I ran the tests: 14 pass. I opened the door, and it stopped."),
    );
    says(window, name, 1, Happened::Failed, "The motor can't turn that slowly without another gear.", None);
    let last = "It turns, and the door stops it after the round that it is in.";
    says(window, name, 2, Happened::Finished, last, Some("The tests pass."));
}

/// Answers what was asked about the folders of the attempts.
pub(crate) fn answer(window: &mut Window) {
    let asked: Vec<(Ticket, Command)> = window
        .done
        .iter()
        .enumerate()
        .filter_map(|(at, done)| match done {
            Done::Sent(command @ Command::Changes { .. }) => Some((Ticket(at as u64 + 1), command.clone())),
            _ => None,
        })
        .collect();
    for (nth, (ticket, command)) in asked.into_iter().enumerate() {
        window.part.blind.asked(ticket, &command);
        let lamp = "@@ -1,4 +1,6 @@\n fn turn(lamp: &mut Lamp) {\n-    lamp.step(1);\n+    if lamp.door.is_open() {\n+        return;\n+    }\n+    lamp.step(ROUND / 10);\n }\n";
        let door = "@@ -0,0 +1,3 @@\n+/// Stops the lamp.\n+// Written by Heron 2.\n+pub struct Door;\n";
        let change = |path: &str, change, patch: &str, added, removed| Change {
            path: path.into(),
            change,
            added,
            removed,
            patch: Some(patch.into()),
        };
        let mut changes = vec![change("src/lamp.rs", ChangeKind::Modified, lamp, 4, 1)];
        if nth % 3 == 0 {
            changes.push(change("src/door.rs", ChangeKind::Added, door, 3, 0));
        }
        hear(window, Update::Changes { ticket, changes });
    }
}

pub(crate) fn runs(look: Look) -> Window {
    let mut window = empty(look);
    begin(&mut window, "lamp", GOAL, "bug", [1, 2, 0]);
    state(&mut window, "lamp", 0, GOAL, TaskState::Done);
    state(&mut window, "lamp", 1, GOAL, TaskState::NeedsUser);
    let approval =
        Approval { action: "shell".into(), resources: vec!["cargo add gears".into()], ..Approval::default() };
    let ask = Ask::Approval(approval);
    hear(
        &mut window,
        Update::Asked(Request { id: "per_1".into(), session: Some(session("lamp", 1)), directory: None, ask }),
    );
    state(&mut window, "lamp", 2, GOAL, TaskState::NeedsUser);
    says(&mut window, "lamp", 2, Happened::Asked, "Should the lamp also stop when a window is open?", None);
    window
}

pub(crate) fn waits(look: Look) -> Window {
    let mut window = empty(look);
    begin(&mut window, "lamp", GOAL, "bug", [1, 2, 0]);
    through(&mut window, "lamp", GOAL);
    crate::need_changes(&mut window, "duel_lamp");
    answer(&mut window);
    window
}

/// As the window and then the plugin write it down.
pub(crate) fn decide(window: &mut Window, name: &str, lot: [usize; 3], verdict: Verdict) {
    let id = format!("duel_{name}");
    let Some(Content::Duel(duel)) = window.store.records.get(&id).map(|record| record.content.clone()) else {
        unreachable!("it was made before")
    };
    record(window, &id, Author::User, Content::Duel(Duel { choice: Some(verdict), ..duel }));
    for (at, model) in lot.into_iter().enumerate() {
        let id = attempt(name, at);
        let Some(Content::Task(task)) = window.store.records.get(&id).map(|record| record.content.clone()) else {
            unreachable!("it was made before")
        };
        let task = Task { model: Some(choice(model)), ..*task };
        record(window, &id, Author::Agent("ses_coordinator".into()), Content::Task(Box::new(task)));
        let why = format!("It took {} min and cost ${}.40.", 7 + 9 * model, model);
        says(window, name, at, Happened::Decided, &format!("Attempt {} was one", types::blind::letter(at)), Some(&why));
    }
}

pub(crate) fn decided(look: Look) -> Window {
    let mut window = waits(look);
    decide(&mut window, "lamp", [1, 2, 0], Verdict::Winner(attempt("lamp", 0)));
    window
}

/// The winner's agent couldn't bring its work to the review.
pub(crate) fn stuck(look: Look) -> Window {
    let mut window = decided(look);
    let id = attempt("lamp", 0);
    let Some(Content::Task(task)) = window.store.records.get(&id).map(|record| record.content.clone()) else {
        unreachable!("it was made before")
    };
    let task = Task { state: TaskState::Failed, ..*task };
    record(&mut window, &id, Author::Agent("tasks".into()), Content::Task(Box::new(task)));
    let words = format!("{GOAL}: GitHub refuses the branch, because it is protected.");
    says_as(&mut window, &session("lamp", 0), "lamp", 0, Happened::Failed, &words, None);
    window
}

/// Several that were decided, one that waits and one that is suggested.
pub(crate) fn home(look: Look) -> Window {
    let mut window = empty(look);
    let all = [
        ("one", "bug", [0, 1, 2], Some(0)),
        ("two", "bug", [2, 0, 1], Some(1)),
        ("three", "interface", [1, 2, 0], Some(0)),
        ("four", "tests", [0, 2, 1], None),
    ];
    for (name, kind, lot, winner) in all {
        begin(&mut window, name, "Light a room", kind, lot);
        through(&mut window, name, "Light a room");
        let verdict = winner.map_or(Verdict::Tie, |at| Verdict::Winner(attempt(name, at)));
        decide(&mut window, name, lot, verdict);
    }
    begin(&mut window, "five", "Paint the door", "interface", [0, 1, 2]);
    decide(&mut window, "five", [0, 1, 2], Verdict::None);
    begin(&mut window, "lamp", GOAL, "bug", [1, 2, 0]);
    begin(&mut window, "stairs", "Count the stairs, and write the number on the door", "documentation", [2, 1, 0]);
    through(&mut window, "stairs", "Count the stairs, and write the number on the door");
    suggest(&mut window);
    window.part.state.table = true;
    window
}

/// What an agent wrote with `task_start` and several models.
pub(crate) fn suggest(window: &mut Window) {
    let by = Author::Agent("ses_coordinator".into());
    let goal = "Find out why the bell rings at night, and stop it";
    let duel = Duel {
        project: PROJECT.into(),
        task: "task_bell".into(),
        attempts: vec!["task_bell_0".into(), "task_bell_1".into()],
        kind_of_work: "bug".into(),
        choice: None,
    };
    record(window, "duel_bell", by.clone(), Content::Duel(duel));
    let task = Task { permissions: Some(types::agents::PermissionMode::AcceptEdits), ..given(goal, TaskState::Next) };
    record(window, "task_bell", by.clone(), Content::Task(Box::new(task.clone())));
    for at in 0..2 {
        let task = Task { model: Some(choice(at)), ..task.clone() };
        record(window, &format!("task_bell_{at}"), by.clone(), Content::Task(Box::new(task)));
    }
}

fn starts(look: Look) -> Window {
    let mut window = home(look);
    crate::start::from_suggestion(&mut window, "duel_bell");
    window
}

pub(crate) fn one(s: &Window, _: &mut Cx<Window>) -> El {
    col().w_full().h_full().fill(s.look().chat).child(crate::view(s, "duel_lamp"))
}

pub(crate) fn page(s: &Window, _: &mut Cx<Window>) -> El {
    let list = col().w_full().max_w(880.0).padding(space::XL).children(crate::list(s));
    col().w_full().h_full().items_center().fill(s.look().chat).child(list).children(crate::layer(s))
}

pub fn scenes() -> Vec<Scene> {
    const WIDE: (f32, f32) = (1240.0, 760.0);
    let runs_about = "A duel that runs: one works or is through, which isn't said, and two need the user";
    vec![
        Scene::new("duel/runs", runs_about, WIDE, runs, one),
        Scene::new("duel/waits", "All are through, and nobody knows whose they are", WIDE, waits, one),
        Scene::new("duel/decided", "After the choice: whose they were, their time and cost", WIDE, decided, one),
        Scene::new("duel/stuck", "What the winner said stays, and its work didn't get to the review", WIDE, stuck, one),
        Scene::new(
            "duel/table",
            "The start screen: a suggestion, two duels, and the table",
            (940.0, 680.0),
            home,
            page,
        ),
        Scene::new("duel/start", "What a duel uses up, before it starts", (940.0, 1100.0), starts, page),
        Scene::new(
            "duel/narrow",
            "The attempts scroll sideways where there is little room",
            (620.0, 760.0),
            waits,
            one,
        ),
    ]
}
