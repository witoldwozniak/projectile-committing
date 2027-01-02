//! Recorded data for the scenes and tests: five projects with their channels, and a night in which three of them worked.
//! The conversation with the Coordinator is the one in [`recordings::lighthouse`].

use types::agents::Place as Folder;
use types::recordings::{self, LIGHTHOUSE_COORDINATOR, Told};
use types::tracker::{
    self, Author, Bookmark, Content, Event, Happened, LeadsTo, MessageRef, ProjectState, Record, Reminder, Report,
    Task, TaskState, sample,
};
use types::{COORDINATOR, Outcome, Project, Session, Time, Update};

use crate::bits::{HOUR, MINUTE};

pub const PROJECTS: [&str; 5] = ["Lighthouse", "Garden", "Harbor", "Orchard", "Museum"];
/// How many events the night has.
pub const EVENTS: usize = 200;

pub fn folder(project: &str) -> String {
    format!("/work/{}", project.to_lowercase())
}

/// A picture that a project has of its own: a flower.
const PICTURE: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 36 36'%3E\
    %3Crect width='36' height='36' fill='%23285c3a'/%3E%3Cg fill='%23f2a7c3'%3E%3Ccircle cx='18' cy='10' r='6'/%3E\
    %3Ccircle cx='10' cy='18' r='6'/%3E%3Ccircle cx='26' cy='18' r='6'/%3E%3Ccircle cx='18' cy='26' r='6'/%3E%3C/g%3E\
    %3Ccircle cx='18' cy='18' r='5' fill='%23ffd54a'/%3E%3C/svg%3E";

/// The time at which the recording ends. Everything here is told from there.
fn now() -> Time {
    recordings::lighthouse().last().expect("the recording has updates").at
}

/// A thread of `parent` that ended `ago` before now.
pub fn thread(id: &str, parent: &str, title: &str, ago: Time, outcome: Option<Outcome>) -> Session {
    let ended = now() - ago;
    Session {
        id: id.into(),
        parent: Some(parent.into()),
        title: title.into(),
        directory: folder(PROJECTS[0]),
        created: ended - 20 * MINUTE,
        idle: outcome.map(|_| ended),
        outcome,
        ..Session::default()
    }
}

fn session(session: Session) -> Update {
    Update::Session(Box::new(session))
}

fn works(id: &str) -> Update {
    Update::Works { session: id.into(), works: true }
}

/// What the harness told: the projects, a Coordinator with four Workers and twelve finished ones, and a conversation in
/// each of the others.
pub fn told() -> Vec<Told> {
    let mut told = recordings::lighthouse();
    for one in &mut told {
        if let Update::Session(info) = &mut one.update
            && info.id == LIGHTHOUSE_COORDINATOR
        {
            info.agent = Some(COORDINATOR.into());
        }
    }
    let ids: Vec<String> = told
        .iter()
        .filter_map(|told| match &told.update {
            Update::Projects(projects) => projects.first().map(|project| project.id.clone()),
            _ => None,
        })
        .collect();
    let lighthouse = ids.last().expect("the recording has its project").clone();
    let project = |name: &str| Project {
        id: if name == PROJECTS[0] { lighthouse.clone() } else { format!("prj_{}", name.to_lowercase()) },
        name: name.into(),
        directory: folder(name),
        picture: (name == PROJECTS[1]).then(|| PICTURE.to_owned()),
        color: (name == PROJECTS[4]).then(|| "yellow".to_owned()),
    };
    let mut all = vec![Update::Projects(PROJECTS.iter().map(|name| project(name)).collect())];
    let done = Some(Outcome::Succeeded);
    let root = LIGHTHOUSE_COORDINATOR;
    all.push(session(thread("ses_land", root, "land", 0, None)));
    all.push(session(thread("ses_night_sky", root, "night-sky", 0, None)));
    all.push(session(thread("ses_player_guide", root, "player-guide", 5 * MINUTE, done)));
    all.push(session(thread("ses_stairs", root, "stairs", 40 * MINUTE, Some(Outcome::Failed))));
    all.extend(["ses_land", "ses_night_sky"].map(works));
    for (at, name) in
        ["door", "waves", "gulls", "lamp-oil", "fog", "rocks", "boat", "keeper", "map", "radio", "storm", "bell"]
            .into_iter()
            .enumerate()
    {
        all.push(session(thread(&format!("ses_old_{name}"), root, name, (26 + at as Time) * HOUR, done)));
    }
    for (at, name) in PROJECTS.iter().enumerate().skip(1) {
        let idle = now() - at as Time * 3 * HOUR;
        all.push(session(Session {
            id: format!("ses_{}", name.to_lowercase()),
            project: Some(project(name).id),
            title: "coordinator".into(),
            directory: folder(name),
            // One project only has a conversation from before it had a Coordinator.
            agent: (*name != "Garden").then(|| COORDINATOR.into()),
            created: idle - HOUR,
            idle: Some(idle),
            // The user has seen what the last two said.
            viewed: (at > 2).then_some(idle),
            outcome: done,
            ..Session::default()
        }));
    }
    all.push(Update::AllSessions);
    all.push(Update::Asked(types::Request { session: Some("ses_first_room".into()), ..recordings::approval() }));
    let at = now();
    told.extend(all.into_iter().map(|update| Told { at, update }));
    told
}

const GOALS: [&str; 12] = [
    "Write the player guide for the first room",
    "Draw the map of the coast",
    "Make the lamp turn at night",
    "Test the stairs with a full bag",
    "Move the weather into its own file",
    "Load the garden twice as fast",
    "Let the gulls land on the roof",
    "Fix the door that opens outward",
    "Name the plants in both languages",
    "Show the tides beside the clock",
    "Keep the harbor open in fog",
    "Count the boats only once",
];

/// An event of a task: the minutes after its start, who, what, in words, why, and where it leads.
type Step = (Time, Author, Happened, &'static str, Option<&'static str>, Option<LeadsTo>);

/// What the tracker knows after a night: 200 events in three projects, tasks, reports, a bookmark and reminders.
pub fn night() -> Vec<Record> {
    let now = now();
    let mut records = Vec::new();
    let project = |name: &str| format!("project_{}", name.to_lowercase());
    for name in &PROJECTS[..3] {
        let content = tracker::Project { name: (*name).into(), directory: folder(name), state: ProjectState::Active };
        records.push(sample(
            &project(name),
            Author::Program("tracker".into()),
            now - 90 * HOUR,
            Content::Project(content),
        ));
    }
    let mut events = 0;
    let mut add = |records: &mut Vec<Record>, event: Event| {
        events += 1;
        let id = format!("event_{events:03}");
        records.push(sample(&id, event.who.clone(), event.at, Content::Event(event)));
        events
    };
    // Eleven hours of work, a task every few minutes, until the events are as many as they should be.
    let mut at = 0;
    'night: loop {
        let of = project(PROJECTS[at % 3]);
        let (id, goal) = (format!("task_{at:02}"), GOALS[at % GOALS.len()]);
        let start = now - 11 * HOUR + at as Time * 11 * MINUTE;
        let (worker, boss) =
            (["ses_player_guide", "ses_garden", "ses_harbor"][at % 3], Author::Agent(LIGHTHOUSE_COORDINATOR.into()));
        let who = Author::Agent(worker.into());
        let pull = LeadsTo::PullRequest(format!("https://example.org/pull/{}", 100 + at));
        let mut steps: Vec<Step> = vec![(0, boss.clone(), Happened::Started, "Given to a Worker.", None, None)];
        let state = match at % 9 {
            4 => {
                let why = "The same test failed three times.";
                steps.push((7, who, Happened::Failed, "The check didn't pass.", Some(why), None));
                TaskState::Failed
            }
            7 => {
                steps.push((3, who.clone(), Happened::Asked, "May it push to the shared branch?", None, None));
                steps.push((5, Author::User, Happened::Answered, "Allowed once.", None, None));
                steps.push((8, who, Happened::Finished, "The check passes.", None, None));
                TaskState::Done
            }
            _ => {
                let why = "The other way needs a new package.";
                steps.push((4, who.clone(), Happened::Decided, "Keeps the format as it is.", Some(why), None));
                steps.push((6, who, Happened::Finished, "The check passes.", None, None));
                steps.push((9, boss, Happened::Merged, "Merged after a review.", None, Some(pull)));
                TaskState::Done
            }
        };
        let task = Task {
            project: of.clone(),
            issue: None,
            goal: goal.into(),
            agent: Some("builder".into()),
            model: None,
            permissions: None,
            place: Folder::Folder(folder(PROJECTS[at % 3])),
            check: "The tests pass.".into(),
            state,
            session: Some(worker.into()),
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: at as f64,
        };
        records.push(sample(
            &id,
            Author::Agent(LIGHTHOUSE_COORDINATOR.into()),
            start,
            Content::Task(Box::new(task.clone())),
        ));
        for (after, who, what, text, why, leads_to) in steps {
            let event = Event {
                project: of.clone(),
                task: Some(id.clone()),
                who,
                what,
                text: text.into(),
                why: why.map(str::to_owned),
                asks: None,
                leads_to,
                at: start + after * MINUTE,
            };
            if add(&mut records, event) == EVENTS {
                break 'night;
            }
        }
        if at % 6 == 5 {
            let on = MessageRef { session: LIGHTHOUSE_COORDINATOR.into(), message: "msg_1".into() };
            let event = Event {
                project: project(PROJECTS[0]),
                task: None,
                who: Author::Agent("ses_garden".into()),
                what: Happened::Wrote,
                text: "Told #coordinator that the map format has changed.".into(),
                why: None,
                asks: None,
                leads_to: Some(LeadsTo::Message(on)),
                at: start + 2 * MINUTE,
            };
            if add(&mut records, event) == EVENTS {
                break;
            }
        }
        at += 1;
    }
    for (at, (goal, state)) in [
        ("Choose the lamp for the first room", TaskState::NeedsUser),
        ("Paint the sky behind the tower", TaskState::Working),
        ("Record the sound of the bell", TaskState::Next),
        ("Write the second room", TaskState::Next),
    ]
    .into_iter()
    .enumerate()
    {
        let of = records.iter().find_map(|record| match &record.content {
            Content::Task(task) => Some((**task).clone()),
            _ => None,
        });
        let task = Task { goal: goal.into(), state, position: at as f64, ..of.expect("the night had tasks") };
        records.push(sample(&format!("task_next_{at}"), Author::User, now, Content::Task(Box::new(task))));
    }
    for (at, name) in PROJECTS[..2].iter().enumerate() {
        let report = Report {
            project: project(name),
            now: "Two Workers draw the land and the night sky.".into(),
            waits: if at == 0 { "Which lamp stands in the first room?".into() } else { String::new() },
            next: "The second room, once the first one is merged.".into(),
        };
        let by = Author::Agent(LIGHTHOUSE_COORDINATOR.into());
        records.push(sample(
            &format!("report_{at}"),
            by,
            now - (12 + 30 * at as Time) * MINUTE,
            Content::Report(report),
        ));
    }
    let on = first_message();
    let mark = Bookmark { on: on.clone(), note: String::new() };
    records.push(sample("bookmark_1", Author::User, now - HOUR, Content::Bookmark(mark)));
    let reminder = Reminder { on, at: now + 3 * HOUR, note: "Look at the guide once more".into(), done: false };
    records.push(sample("reminder_1", Author::User, now - HOUR, Content::Reminder(reminder)));
    records
}

/// What [`busy`] has that is done: builders, and after them their reviewers.
const BUILT: [&str; 9] = [
    "fog-bell",
    "tide-clock",
    "boat-paint",
    "rope-ladder",
    "oil-store",
    "signal-flags",
    "sea-chart",
    "wind-vane",
    "log-book",
];

/// A day with several agents at once: a thread of the main channel for each, with its task. Two work, and one failed. The first
/// `done` are done, each with a pull request that nobody merged yet.
pub fn busy(done: usize) -> (Vec<Update>, Vec<Record>) {
    let (mut told, mut records) = (Vec::new(), Vec::new());
    let of = tracker::Project { name: PROJECTS[0].into(), directory: folder(PROJECTS[0]), state: ProjectState::Active };
    let by = Author::Program("tracker".into());
    records.push(sample("project_lighthouse", by, now() - 90 * HOUR, Content::Project(of)));
    let mut add = |name: &str, role: &str, state: TaskState, ago: Time, pull: Option<String>| {
        let id = format!("ses_{}", name.replace('-', "_"));
        let outcome = if state == TaskState::Working { None } else { Some(Outcome::Succeeded) };
        told.push(session(thread(&id, LIGHTHOUSE_COORDINATOR, name, ago, outcome)));
        if outcome.is_none() {
            told.push(works(&id));
        }
        records.extend(tasked(&id, role, state, now() - ago, pull));
    };
    for name in ["lamp-motor", "stone-path"] {
        add(name, "builder", TaskState::Working, 0, None);
    }
    add("weather-mast", "builder", TaskState::Failed, 12 * MINUTE, None);
    let reviews = BUILT.iter().enumerate().map(|(at, name)| (at, format!("{name}-review"), "reviewer"));
    let built = BUILT.iter().enumerate().map(|(at, name)| (at, (*name).to_owned(), "builder"));
    for (nth, (at, name, role)) in built.chain(reviews).take(done).enumerate() {
        add(&name, role, TaskState::Done, (3 + 2 * nth as Time) * MINUTE, Some(pull(at)));
    }
    (told, records)
}

/// The address of a pull request.
pub fn pull(number: usize) -> String {
    format!("https://example.org/pull/{number}")
}

/// The task of the thread `id`, in the state that it got `at` that time. A reviewer says in the timeline what it thinks of `pull`,
/// and a builder has it in its task.
pub fn tasked(id: &str, role: &str, state: TaskState, at: Time, pull: Option<String>) -> Vec<Record> {
    let (task, who) = (format!("task_{id}"), Author::Agent(id.to_owned()));
    let reviews = role == "reviewer";
    let content = Task {
        project: "project_lighthouse".into(),
        issue: None,
        goal: "Keep the lighthouse in order".into(),
        agent: Some(role.into()),
        model: None,
        permissions: None,
        place: Folder::Folder(folder(PROJECTS[0])),
        check: "The tests pass.".into(),
        state,
        session: Some(id.into()),
        commits: Vec::new(),
        pull_requests: pull.iter().filter(|_| !reviews).cloned().collect(),
        position: 1.0,
    };
    let boss = Author::Agent(LIGHTHOUSE_COORDINATOR.into());
    let mut records = vec![sample(&task, boss, at, Content::Task(Box::new(content)))];
    if let Some(pull) = pull.filter(|_| reviews) {
        records.push(about(&format!("event_judged_{id}"), &task, who, Happened::Decided, &pull, at));
    }
    records
}

/// An event of the task `task` that leads to the pull request `pull`.
pub fn about(id: &str, task: &str, who: Author, what: Happened, pull: &str, at: Time) -> Record {
    let event = Event {
        project: "project_lighthouse".into(),
        task: Some(task.into()),
        who: who.clone(),
        what,
        text: "About a pull request".into(),
        why: None,
        asks: None,
        leads_to: Some(LeadsTo::PullRequest(pull.into())),
        at,
    };
    sample(id, who, at, Content::Event(event))
}

/// The user's word that a task stops.
pub fn stopped(task: &str) -> Record {
    let event = Event {
        project: format!("project_{}", PROJECTS[0].to_lowercase()),
        task: Some(task.into()),
        who: Author::User,
        what: Happened::Failed,
        text: "Stopped it.".into(),
        why: None,
        asks: None,
        leads_to: None,
        at: now(),
    };
    sample(&format!("event_stops_{task}"), Author::User, now(), Content::Event(event))
}

/// What a Worker asks in [`asks`].
pub const QUESTION: &str = "The guide names two ways to the lamp room: the stairs in the tower, and the ladder outside. The \
    ladder is shorter, but the photos of last spring show rust on it. Shall the guide name both, or only the stairs?";

/// The Worker of `task` in `session` asks the user something, and ends its turn.
pub fn asks(task: &str, session: &str) -> Record {
    let mut record = gives(task, 0, QUESTION);
    let Content::Event(event) = &mut record.content else { unreachable!("it is an event") };
    event.who = Author::Agent(session.into());
    record.made.by = event.who.clone();
    record
}

/// The event that says what a task gives its agent, before the user starts it again. `at` counts the minutes from the end.
pub fn gives(task: &str, at: Time, why: &str) -> Record {
    let boss = Author::Agent(LIGHTHOUSE_COORDINATOR.into());
    let event = Event {
        project: format!("project_{}", PROJECTS[0].to_lowercase()),
        task: Some(task.into()),
        who: boss.clone(),
        what: Happened::Asked,
        text: "Start this task?".into(),
        why: Some(why.into()),
        asks: None,
        leads_to: None,
        at: now() + at * MINUTE,
    };
    sample(&format!("event_gives_{at}"), boss, now() + at * MINUTE, Content::Event(event))
}

/// As much as a heavy user has: 30 projects with 500 threads and 400 models, 1,834 records and 5,000 messages.
#[cfg(test)]
pub fn heaps() -> (Vec<Update>, Vec<Record>) {
    let project = |at: usize| Project {
        id: format!("prj_{at:02}"),
        name: format!("Project {at:02}"),
        directory: format!("/work/{at:02}"),
        ..Project::default()
    };
    let mut told = vec![Update::Projects((0..30).map(project).collect())];
    let models = (0..400).map(|at| types::Model {
        provider: "p".into(),
        id: format!("m{at}"),
        name: format!("Model {at}"),
        ..Default::default()
    });
    let catalog = types::Catalog { models: models.collect(), ..Default::default() };
    for at in 0..30 {
        let directory = format!("/work/{at:02}");
        told.push(Update::Catalog { directory: directory.clone(), catalog: Ok(catalog.clone()) });
        told.push(session(Session {
            id: format!("ses_{at:02}"),
            project: Some(format!("prj_{at:02}")),
            title: "coordinator".into(),
            directory,
            created: now() - HOUR,
            ..Session::default()
        }));
    }
    for at in 0..500 {
        let parent = format!("ses_{:02}", at % 30);
        let thread = thread(&format!("ses_{at:02}_thread"), &parent, &format!("thread {at}"), HOUR, None);
        told.push(session(Session { directory: format!("/work/{:02}", at % 30), ..thread }));
    }
    let message = |at: usize| {
        let text = format!("Message {at}: the lamp turns and the boat comes home. {}", "More about it. ".repeat(20));
        types::Message::User(types::UserMessage {
            id: format!("msg_{at}"),
            created: Some(now()),
            text,
            ..Default::default()
        })
    };
    let messages = (0..5_000).map(message).collect();
    told.push(Update::Messages { session: "ses_00".into(), messages, older: false });
    told.push(Update::AllSessions);
    let event = |at: usize| Event {
        project: "project_00".into(),
        task: None,
        who: Author::User,
        what: Happened::Decided,
        text: format!("Decision {at}"),
        why: None,
        asks: None,
        leads_to: None,
        at: now() - at as Time * MINUTE,
    };
    let mut records: Vec<Record> = (0..1_734)
        .map(|at| sample(&format!("event_{at:04}"), Author::User, now(), Content::Event(event(at))))
        .collect();
    // The dear ones: each asks for the newest words of its message.
    records.extend((0..100).map(|at| {
        let on = MessageRef { session: "ses_00".into(), message: format!("msg_{at}") };
        sample(&format!("mark_{at:03}"), Author::User, now(), Content::Bookmark(Bookmark { on, note: String::new() }))
    }));
    (told, records)
}

/// The first message that the user wrote in the recording.
pub fn first_message() -> MessageRef {
    let store = recordings::store(&recordings::lighthouse());
    let message = store.talk(LIGHTHOUSE_COORDINATOR).and_then(|talk| talk.messages.first()).expect("it has messages");
    MessageRef { session: LIGHTHOUSE_COORDINATOR.into(), message: message.id().to_owned() }
}
