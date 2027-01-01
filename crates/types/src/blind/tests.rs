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
            // The list of models itself says what they are called, and nothing about an attempt.
            if !matches!(update, Update::Catalog { .. }) {
                self.told += &serde_json::to_string(&update).unwrap();
            }
            self.store.apply(update);
        }
    }

    fn record(&mut self, id: &str, content: Content) {
        self.record_by(Author::User, id, content);
    }

    fn record_by(&mut self, by: Author, id: &str, content: Content) {
        self.revision += 1;
        let record = Record { revision: self.revision, ..sample(id, by, 5, content) };
        let record = Record { changed: tracker::Mark { by: Author::User, at: 1000 + self.revision as i64 }, ..record };
        self.tracker(tracker::Update::Record(Box::new(record)));
    }

    fn tracker(&mut self, update: tracker::Update) {
        let (told, said) = self.blind.hear_tracker(update);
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
    window.tracker(tracker::Update::All(Vec::new()));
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
    let shown = &window.store.talk(&session(1)).unwrap().messages;
    assert!(matches!(&shown[..], [Message::Notice(note)] if note.for_user), "why there is nothing: {shown:?}");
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
fn the_winners_first_conversation_stays_shown_when_its_task_gets_another_worker() {
    let told = |window: &mut Window| {
        // The program tells what came out of each attempt, with its conversation.
        for at in 0..3 {
            let event = tracker::Event {
                project: "project_1".into(),
                task: Some(format!("task_{at}")),
                who: Author::Agent(session(at)),
                what: tracker::Happened::Finished,
                text: "It is lit.".into(),
                why: None,
                asks: None,
                leads_to: Some(tracker::LeadsTo::Session(session(at))),
                at: 1,
            };
            window.record_by(Author::Agent("tasks".into()), &format!("event_{at}"), Content::Event(event));
        }
    };
    let mut window = running();
    (0..3).for_each(|at| window.task(at, TaskState::Done, false));
    told(&mut window);
    assert!(window.blind.hides(&session(1)));
    window.duel(Some(Verdict::Winner("task_1".into())));
    let Content::Task(task) = window.blind.tasks["task_1"].content.clone() else { panic!() };
    let next = Task { session: Some("ses_next".into()), state: TaskState::Working, ..*task };
    window.record("task_1", Content::Task(Box::new(next)));
    assert!(!window.blind.hides(&session(1)));
    window.runs(1, Some(2000));
    assert_eq!(window.store.session(&session(1)).unwrap().model, Some(model("wagtail-3")));
    // Also in a window that starts only now.
    let records = window.store.records.iter().cloned().collect();
    let mut later = Window::default();
    later.tracker(tracker::Update::All(records));
    later.runs(1, Some(2000));
    assert_eq!(later.store.session(&session(1)).unwrap().model, Some(model("wagtail-3")));

    // An agent that writes such an event about the conversation of an open duel shows nothing with it, also when it
    // overwrites the session in the attempt's own task.
    let mut window = running();
    let old = Duel {
        project: "project_1".into(),
        task: "task_old".into(),
        attempts: vec!["task_9".into()],
        kind_of_work: "tests".into(),
        choice: Some(Verdict::Tie),
    };
    window.record("duel_0", Content::Duel(old));
    let event = tracker::Event {
        project: "project_1".into(),
        task: Some("task_9".into()),
        who: Author::Agent("ses_a".into()),
        what: tracker::Happened::Finished,
        text: String::new(),
        why: None,
        asks: None,
        leads_to: Some(tracker::LeadsTo::Session(session(0))),
        at: 1,
    };
    window.record_by(Author::Agent("ses_a".into()), "event_9", Content::Event(event));
    assert!(window.blind.hides(&session(0)));
    let Content::Task(task) = window.blind.tasks["task_0"].content.clone() else { panic!() };
    window.record("task_0", Content::Task(Box::new(Task { session: Some("ses_elsewhere".into()), ..*task })));
    assert!(window.blind.hides(&session(0)));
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

/// Everything that tells of a duel of two, each once: `None` is the tracker's first list, which has all of it. In every order of these, nothing may say a name.
fn news() -> Vec<Option<Update>> {
    let attempt = |at: usize| Session {
        id: session(at),
        title: format!("Attempt {}: Light it", letter(at)),
        directory: format!("/trees/{at}"),
        model: Some(model(NAMES[at])),
        ..Session::default()
    };
    let child = Session { id: "ses_child".into(), parent: Some(session(0)), ..Session::default() };
    let said = "git commit -m 'By Gray Flier of the Blue Quarry, heron-2, and wagtail 3 at the pond'";
    let changes = vec![Change {
        path: "gray-flier.md".into(),
        change: ChangeKind::Added,
        added: 1,
        removed: 0,
        patch: Some("+heron 2".into()),
    }];
    let step = Some(Box::new(crate::Step { tool: "pond_search".into(), changes, ..crate::Step::default() }));
    let approval = Approval { action: "shell".into(), resources: vec![said.into()], step, ..Approval::default() };
    let asked = |id: &str, session: &str| {
        let ask = Ask::Approval(approval.clone());
        Update::Asked(Request { id: id.into(), session: Some(session.into()), directory: None, ask })
    };
    let named = |at: usize, name: &str| Model {
        provider: "pond".into(),
        provider_name: "Blue Quarry".into(),
        id: NAMES[at].into(),
        name: name.into(),
        ..Model::default()
    };
    let catalog = Catalog { models: vec![named(0, "Gray Flier"), named(1, "Long Tail")], ..Catalog::default() };
    vec![
        None,
        Some(Update::Session(Box::new(attempt(0)))),
        Some(Update::Session(Box::new(attempt(1)))),
        Some(Update::Session(Box::new(child))),
        Some(asked("per_a", &session(0))),
        Some(asked("per_child", "ses_child")),
        Some(Update::Catalog { directory: "/rooms".into(), catalog: Ok(catalog) }),
    ]
}

impl Window {
    fn news(&mut self, news: Option<Update>) {
        match news {
            None => {
                let mut there = Window::default();
                there.pair(None);
                (0..2).for_each(|at| there.task(at, TaskState::Working, false));
                let records = there.blind.duels.into_values().chain(there.blind.tasks.into_values()).collect();
                self.tracker(tracker::Update::All(records));
            }
            Some(update) => self.hear(update),
        }
    }

    fn pair(&mut self, choice: Option<Verdict>) {
        let attempts = vec!["task_0".into(), "task_1".into()];
        let (project, task) = ("project_1".into(), "task_given".into());
        self.record("duel_1", Content::Duel(Duel { project, task, attempts, kind_of_work: "tests".into(), choice }));
    }
}

fn nobody(told: &str) {
    no_name(told);
    let told = told.to_lowercase();
    for name in ["gray", "flier", "quarry"] {
        assert!(!told.contains(name), "{name} stands in {told}");
    }
}

/// Calls `run` with every order of `all`.
fn orders<T: Clone>(all: &mut Vec<T>, from: usize, run: &mut impl FnMut(&[T])) {
    if from == all.len() {
        return run(all);
    }
    for at in from..all.len() {
        all.swap(from, at);
        orders(all, from + 1, run);
        all.swap(from, at);
    }
}

#[test]
fn whatever_comes_first_no_request_says_a_name_and_in_the_end_all_is_shown() {
    let whole: Vec<Update> = news()
        .into_iter()
        .filter_map(|news| match news {
            Some(update @ Update::Asked(_)) => Some(update),
            _ => None,
        })
        .collect();
    orders(&mut news(), 0, &mut |order| {
        let mut window = Window::default();
        for news in order {
            window.news(news.clone());
            nobody(&window.told);
        }
        for request in window.store.requests() {
            assert_eq!(request.session, Some(session(0)));
            let words = request.words();
            assert!(words.starts_with("Wants to run: git commit") && words.contains(HIDDEN), "{words}");
        }
        assert_eq!(window.store.requests().len(), 2);
        window.pair(Some(Verdict::Tie));
        for update in &whole {
            let Update::Asked(request) = update else { unreachable!() };
            assert_eq!(window.store.request(&request.id), Some(request));
        }
    });
}

#[test]
fn a_request_of_nobody_knows_who_can_be_seen_and_not_allowed() {
    let mut window = running();
    let ask = Ask::Approval(Approval { action: "shell".into(), resources: vec!["rm x".into()], ..Approval::default() });
    let request = Request { id: "r".into(), session: Some("ses_new".into()), directory: None, ask };
    window.hear(Update::Asked(request.clone()));
    let shown = window.store.request("r").unwrap();
    assert_eq!(shown.words(), format!("Asks: {HELD}"));
    assert_eq!(shown.ask, Ask::Questions(Questions { title: HELD.into(), questions: Vec::new() }));
    // It can be refused, each in its way.
    assert_eq!(held(shown), Some(Answer::Reject));
    let question = Request { ask: Ask::Questions(Questions::default()), id: "q".into(), ..request.clone() };
    assert_eq!(held(&question), None, "one that this app can't show is something else");
    window.hear(Update::Asked(question));
    assert_eq!(held(window.store.request("q").unwrap()), Some(Answer::Dismiss));
    window.hear(Update::Answered("q".into()));
    let change = |patch: &str| Update::AskedChange { request: "r".into(), path: "a".into(), patch: patch.into() };
    assert_eq!(window.blind.hear(change("+heron")), []);
    // It is an ordinary conversation, so nothing of it is hidden.
    let session = Update::Session(Box::new(Session { id: "ses_new".into(), ..Session::default() }));
    let told = window.blind.hear(session.clone());
    assert_eq!(told, [session, Update::Asked(request.clone()), change("+heron")]);
    // Without a duel, nobody waits for that.
    window.duel(Some(Verdict::Tie));
    let other = Request { id: "s".into(), session: Some("ses_newer".into()), ..request };
    assert_eq!(window.blind.hear(Update::Asked(other.clone())), [Update::Asked(other)]);
}

#[test]
fn the_filter_asks_by_itself_what_the_models_are_called() {
    let mut window = Window::default();
    window.tracker(tracker::Update::All(Vec::new()));
    window.pair(None);
    window.sent.clear();
    (0..2).for_each(|at| window.task(at, TaskState::Working, true));
    let ask = Command::Catalog { directory: "/rooms".into() };
    assert_eq!(window.sent, std::slice::from_ref(&ask), "once, for all");
    // An answer that failed isn't asked for in a circle, and not forgotten either.
    let failed = Update::Catalog { directory: "/rooms".into(), catalog: Err("no".into()) };
    window.hear(failed);
    assert_eq!(window.blind.commands(), []);
    window.runs(0, None);
    assert_eq!(window.blind.commands(), [ask]);
    // The harness doesn't list one of them any more. Then there is no more to wait for.
    window.runs(1, None);
    let request = Request {
        id: "r".into(),
        session: Some(session(0)),
        directory: None,
        ask: Ask::Approval(Approval {
            action: "shell".into(),
            resources: vec!["heron 2".into()],
            ..Approval::default()
        }),
    };
    window.hear(Update::Asked(request));
    assert_eq!(window.store.request("r").unwrap().words(), format!("Asks: {HELD}"));
    window.hear(Update::Catalog { directory: "/elsewhere".into(), catalog: Ok(Catalog::default()) });
    assert_eq!(window.store.request("r").unwrap().words(), format!("Asks: {HELD}"), "that is another list");
    window.hear(Update::Catalog { directory: "/rooms".into(), catalog: Ok(Catalog::default()) });
    assert_eq!(window.store.request("r").unwrap().words(), format!("Wants to run: {HIDDEN}"));
}

#[test]
fn what_went_wrong_with_an_attempt_is_told_without_the_reason_until_the_choice() {
    let mut window = running();
    window.told.clear();
    let why = "Attempt B: Light it couldn't go on: The Pond says that wagtail 3 has no more use this week";
    let told = window.blind.hear(Update::Problem(why.into()));
    let hidden = "Attempt B: Light it: something went wrong. The reason is hidden until you have chosen in the duel.";
    assert_eq!(told, [Update::Problem(hidden.into())]);
    // What is about no conversation is told, only not with the name.
    let told = window.blind.hear(Update::Problem("heron-2 can't be reached: disk full".into()));
    assert_eq!(told, [Update::Problem(format!("{SOMEONE} can't be reached: disk full"))]);
    window.hear(Update::Trouble(vec!["Wagtail 3 isn't on the list".into()]));
    assert_eq!(window.store.trouble, [format!("{SOMEONE} isn't on the list")]);
    window.ask(5, Command::Limits);
    let limits = |why: &str| Update::Refused { ticket: Ticket(5), why: Refusal::Failed(why.into()) };
    assert_eq!(window.blind.hear(limits("no answer from reed-4")), [limits(&format!("no answer from {SOMEONE}"))]);
    no_name(&window.told);
    window.told.clear();
    let terminals =
        vec![crate::agents::Terminal { id: "t".into(), name: "heron 2".into(), runs: true, ..Default::default() }];
    window.hear(Update::Terminals { session: session(1), terminals });
    window.hear(Update::MessagesFailed { session: session(1), why: "The Pond is slow".into() });
    let failed = |text: &str| Refusal::Failed(text.into());
    for (ticket, command) in
        [(1, Command::Stop { session: session(1) }), (3, Command::RanWith { session: session(1), at: 1 })]
    {
        window.ask(ticket, command);
    }
    let refused = |ticket| Update::Refused { ticket: Ticket(ticket), why: failed("Weekly limit of The Pond") };
    let words = "It didn't work. The reason is hidden until you have chosen in the duel.";
    assert_eq!(window.blind.hear(refused(1)), [Update::Refused { ticket: Ticket(1), why: failed(words) }]);
    let other = Session { id: "ses_other".into(), title: "Paint the door".into(), ..Session::default() };
    window.hear(Update::Session(Box::new(other)));
    window.ask(2, Command::Stop { session: "ses_other".into() });
    assert_eq!(window.blind.hear(refused(2)), [refused(2)]);
    // The reason of a conversation that is no attempt is told whole, whatever it names.
    let other = Update::Problem("Paint the door couldn't go on: The Pond can't be reached".into());
    assert_eq!(window.blind.hear(other.clone()), [other]);
    window.ask(4, Command::Read { directory: "/trees/1".into(), path: "a".into() });
    assert_ne!(window.blind.hear(refused(4)), [refused(4)]);
    window.hear(Update::RanWith { ticket: Ticket(3), model: Some(model("wagtail-3")) });
    no_name(&window.told);

    let (_, said) = {
        let Some(record) = window.blind.duels.get("duel_1").cloned() else { panic!() };
        let Content::Duel(duel) = record.content.clone() else { panic!() };
        let content = Content::Duel(Duel { choice: Some(Verdict::Tie), ..duel });
        window.blind.hear_tracker(tracker::Update::Record(Box::new(Record { revision: 99, content, ..record })))
    };
    assert!(said.contains(&Update::Problem(why.into())), "{said:?}");
    assert!(said.contains(&Update::Trouble(vec!["Wagtail 3 isn't on the list".into()])), "{said:?}");
}

#[test]
fn what_an_attempt_did_before_the_choice_is_no_news_after_it() {
    let mut window = running();
    (0..3).for_each(|at| window.runs(at, Some(900)));
    (0..3).for_each(|at| window.task(at, TaskState::Done, false));
    window.duel(Some(Verdict::Winner("task_1".into())));
    let ended = |window: &Window, at| is_compared(&window.store.records, window.store.session(&session(at)).unwrap());
    assert!((0..3).all(|at| ended(&window, at)));
    // The winner goes on, and that is news again.
    window.runs(1, Some(99_000));
    assert!(!ended(&window, 1) && ended(&window, 0));
    let other = Session { id: "ses_other".into(), idle: Some(900), ..Session::default() };
    assert!(!is_compared(&window.store.records, &other));
}

#[test]
fn an_error_belongs_to_the_conversation_that_it_begins_with() {
    let mut window = running();
    let helper = |id: &str, title: &str| Session {
        id: id.into(),
        title: title.into(),
        parent: Some(session(0)),
        ..Session::default()
    };
    let other = Session { id: "ses_other".into(), title: "Test the door".into(), ..Session::default() };
    for session in [helper("ses_child", "Test"), helper("ses_same", "Paint"), other] {
        window.hear(Update::Session(Box::new(session)));
    }
    let same = Session { id: "ses_paint".into(), title: "Paint".into(), ..Session::default() };
    window.hear(Update::Session(Box::new(same)));
    let mut told = |text: &str| {
        let told = window.blind.hear(Update::Problem(text.into()));
        let [Update::Problem(told)] = &*told else { panic!("{told:?}") };
        told.clone()
    };
    for whole in [
        "Tests can't be read from settings.json: Test file is broken.",
        "The file Test is broken.",
        "Test the door couldn't go on: disk full.",
    ] {
        assert_eq!(told(whole), whole);
    }
    // A helper speaks for its attempt, also when an ordinary conversation is called the same.
    for hidden in ["Test couldn't go on: disk full.", "Paint couldn't go on: disk full."] {
        assert_eq!(told(hidden), format!("Attempt A: Light it: something went wrong. {LATER}"));
    }
    window.duel(Some(Verdict::Tie));
    // Another duel with the same models runs.
    window.record("task_again", Content::Task(Box::new(given("heron-2"))));
    let duel = Duel {
        project: "project_1".into(),
        task: "task_given".into(),
        attempts: vec!["task_again".into()],
        kind_of_work: "tests".into(),
        choice: None,
    };
    window.record("duel_2", Content::Duel(duel));
    let decided = Update::Problem("Attempt B: Light it couldn't go on: heron-2 is gone".into());
    assert_eq!(window.blind.hear(decided.clone()), [decided]);
    let general = window.blind.hear(Update::Problem("No word from heron-2".into()));
    assert_eq!(general, [Update::Problem(format!("No word from {SOMEONE}"))]);
}

/// A task that works with the model `name`.
fn given(name: &str) -> Task {
    let mut window = Window::default();
    window.task(0, TaskState::Working, true);
    let Content::Task(task) = window.blind.tasks["task_0"].content.clone() else { unreachable!("it is one") };
    Task { model: Some(model(name)), ..*task }
}

/// What a real server said, and errors of every kind.
fn ordinary() -> Vec<Update> {
    let failed = |text: &str| Refusal::Failed(text.into());
    let mut all: Vec<Update> = crate::recordings::lighthouse().into_iter().map(|told| told.update).collect();
    all.extend([
        Update::Problem("OpenCode didn't answer: wrong password.".into()),
        Update::Trouble(vec!["The list of conversations didn't load: disk full.".into()]),
        Update::Refused { ticket: Ticket(900), why: failed("disk full") },
        Update::Trouble(Vec::new()),
        Update::Offline("The server is gone.".into()),
    ]);
    all
}

#[test]
fn whoever_has_no_duel_never_notices_the_filter() {
    let mut blind = Blind::default();
    let offline = tracker::Update::Offline("There is no tracker.".into());
    assert_eq!(blind.hear_tracker(offline.clone()), (vec![offline], Vec::new()));
    // A request also when nobody has said whose it is.
    let ask = Ask::Approval(Approval { action: "shell".into(), ..Approval::default() });
    let request = Update::Asked(Request { id: "r".into(), session: Some("ses_new".into()), directory: None, ask });
    for update in std::iter::once(request).chain(ordinary()) {
        assert_eq!(blind.hear(update.clone()), [update]);
    }
    assert_eq!(blind.commands(), []);
}

#[test]
fn errors_are_told_at_once_before_anybody_has_said_anything() {
    let mut blind = Blind::default();
    for update in ordinary() {
        if matches!(update, Update::Problem(_) | Update::Trouble(_) | Update::Refused { .. } | Update::Offline(_)) {
            assert_eq!(blind.hear(update.clone()), [update]);
        }
    }
}

#[test]
fn ordinary_conversations_stay_as_they_are_beside_a_duel() {
    // One where all is known, and one where nobody knows yet what the models are called.
    let mut unsure = Window::default();
    unsure.pair(None);
    (0..2).for_each(|at| unsure.task(at, TaskState::Working, true));
    assert!(!unsure.blind.is_sure());
    for mut window in [running(), unsure] {
        let mut asked = 0;
        for update in ordinary() {
            let mut told = window.blind.hear(update.clone());
            // A thread's request can come before the thread, and is told as soon as that is known.
            asked += usize::from(matches!(update, Update::Asked(_)));
            told.retain(|one| !matches!(one, Update::Asked(_)));
            if !matches!(update, Update::Asked(_)) {
                assert_eq!(told, [update]);
            }
        }
        assert!(asked > 0);
        assert!(window.blind.requests.iter().all(|(whole, told)| whole == told));
    }
}

#[test]
fn a_request_waits_only_as_long_as_somebody_may_still_say_whose_it_is() {
    let ask = Ask::Approval(Approval { action: "heron-2".into(), ..Approval::default() });
    let from = |session: &str| {
        let session = Some(session.to_owned());
        Update::Asked(Request { id: "r".into(), session, directory: None, ask: ask.clone() })
    };
    // Without a tracker, the list of all conversations says that there is no attempt.
    let mut window = Window::default();
    window.hear(from("ses_new"));
    assert!(held(window.store.request("r").unwrap()).is_some());
    window.hear(Update::AllSessions);
    assert_eq!(Update::Asked(window.store.request("r").unwrap().clone()), from("ses_new"));
    // The harness looked for the conversation, and there is none.
    let mut window = running();
    window.hear(from("ses_new"));
    assert!(held(window.store.request("r").unwrap()).is_some());
    window.hear(Update::Gone("ses_new".into()));
    assert!(!held(window.store.request("r").unwrap()).is_some());
    // After a break, an attempt may be there that nobody has told of yet.
    let mut window = Window::default();
    window.hear(Update::AllSessions);
    window.hear(Update::Connected);
    window.hear(from(&session(0)));
    no_name(&window.told);
    // A subagent of an attempt that is gone still belongs to it.
    let mut window = running();
    window.told.clear();
    let child = Session { id: "ses_child".into(), parent: Some(session(0)), ..Session::default() };
    window.hear(Update::Session(Box::new(child)));
    window.hear(Update::Gone("ses_child".into()));
    window.hear(from("ses_child"));
    no_name(&window.told);
}
