use super::*;
use crate::agents::Place;
use crate::tracker::{Task, Verdict, sample};
use crate::{Approval, Catalog, Change, ChangeKind, Halted, Model, Outcome, Store, Tokens, UsedUp};

const NAMES: [&str; 3] = ["heron-2", "wagtail-3", "reed-4"];

fn model(name: &str) -> ModelChoice {
    ModelChoice { provider: "pond".into(), id: name.into(), effort: None }
}

fn session(at: usize) -> String {
    format!("{SESSION}{at}")
}

/// The window as the user has it: a store behind the filter.
#[derive(Default)]
struct Window {
    blind: Blind,
    store: Store,
    /// Everything that it was told, as text.
    told: String,
    revision: u64,
    sent: Vec<Command>,
}

impl Window {
    fn hear(&mut self, update: Update) {
        for update in self.blind.hear(update) {
            self.told += &serde_json::to_string(&update).unwrap();
            self.store.apply(update);
        }
    }

    fn record(&mut self, id: &str, content: Content) {
        self.revision += 1;
        let record = Record { revision: self.revision, ..sample(id, Author::User, 5, content) };
        let record = Record { changed: tracker::Mark { by: Author::User, at: 1000 + self.revision as i64 }, ..record };
        let (told, said) = self.blind.hear_tracker(tracker::Update::Record(Box::new(record)));
        for update in told {
            self.told += &serde_json::to_string(&update).unwrap();
            self.store.records.apply(update);
        }
        for update in said {
            self.told += &serde_json::to_string(&update).unwrap();
            self.store.apply(update);
        }
        self.sent.extend(self.blind.commands());
    }

    fn duel(&mut self, choice: Option<Verdict>) {
        let duel = Duel {
            project: "project_1".into(),
            task: "task_given".into(),
            attempts: (0..3).map(|at| format!("task_{at}")).collect(),
            kind_of_work: "tests".into(),
            choice,
        };
        self.record("duel_1", Content::Duel(duel));
    }

    /// `known`: the plugin hasn't taken the model out of the record yet.
    fn task(&mut self, at: usize, state: TaskState, known: bool) {
        let task = Task {
            project: "project_1".into(),
            issue: None,
            goal: "Light it".into(),
            agent: None,
            model: known.then(|| model(NAMES[at])),
            permissions: None,
            place: Place::Folder("/rooms".into()),
            check: String::new(),
            state,
            session: (!known).then(|| session(at)),
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 1.0,
        };
        self.record(&format!("task_{at}"), Content::Task(Box::new(task)));
    }

    fn runs(&mut self, at: usize, idle: Option<i64>) {
        let session = Session {
            id: session(at),
            project: Some("p".into()),
            title: format!("Attempt {}: Light it", letter(at)),
            directory: format!("/trees/{at}"),
            model: Some(model(NAMES[at])),
            cost: at as f64 + 1.0,
            created: 10,
            idle,
            outcome: idle.map(|_| Outcome::Succeeded),
            ..Session::default()
        };
        self.hear(Update::Works { session: session.id.clone(), works: idle.is_none() });
        self.hear(Update::Session(Box::new(session)));
    }

    fn state(&self, at: usize) -> TaskState {
        let Content::Task(task) = &self.store.records.get(&format!("task_{at}")).unwrap().content else { panic!() };
        task.state
    }

    /// What the harness was asked for, with a ticket for each.
    fn ask(&mut self, ticket: u64, command: Command) -> Vec<Command> {
        self.blind.asked(Ticket(ticket), &command)
    }
}

/// A duel of three that all run.
fn running() -> Window {
    let mut window = Window::default();
    let names = NAMES.map(|name| Model {
        provider: "pond".into(),
        provider_name: "The Pond".into(),
        id: name.into(),
        name: name.replace('-', " "),
        ..Model::default()
    });
    let catalog = Ok(Catalog { models: names.into(), ..Catalog::default() });
    window.hear(Update::Catalog { directory: "/rooms".into(), catalog });
    window.told.clear();
    window.duel(None);
    (0..3).for_each(|at| window.task(at, TaskState::Working, true));
    (0..3).for_each(|at| window.task(at, TaskState::Working, false));
    (0..3).for_each(|at| window.runs(at, None));
    window
}

fn no_name(told: &str) {
    let told = told.to_lowercase();
    for name in ["heron", "wagtail", "reed", "pond"] {
        assert!(!told.contains(name), "{name} stands in {told}");
    }
}

#[test]
fn names_are_hidden_as_the_plugin_does_it() {
    let text = include_str!("../../../../team/config/tasks/names.json");
    let samples: Value = serde_json::from_str(text).unwrap();
    let list = |value: &Value| -> Vec<String> { serde_json::from_value(value.clone()).unwrap() };
    let names = list(&samples["names"]);
    for pair in samples["texts"].as_array().unwrap() {
        let [text, hidden] = list(pair).try_into().unwrap();
        assert_eq!(hide(&text, &names), hidden, "{text}");
    }
}

#[test]
fn until_the_choice_nothing_tells_whose_an_attempt_is() {
    let mut window = running();
    window.ask(1, Command::Open { session: session(1), directory: "/trees/1".into() });
    // The second is through long before the others.
    window.runs(1, Some(900));
    window.task(1, TaskState::Done, false);
    let reply = crate::Reply { model: Some(model("wagtail-3")), cost: 2.0, ..crate::Reply::default() };
    let reply = Message::Reply(Box::new(reply));
    window.hear(Update::Messages { session: session(1), messages: vec![reply.clone()], older: true });
    window.hear(Update::Message { session: session(1), message: Box::new(reply.clone()) });
    window.hear(Update::Text { session: session(1), message: String::new(), part: 0, text: "As Wagtail I".into() });
    window.hear(Update::Context { session: session(1), context: crate::Context { used: 1, holds: Some(77_777) } });
    let approval = Approval {
        action: "shell".into(),
        resources: vec!["git commit -m x --trailer 'By: Wagtail 3'".into()],
        ..Approval::default()
    };
    let request = Request { id: "r".into(), session: Some(session(1)), directory: None, ask: Ask::Approval(approval) };
    window.hear(Update::Asked(request.clone()));
    let patch = Some("@@ -0,0 +1 @@\n+// by reed 4\n".to_owned());
    let change = Change { path: "a".into(), change: ChangeKind::Added, added: 1, removed: 0, patch };
    window.ask(2, Command::Changes { directory: "/trees/2".into(), since: crate::agents::Since::MainBranch });
    window.hear(Update::Changes { ticket: Ticket(2), changes: vec![change.clone()] });

    no_name(&window.told);
    assert!(!window.told.contains("77777") && !window.told.contains("900"), "{}", window.told);
    let attempts: Vec<Session> = (0..3).map(|at| window.store.session(&session(at)).unwrap().clone()).collect();
    for (at, attempt) in attempts.iter().enumerate() {
        let same = Session {
            id: attempt.id.clone(),
            title: attempt.title.clone(),
            directory: attempt.directory.clone(),
            ..attempts[0].clone()
        };
        assert_eq!(*attempt, same, "only the letter and the folder differ");
        assert!(window.store.works(&session(at)) && window.state(at) == TaskState::Working);
        let record = window.store.records.get(&format!("task_{at}")).unwrap();
        assert_eq!(record.changed.at, 5);
    }
    assert!(window.store.family.parent(&session(0)).is_some(), "nobody writes there, which would choose a model");
    assert_eq!(window.store.talk(&session(1)).unwrap().messages.len(), 1, "a note in place of what is said");
    assert_eq!(window.store.requests().len(), 1);
    assert_eq!(window.blind.models("duel_1"), ["heron-2", "reed-4", "wagtail-3"].map(model));

    // All are through: now everybody hears of it at once.
    window.told.clear();
    window.task(0, TaskState::Failed, false);
    assert_eq!([0, 1, 2].map(|at| window.state(at)), [TaskState::Working; 3]);
    window.task(2, TaskState::Done, false);
    assert_eq!([0, 1, 2].map(|at| window.state(at)), [TaskState::Failed, TaskState::Done, TaskState::Done]);
    assert_eq!(window.store.working().count(), 0);
    no_name(&window.told);

    // And with the choice, all is said, also what was held back.
    window.duel(Some(Verdict::Tie));
    let shown = window.store.session(&session(1)).unwrap();
    assert_eq!((shown.model.clone(), shown.cost, shown.idle), (Some(model("wagtail-3")), 2.0, Some(900)));
    assert_eq!(window.store.request("r"), Some(&request));
    assert_eq!(window.sent, [Command::Reload { session: session(1) }], "only the open one is read again");
    window.hear(Update::Messages { session: session(1), messages: vec![reply.clone()], older: true });
    assert_eq!(window.store.talk(&session(1)).unwrap().messages, [reply]);
}

#[test]
fn without_the_tracker_an_attempt_is_hidden_too() {
    let mut window = Window::default();
    window.runs(0, Some(50));
    window.runs(1, None);
    no_name(&window.told);
    assert!(window.store.works(&session(0)) && window.store.works(&session(1)), "nobody knows which one is through");
    let mut plain = Session { id: "ses_other".into(), model: Some(model("heron-2")), ..Session::default() };
    window.hear(Update::Session(Box::new(plain.clone())));
    assert_eq!(window.store.session("ses_other"), Some(&plain), "other conversations stay as they are");
    // A copy of an attempt has all that was said in it.
    plain = Session { id: "ses_copy".into(), forked_from: Some(session(0)), ..plain };
    window.hear(Update::Session(Box::new(plain)));
    assert!(window.store.session("ses_copy").is_none());
}

#[test]
fn an_attempt_that_needs_the_user_is_seen_without_the_reason_that_names_it() {
    let mut window = running();
    let used_up = UsedUp { provider: "pond".into(), limit: Some("Week".into()), renews: Some(9) };
    let halted = Some(Halted { why: Halt::UsedUp(used_up), until: None });
    let raw = Session { id: session(2), halted, model: Some(model("reed-4")), ..Session::default() };
    window.hear(Update::Session(Box::new(raw)));
    window.task(2, TaskState::NeedsUser, false);
    assert!(window.store.used_up().is_empty() && window.blind.stands_still(&session(2)));
    assert_eq!(window.state(2), TaskState::NeedsUser);
    assert!(!window.store.works(&session(2)) && window.store.works(&session(0)));
    // What a subagent asks comes as the attempt's.
    let child = Session { id: "ses_child".into(), parent: Some(session(0)), ..Session::default() };
    window.hear(Update::Session(Box::new(child)));
    let ask = Ask::Approval(Approval::default());
    window.hear(Update::Asked(Request { id: "r".into(), session: Some("ses_child".into()), directory: None, ask }));
    assert_eq!(window.store.request("r").unwrap().session, Some(session(0)));
    no_name(&window.told);
    window.duel(Some(Verdict::None));
    assert!(window.store.session("ses_child").is_some());
    assert_eq!(window.store.used_up().len(), 1);
}

#[test]
fn a_duel_that_an_agent_made_or_a_session_that_it_wrote_down_shows_nothing() {
    let mut window = running();
    // An agent changes the task of an older duel, which was decided.
    let old = Duel {
        project: "project_1".into(),
        task: "task_old".into(),
        attempts: vec!["task_9".into()],
        kind_of_work: "tests".into(),
        choice: Some(Verdict::Tie),
    };
    window.record("duel_0", Content::Duel(old));
    let Content::Task(task) = window.store.records.get("task_0").unwrap().content.clone() else { panic!() };
    window.record("task_9", Content::Task(task));
    assert!(window.store.session(&session(0)).unwrap().model.is_none());
    no_name(&window.told);
}

#[test]
fn a_sum_has_the_use_of_a_duel_without_the_models() {
    let spent = |name: &str, input, cost| Spent {
        model: model(name),
        tokens: Tokens { input, ..Tokens::default() },
        cost: Some(cost),
        subscription: false,
    };
    let mut window = running();
    window.told.clear();
    let all = Command::Usage { of: UsageOf::All, from: 0, to: 9 };
    let parts = window.ask(1, all.clone());
    assert_eq!(parts.len(), 3);
    window.blind.parts(Ticket(1), (2..5).map(Ticket));
    let mut answers = Vec::new();
    // The sum comes first, and says nothing yet.
    let whole = vec![spent("heron-2", 110, 1.5), spent("wagtail-3", 20, 0.25), spent("reed-4", 30, 0.5)];
    for (ticket, spent) in [(1, whole), (2, vec![spent("heron-2", 10, 0.5)]), (3, vec![spent("wagtail-3", 20, 0.25)])] {
        answers.extend(window.blind.hear(Update::Usage { ticket: Ticket(ticket), spent }));
    }
    assert_eq!(answers, []);
    answers.extend(window.blind.hear(Update::Usage { ticket: Ticket(4), spent: vec![spent("reed-4", 30, 0.5)] }));
    let mut together = spent(RUNS, 60, 1.25);
    together.model.provider.clear();
    assert_eq!(answers, [Update::Usage { ticket: Ticket(1), spent: vec![spent("heron-2", 100, 1.0), together] }]);

    window.ask(5, Command::Usage { of: UsageOf::Session(session(0)), from: 0, to: 9 });
    let alone = window.blind.hear(Update::Usage { ticket: Ticket(5), spent: vec![spent("heron-2", 10, 0.5)] });
    let [Update::Refused { ticket: Ticket(5), why }] = &*alone else { panic!("{alone:?}") };
    assert!(why.words().contains("until you have chosen"));

    // A part that nobody tells must not leave a sum that does.
    assert_eq!(window.ask(6, all).len(), 3);
    window.blind.parts(Ticket(6), (7..10).map(Ticket));
    let mut answers = window.blind.hear(Update::Usage { ticket: Ticket(6), spent: vec![spent("heron-2", 110, 1.5)] });
    answers.extend(window.blind.hear(Update::Refused { ticket: Ticket(7), why: Refusal::Failed("no".into()) }));
    for ticket in 8..10 {
        answers.extend(window.blind.hear(Update::Usage { ticket: Ticket(ticket), spent: Vec::new() }));
    }
    assert_eq!(answers, [Update::Refused { ticket: Ticket(6), why: Refusal::Failed("no".into()) }]);
}

#[test]
fn a_choice_that_is_due_and_an_attempt_that_stands_still_wait_for_the_user() {
    let mut window = running();
    assert_eq!(waiting(&window.store).len(), 0);
    window.task(0, TaskState::NeedsUser, false);
    window.task(1, TaskState::NeedsUser, false);
    assert_eq!(waiting(&window.store).len(), 2);
    let ask = Ask::Approval(Approval::default());
    window.hear(Update::Asked(Request { id: "per_1".into(), session: Some(session(1)), directory: None, ask }));
    assert_eq!(waiting(&window.store).len(), 1, "requests are counted elsewhere");
    (0..3).for_each(|at| window.task(at, TaskState::Done, false));
    assert_eq!(waiting(&window.store).len(), 1, "the choice");
    window.duel(Some(Verdict::Tie));
    assert_eq!(waiting(&window.store).len(), 0);
}

#[test]
fn names_that_only_the_catalog_knows_are_hidden_too() {
    let mut window = running();
    let named = Model {
        provider: "pond".into(),
        provider_name: "Blue Quarry".into(),
        id: NAMES[0].into(),
        name: "Gray Flier".into(),
        ..Model::default()
    };
    let catalog = Ok(Catalog { models: vec![named], ..Catalog::default() });
    window.hear(Update::Catalog { directory: "/rooms".into(), catalog });
    let resources = vec!["say Gray Flier of Blue Quarry".into()];
    let ask = Ask::Approval(Approval { action: "shell".into(), resources, ..Approval::default() });
    window.hear(Update::Asked(Request { id: "per_1".into(), session: Some(session(0)), directory: None, ask }));
    let words = window.store.requests()[0].words();
    assert!(!words.contains("Quarry") && !words.contains("Flier"), "{words}");
}

#[test]
fn an_agents_duel_takes_in_none_of_the_users_tasks_whatever_their_state() {
    let duel = Duel {
        project: "project_1".into(),
        task: "task_0".into(),
        attempts: vec!["task_1".into(), "task_2".into()],
        kind_of_work: "tests".into(),
        choice: None,
    };
    let agents = |id: &str, content| sample(id, Author::Agent("ses_a".into()), 5, content);
    let duel = agents("duel_a", Content::Duel(duel));
    for state in [TaskState::Next, TaskState::Working, TaskState::Done] {
        let mut window = Window::default();
        window.task(0, state, true);
        let task = window.store.records.get("task_0").unwrap().clone();
        assert!(!is_part(&duel, &task), "{state:?}");
        let theirs = agents("task_0", task.content);
        assert_eq!(is_part(&duel, &theirs), state == TaskState::Next, "a suggestion is over once somebody starts it");
    }
}

#[test]
fn an_attempt_that_lost_is_no_task_like_any_other() {
    let mut window = running();
    (0..3).for_each(|at| window.task(at, TaskState::Done, false));
    window.duel(Some(Verdict::Winner("task_1".into())));
    let parts = parts(&window.store.records);
    let roles: Vec<_> = (0..3).map(|at| parts.get(&*format!("task_{at}")).copied()).collect();
    assert_eq!(roles, [Some(Role::Lost), None, Some(Role::Lost)]);
}
