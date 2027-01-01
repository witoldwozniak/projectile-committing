//! Pictures of the view, from the recorded conversation and from one made here, which has what no recording can: what the
//! tracker knows, and thousands of messages.

use host::{Place, Scene, Stage};
use look::{Look, motion, space};
use rune::{Cx, El, Tx, col, row};
use serde_json::json;
use types::tracker::{self, Author, Bookmark, Content, Edit, MessageRef, Reaction, Reply as Answers};
use types::{
    Attachment, Change, ChangeKind, Failure, Item, Message, ModelChoice, Notice, Part, Reply, Session, Step, StepState,
    Time, Update, UserMessage, recordings,
};

use crate::actions::{On, begin_reply, open_all};
use crate::state::{Asks, Seen, Step as Back, Way, Writing};
use crate::{ConversationHost, State, hear, poll, view};

pub(crate) type Window = Stage<State>;

impl ConversationHost for Window {
    fn conversation(&self) -> &State {
        &self.part
    }
    fn conversation_mut(&mut self) -> &mut State {
        &mut self.part
    }
    fn waker(&self) -> rune::Waker {
        std::sync::Arc::new(|| {})
    }
    fn tab_name(&self, item: &Item) -> String {
        format!("{item:?}")
    }
    fn has_tab(&self, _: &str, item: &Item) -> bool {
        self.kept
            .get(TABS)
            .and_then(|tabs| tabs.as_array())
            .is_some_and(|tabs| tabs.iter().any(|tab| tab.as_str() == Some(&*self.tab_name(item))))
    }
}

/// Where the window of a scene keeps the names of its tabs.
pub(crate) const TABS: &str = "tabs";

type Make = fn(Look) -> Window;

/// The scenes that show `view` and nothing else: name, what there is to see, size, and what is drawn.
const PLAIN: [(&str, &str, (f32, f32), Make); 30] = [
    ("conversation/coordinator", "A Coordinator's channel, with many Workers behind it", (760.0, 1100.0), coordinator),
    ("conversation/coordinator-phone", "The same on a phone", (390.0, 844.0), |look| coordinator(look.for_touch())),
    ("conversation/coordinator-work", "The same with all work shown", (760.0, 1100.0), with_work),
    ("conversation/opened", "The work of one answer, opened", (760.0, 1100.0), opened),
    (
        "conversation/asks-for-work",
        "A right click on an answer, which has work behind it",
        (760.0, 1100.0),
        asks_for_work,
    ),
    ("conversation/needs", "A request, a failed task and an error, each in sight", (760.0, 640.0), needs),
    ("conversation/silent", "A Worker that has said nothing to the user yet", (760.0, 260.0), silent),
    ("conversation/messages", "The recorded conversation", (760.0, 900.0), recorded),
    ("conversation/chat", "Folded turns, reactions, a closed reply thread, an answer", (877.0, 800.0), chat),
    ("conversation/streaming", "An answer as it is written, after some steps", (760.0, 520.0), streaming),
    ("conversation/working", "A step that runs, and a Worker", (760.0, 420.0), working),
    ("conversation/steps", "Every kind of step in an open turn, one of them failed", (760.0, 1000.0), steps),
    ("conversation/refused", "What the user refused, and what they answered", (760.0, 420.0), refused),
    ("conversation/cards", "Workers and the files that changed", (760.0, 520.0), cards),
    ("conversation/workers", "A Coordinator's own tools, and the Workers that it started", (760.0, 620.0), workers),
    ("conversation/writing", "A table, code, a list and links", (760.0, 860.0), writing),
    ("conversation/thread", "An open reply thread with its field", (760.0, 620.0), thread),
    ("conversation/edited", "Edited, deleted, being edited, and gone back", (760.0, 560.0), edited),
    ("conversation/rule", "A rule that an agent suggests out of a correction", (760.0, 420.0), rule),
    ("conversation/menu", "The bar over a message and all that can be done", (760.0, 640.0), menu),
    ("conversation/narrow", "In a narrow column", (340.0, 900.0), chat),
    ("conversation/failed", "What failed on the way, broke off, or leads somewhere else", (760.0, 640.0), failed),
    ("conversation/leads", "Where a link leads, before it opens", (360.0, 560.0), leads),
    ("conversation/overwrites", "Going back would overwrite files", (760.0, 560.0), overwrites),
    ("conversation/against", "A suggested rule that contradicts one that holds", (760.0, 440.0), |look| {
        against(look, None)
    }),
    ("conversation/meanwhile", "The user writes while a step runs", (760.0, 320.0), meanwhile),
    ("conversation/phone", "For fingers, after a tap on a message", (390.0, 844.0), phone),
    ("conversation/long", "5,000 messages", (760.0, 900.0), long),
    ("conversation/reading", "A long answer in a wide chat: text, a list, code, a table and a card", READING, reading),
    ("conversation/reading-narrow", "The same in a narrow one", (440.0, 2300.0), reading),
];

pub fn scenes() -> Vec<Scene> {
    let plain = PLAIN.into_iter().map(|(name, about, size, make)| Scene::new(name, about, size, make, draw));
    let moving = Scene::new("conversation/moves", "What moves. The buttons play it", (760.0, 620.0), moves, stage);
    plain.chain([moving]).collect()
}

#[cfg(test)]
pub(crate) fn made() -> Vec<(&'static str, Make)> {
    PLAIN.map(|(name, _, _, make)| (name, make)).to_vec()
}

pub(crate) const ROOM: &str = "ses_room";
/// December 28, 2026, 14:00 in UTC.
pub(crate) const START: Time = 1_798_466_400_000;
const MINUTE: Time = 60_000;

pub(crate) fn recorded(look: Look) -> Window {
    let place = Place::Session(recordings::LIGHTHOUSE_COORDINATOR.into());
    Stage::new(State::default(), look, &recordings::lighthouse(), place)
}

pub(crate) fn draw(s: &Window, cx: &mut Cx<Window>) -> El {
    cx.press_on_return();
    let Place::Session(session) = &s.place else { unreachable!("a scene shows a session") };
    col().w_full().h_full().child(view(s, session))
}

/// A conversation with these messages.
pub(crate) fn with(look: Look, messages: Vec<Message>, records: Vec<tracker::Record>) -> Window {
    let mut s = Stage::new(State::default(), look, &[], Place::Session(ROOM.into()));
    let session = |id: &str, title: &str, agent: &str| Session {
        id: id.into(),
        title: title.into(),
        directory: "/work/lighthouse".into(),
        agent: Some(agent.into()),
        created: START,
        ..Session::default()
    };
    let worker = |id: &str, title: &str, agent: &str| Session {
        parent: Some(ROOM.into()),
        idle: Some(START + 9 * MINUTE),
        ..session(id, title, agent)
    };
    for one in [
        session(ROOM, "coordinator", "coordinator"),
        worker("ses_first", "first-room", "builder"),
        worker("ses_land", "land", "builder"),
        worker("ses_sky", "night-sky", "builder"),
        worker("ses_guide", "player-guide", "reviewer"),
    ] {
        s.hear(Update::Session(Box::new(one)));
    }
    s.hear(Update::Works { session: "ses_land".into(), works: true });
    let failed = Session { outcome: Some(types::Outcome::Failed), ..worker("ses_sky", "night-sky", "builder") };
    s.hear(Update::Session(Box::new(failed)));
    s.hear(Update::Asked(types::Request { session: Some("ses_first".into()), ..recordings::approval() }));
    s.hear(Update::Messages { session: ROOM.into(), messages, older: false });
    s.hear_tracker(tracker::Update::All(records));
    s.now = START + 34 * MINUTE;
    s
}

/// The same with all work shown.
pub(crate) fn at_work(mut s: Window) -> Window {
    s.part.room_mut(ROOM).work = true;
    s
}

pub(crate) fn user(id: &str, minute: i64, text: &str) -> Message {
    let created = Some(START + minute * MINUTE);
    Message::User(UserMessage { id: id.into(), created, text: text.into(), ..Default::default() })
}

pub(crate) fn reply(id: &str, minute: i64, seconds: i64, parts: Vec<Part>) -> Message {
    let created = START + minute * MINUTE;
    Message::Reply(Box::new(Reply {
        id: id.into(),
        agent: Some("coordinator".into()),
        model: Some(ModelChoice { provider: "standin".into(), id: "large".into(), effort: None }),
        created,
        completed: Some(created + seconds * 1000),
        parts,
        ..Reply::default()
    }))
}

pub(crate) fn text(text: &str) -> Part {
    Part::Text { text: text.into() }
}

pub(crate) fn step(id: &str, tool: &str, title: &str, state: StepState) -> Step {
    Step { id: id.into(), tool: tool.into(), title: title.into(), state, ..Step::default() }
}

fn does(step: Step) -> Part {
    Part::Step(Box::new(step))
}

pub(crate) fn record(id: &str, by: Author, content: Content) -> tracker::Record {
    tracker::sample(id, by, START, content)
}

pub(crate) fn on(message: &str) -> MessageRef {
    MessageRef { session: ROOM.into(), message: message.into() }
}

pub(crate) fn reaction(id: &str, by: Author, message: &str, emoji: &str) -> tracker::Record {
    record(id, by, Content::Reaction(Reaction { on: on(message), emoji: emoji.into() }))
}

pub(crate) fn answers(id: &str, by: Author, message: &str, to: &str) -> tracker::Record {
    record(id, by, Content::Reply(Answers { on: on(to), message: message.into() }))
}

fn agent() -> Author {
    Author::Agent(ROOM.into())
}

pub(crate) fn edit(id: &str, message: &str, text: Option<&str>) -> tracker::Record {
    record(id, Author::User, Content::Edit(Edit { on: on(message), text: text.map(str::to_owned) }))
}

/// The conversation of docs/window.png.
pub(crate) fn chat(look: Look) -> Window {
    let messages = vec![
        user("m01", 2, "Write a player guide for the first room, and let someone cheap do the pictures."),
        reply(
            "m02",
            3,
            30,
            vec![
                Part::Reasoning { text: "Someone has to draw.".into(), started: START, completed: Some(START + 4000) },
                does(step("c1", "read", "docs/rooms.md", StepState::Done)),
            ],
        ),
        reply("m03", 3, 48, vec![text("The guide is on the display. The pictures went to a Worker in #player-guide.")]),
        user("m04", 7, "Which lamp?"),
        reply("m05", 8, 4, vec![text("The big one, for now.")]),
        user("m06", 8, "Take the small one."),
        reply("m07", 9, 9, vec![text("The small one. I changed it in the guide.")]),
        user("m08", 11, "We changed the map format today. Your map view reads the old one."),
        reply("m09", 12, 3, vec![text("Thanks. I gave that to `#land`.")]),
        user("m10", 14, "Is the lamp test done?"),
        reply(
            "m11",
            15,
            3,
            vec![text("It needs you. I opened #first-room on the display so that you can talk to that Worker.")],
        ),
    ];
    let records = vec![
        reaction("r1", agent(), "m01", "👍"),
        reaction("r2", Author::User, "m03", "🎉"),
        reaction("r3", agent(), "m08", "👀"),
        reaction("r4", Author::User, "m08", "👀"),
        answers("a1", Author::User, "m04", "m03"),
        answers("a2", Author::User, "m06", "m05"),
        answers("a3", agent(), "m09", "m08"),
        record("b1", Author::User, Content::Bookmark(Bookmark { on: on("m03"), note: String::new() })),
    ];
    let mut s = with(look, messages, records);
    s.part.room_mut(ROOM).news = Some("m09".into());
    s
}

fn failed(look: Look) -> Window {
    let failure =
        |message: &str| Failure { kind: "test".into(), message: message.into(), used_up: None, stopped: false };
    let tests = |id: &str| Step {
        error: Some("2 of 40 tests failed".into()),
        ..step(id, "shell", "Run the tests", StepState::Failed)
    };
    let mut cut = reply("m07", 8, 0, vec![text("The harbor needs")]);
    if let Message::Reply(reply) = &mut cut {
        reply.completed = None;
    }
    let ended =
        Notice { id: "m09".into(), ends_turn: true, failure: Some(failure("No credit left.")), ..Notice::default() };
    let sketch = does(step("c3", "write", "harbor.svg", StepState::Stopped));
    let mut stopped = reply("m11", 10, 9, vec![text("I draw the piers first."), sketch]);
    if let Message::Reply(reply) = &mut stopped {
        reply.failure = Some(Failure { stopped: true, ..failure("It was stopped here.") });
    }
    let link = "Sign in at [https://bank.example](https://evil.example/x) first.";
    let messages = vec![
        user("m01", 1, "Is it tested?"),
        reply("m02", 2, 30, vec![does(tests("c1"))]),
        reply("m03", 3, 9, vec![text("All tests pass, I will run them once more."), does(tests("c2"))]),
        user("m04", 5, "Where do I pay?"),
        reply("m05", 5, 9, vec![text(link)]),
        user("m06", 8, "What about the harbor?"),
        cut,
        user("m08", 9, "Go on."),
        Message::Notice(ended),
        user("m10", 10, "Draw the whole harbor."),
        stopped,
    ];
    at_work(with(look, messages, Vec::new()))
}

/// The address is long, names another host before its own, and has a letter that only looks like a Latin one.
fn leads(look: Look) -> Window {
    let address = format!("https://harbor.example@b\u{430}nk.example/{}", "sign-in/".repeat(300));
    let messages = vec![user("m01", 1, "Where do I pay?"), reply("m02", 1, 9, vec![text("At the harbor.")])];
    let mut s = with(look, messages, Vec::new());
    s.part.room_mut(ROOM).leads_to = Some(crate::links::Leads::new(&address));
    s
}

fn meanwhile(look: Look) -> Window {
    let runs = step("c1", "shell", "Run the tests", StepState::Running);
    let mut s = with(look, vec![user("m01", 1, "Is it tested?")], Vec::new());
    write_on(&mut s, "m02", vec![does(runs)]);
    let wrote = Box::new(user("m03", 3, "Mind the wind."));
    s.hear(Update::Message { session: ROOM.into(), message: wrote });
    at_work(s)
}

fn phone(look: Look) -> Window {
    let mut s = chat(look.for_touch());
    s.part.room_mut(ROOM).pointed = Some("m08".into());
    s
}

fn write_on(s: &mut Window, id: &str, parts: Vec<Part>) {
    write_at(s, id, 2, parts);
}

pub(crate) fn write_at(s: &mut Window, id: &str, minute: i64, parts: Vec<Part>) {
    let Message::Reply(mut one) = reply(id, minute, 0, parts) else { unreachable!() };
    one.completed = None;
    s.hear(Update::Message { session: ROOM.into(), message: Box::new(Message::Reply(one)) });
    s.hear(Update::Works { session: ROOM.into(), works: true });
}

fn streaming(look: Look) -> Window {
    let first = does(step("c1", "read", "docs/rooms.md", StepState::Done));
    let said = "I read the rooms first.";
    let messages = vec![user("m01", 1, "How bright is the lamp?"), reply("m02", 2, 9, vec![text(said), first])];
    let mut s = with(look, messages, Vec::new());
    let words = "The lamp in the first room is lit **from dusk on**. It fades over the night:\n\n- at 18:00 it is bright\n- at mid";
    write_on(&mut s, "m03", vec![text(words)]);
    at_work(s)
}

fn working(look: Look) -> Window {
    let started = Step { thread: Some("ses_land".into()), ..step("c1", "subagent", "land", StepState::Done) };
    let messages = vec![user("m01", 1, "Draw the land and run the tests."), reply("m02", 2, 9, vec![does(started)])];
    let mut s = with(look, messages, Vec::new());
    write_on(&mut s, "m03", vec![does(step("c2", "shell", "Run the tests", StepState::Running))]);
    at_work(s)
}

pub(crate) fn change(path: &str, added: u32, removed: u32) -> Change {
    let patch = format!(
        "--- {path}\n+++ {path}\n@@ -1,3 +1,3 @@\n # The first room\n \n-Bring a lamp.\n+Bring the small lamp.\n"
    );
    Change { path: path.into(), change: ChangeKind::Modified, added, removed, patch: Some(patch) }
}

pub(crate) fn all_steps() -> Vec<Part> {
    use StepState::{Done, Failed};
    let list = "rooms.md\nguide.md\n";
    let steps = vec![
        Step { output: "1: # Rooms".into(), ..step("c01", "read", "docs/rooms.md", Done) },
        Step {
            input: json!({"command": "ls docs"}),
            output: list.into(),
            ..step("c02", "shell", "List the documents", Done)
        },
        Step { output: "docs/rooms.md:3".into(), ..step("c03", "grep", "lamp", Done) },
        Step { input: json!({"content": "# The first room"}), ..step("c04", "write", "docs/guide.md", Done) },
        Step { changes: vec![change("docs/guide.md", 1, 1)], ..step("c05", "edit", "docs/guide.md", Done) },
        Step { error: Some("File not found: docs/lamps.md".into()), ..step("c06", "read", "docs/lamps.md", Failed) },
        step("c07", "webfetch", "https://example.com/lamps", Done),
        Step { input: json!({"questions": [{"question": "Which lamp?"}]}), ..step("c08", "question", "", Done) },
        Step { thread: Some("ses_guide".into()), ..step("c09", "subagent", "player-guide", Done) },
        Step { input: json!({"file": "docs/guide.md"}), ..step("c10", "canvas_show", "", Done) },
        step("c11", "todowrite", "", Done),
        Step { input: json!({"room": 1}), ..step("c12", "light_lamp", "", Done) },
    ];
    let thought = Part::Reasoning {
        text: "The guide has to name the lamp.".into(),
        started: START,
        completed: Some(START + 3000),
    };
    std::iter::once(thought).chain(steps.into_iter().map(does)).collect()
}

/// A refusal, with and without words, what the role doesn't allow, and the answers to two questions.
pub(crate) fn refused(look: Look) -> Window {
    use StepState::{Denied, Done, Refused};
    let asked = json!({"questions": [{"question": "Which light, and where?"}]});
    let steps = vec![
        Step { said: Some("Read the plan first.".into()), ..step("c01", "shell", "Delete the old plan", Refused) },
        step("c02", "shell", "Light the lamp", Refused),
        step("c03", "shell", "Measure the wind", Denied),
        Step { input: asked, said: Some("Warm white · Pier".into()), ..step("c04", "question", "", Done) },
    ];
    let messages = vec![
        user("m01", 1, "Light the pier."),
        reply("m02", 2, 50, steps.into_iter().map(does).collect()),
        reply("m03", 3, 14, vec![text("The pier is lit in warm white.")]),
    ];
    let mut s = with(look, messages, Vec::new());
    s.part.room_mut(ROOM).open.insert("turn-m01".to_owned());
    at_work(s)
}

fn steps(look: Look) -> Window {
    let messages = vec![
        user("m01", 1, "Write a guide for the first room."),
        reply("m02", 2, 50, all_steps()),
        reply("m03", 3, 14, vec![text("The guide is written.")]),
    ];
    let mut s = with(look, messages, Vec::new());
    let room = s.part.room_mut(ROOM);
    let open = |step: &str| format!("step-{ROOM}-{step}");
    room.open.extend(["turn-m01".to_owned(), open("c02"), open("c05")]);
    let files = rune_kit::diff::parse(&change("docs/guide.md", 1, 1).patch.expect("it has one"));
    room.diffs.insert(open("c05"), rune_kit::diff::DiffState::new(files));
    at_work(s)
}

fn cards(look: Look) -> Window {
    let start = |id: &str, thread: &str, name: &str| {
        does(Step { thread: Some(thread.into()), ..step(id, "subagent", name, StepState::Done) })
    };
    let paths = ["docs/guide.md", "docs/rooms.md", "src/a/very/long/path/that/does/not/fit/lamp.rs", "src/map.rs"];
    let changes = paths.iter().zip([12, 3, 71, 1]).map(|(path, lines)| change(path, lines, lines / 3)).collect();
    let parts = vec![
        start("c1", "ses_first", "first-room"),
        start("c2", "ses_land", "land"),
        start("c3", "ses_sky", "night-sky"),
        start("c4", "ses_guide", "player-guide"),
        does(Step { changes, ..step("c5", "edit", "4 files", StepState::Done) }),
    ];
    let messages = vec![
        user("m01", 1, "Give the rooms to the Workers."),
        reply("m02", 2, 134, parts),
        reply("m03", 4, 14, vec![text("All four have their work, and I tidied up what they start from.")]),
    ];
    at_work(with(look, messages, Vec::new()))
}

fn workers(look: Look) -> Window {
    use types::tracker::{Task, TaskState};
    let does_it = |id: &str, tool: &str, input: serde_json::Value, output: &str| {
        does(Step { input, output: output.into(), ..step(id, tool, "", StepState::Done) })
    };
    let given = [
        ("first", "Light the first room", TaskState::NeedsUser),
        ("land", "Draw the land", TaskState::Working),
        ("sky", "Paint the night sky", TaskState::Failed),
        ("guide", "Write the player's guide", TaskState::Done),
    ];
    let mut parts: Vec<Part> = Vec::new();
    let mut records = Vec::new();
    for (at, (name, goal, state)) in given.into_iter().enumerate() {
        let (task, session) = (format!("task_{name}"), format!("ses_{name}"));
        let output =
            format!("Started {task}: the Worker {session} in /trees/{name}.\nEnd your turn: you get a message.");
        let input =
            json!({"goal": format!("{goal}.\nMind docs/rooms.md."), "why": "The user asked for it", "check": "Tests"});
        parts.push(does_it(&format!("c{at}"), "task_start", input, &output));
        records.push(tracker::sample(
            &task,
            Author::Agent(ROOM.into()),
            1,
            Content::Task(Box::new(Task {
                project: "project_1".into(),
                issue: None,
                goal: goal.into(),
                agent: None,
                model: None,
                permissions: None,
                place: types::agents::Place::Folder("/work".into()),
                check: String::new(),
                state,
                session: Some(session),
                commits: Vec::new(),
                pull_requests: Vec::new(),
                position: at as f64,
            })),
        ));
    }
    parts.push(does_it(
        "c7",
        "message_send",
        json!({"to": "ses_land", "text": "The harbor comes last."}),
        "That Worker gets it. An answer comes as a message, so don't wait for it.",
    ));
    parts.push(does_it(
        "c8",
        "merge_pull",
        json!({"pull": 12, "why": "The lamps can be seen now"}),
        "Merged as 0123456789. https://example.org/pull/12",
    ));
    let messages = vec![
        user("m01", 1, "Give the rooms to the Workers."),
        reply("m02", 2, 134, parts),
        reply("m03", 4, 14, vec![text("All four have their work.")]),
        Message::Notice(Notice {
            id: "m04".into(),
            text: "Failed: Paint the night sky. The folder for the pictures isn't there.".into(),
            about: Some("ses_sky".into()),
            ..Notice::default()
        }),
    ];
    let mut s = with(look, messages, records);
    s.part.room_mut(ROOM).open.extend(["turn-m01".to_owned(), format!("step-{ROOM}-c1")]);
    at_work(s)
}

/// A task that the Coordinator gave to the Worker `ses_{name}`.
pub(crate) fn task(name: &str, goal: &str, state: tracker::TaskState) -> tracker::Record {
    let task = tracker::Task {
        project: "project_1".into(),
        issue: None,
        goal: goal.into(),
        agent: None,
        model: None,
        permissions: None,
        place: types::agents::Place::Folder("/work".into()),
        check: String::new(),
        state,
        session: Some(format!("ses_{name}")),
        commits: Vec::new(),
        pull_requests: Vec::new(),
        position: 0.0,
    };
    record(&format!("task_{name}"), agent(), Content::Task(Box::new(task)))
}

/// What a Worker wrote down about the end of its task.
pub(crate) fn event(name: &str, minute: i64, what: tracker::Happened, words: &str) -> tracker::Record {
    let session = format!("ses_{name}");
    let event = tracker::Event {
        project: "project_1".into(),
        task: Some(format!("task_{name}")),
        who: Author::Agent(session.clone()),
        what,
        text: words.into(),
        why: None,
        asks: None,
        leads_to: Some(tracker::LeadsTo::Session(session.clone())),
        at: START + minute * MINUTE,
    };
    let at = event.at;
    tracker::sample(&format!("event_{name}"), Author::Agent(session), at, Content::Event(event))
}

/// The question with which a Worker ended its turn.
pub(crate) fn asks(name: &str, minute: i64, words: &str) -> tracker::Record {
    let mut record = event(name, minute, tracker::Happened::Asked, words);
    if let Content::Event(event) = &mut record.content {
        event.asks = Some(tracker::Asks::Answer);
    }
    record
}

pub(crate) fn notice(id: &str, words: &str) -> Message {
    Message::Notice(Notice { id: id.into(), text: words.into(), ..Notice::default() })
}

/// A message that a program sent to the agent.
pub(crate) fn from_program(id: &str, minute: i64, words: &str) -> Message {
    let Message::User(mut message) = user(id, minute, words) else { unreachable!() };
    message.by = types::Author::Program("tasks".into());
    Message::User(message)
}

fn thought(words: &str) -> Part {
    Part::Reasoning { text: words.into(), started: START, completed: Some(START + 3000) }
}

fn tool(id: &str, tool: &str, input: serde_json::Value, output: &str) -> Part {
    does(Step { input, output: output.into(), ..step(id, tool, "", StepState::Done) })
}

/// A morning in the channel of a Coordinator. Most of what happens there is between it and its Workers.
pub(crate) fn coordinator(look: Look) -> Window {
    use tracker::{Happened, TaskState};
    let given = [("first", "Light the first room"), ("land", "Draw the land"), ("sky", "Paint the night sky")];
    let start = |(name, goal): &(&str, &str)| {
        let output = format!("Started task_{name}: the Worker ses_{name} in /trees/{name}.");
        tool(&format!("start-{name}"), "task_start", json!({"goal": goal, "check": "The tests pass"}), &output)
    };
    let mut messages = vec![
        user("m010", 1, "Give the rooms to the Workers, and tell me when the harbor can be played."),
        reply("m011", 2, 40, std::iter::once(thought("Three rooms.")).chain(given.iter().map(start)).collect()),
        reply("m012", 3, 4, vec![text("Three Workers have the rooms. I merge each one once its review agrees.")]),
        notice("m013", "The instruction files changed, such as AGENTS.md. The agent has read them again."),
    ];
    // Between the Coordinator and its Workers.
    let between = |from: usize, minute: i64, who: &str, pull: u64| {
        let id = |at: usize| format!("m{:03}", from + at);
        let asks = json!({"to": format!("ses_{who}"), "text": "The harbor comes last, and mind the wind."});
        vec![
            notice(&id(0), &format!("{who}: Wrote a message")),
            reply(
                &id(1),
                minute,
                16,
                vec![
                    thought("Is that all of it?"),
                    tool(&format!("list-{from}"), "task_list", json!({}), "3 tasks"),
                    tool(&format!("send-{from}"), "message_send", asks, "That Worker gets it."),
                    text("(quiet)"),
                ],
            ),
            from_program(&id(2), minute + 1, &format!("Pull request #{pull} has passed its checks.")),
            reply(
                &id(3),
                minute + 1,
                6,
                vec![
                    tool(&format!("review-{from}"), "review_pull", json!({"pull": pull}), "This was round 1"),
                    text("(quiet)"),
                ],
            ),
        ]
    };
    messages.extend(between(20, 5, "first-room", 12));
    messages.extend(between(30, 9, "land", 13));
    messages.extend(between(40, 12, "night-sky", 14));
    messages.extend([
        notice("m050", "night-sky: Wrote a message"),
        reply(
            "m051",
            16,
            9,
            vec![
                tool(
                    "again",
                    "task_go_on",
                    json!({"task": "task_sky", "text": "Paint it without the folder."}),
                    "The Worker ses_sky goes on with the task task_sky.",
                ),
                text("The night sky has no pictures to start from. Its Worker paints them now."),
            ],
        ),
    ]);
    messages.extend(between(60, 18, "land", 15));
    let harbor =
        [("docs/harbor.md", 12), ("src/rooms/harbor.rs", 71)].map(|(path, lines)| change(path, lines, lines / 3));
    messages.extend([
        user("m070", 24, "Is the harbor lit?"),
        reply(
            "m071",
            24,
            5,
            vec![
                text("I look at it from the pier first."),
                does(step("c71", "read", "src/rooms/harbor.rs", StepState::Done)),
            ],
        ),
        reply(
            "m072",
            25,
            70,
            vec![
                text("The lamp is lit, but the crane hides it. I move the crane to the other quay."),
                does(Step { changes: harbor.into(), ..step("c72", "edit", "2 files", StepState::Done) }),
                does(step("c73", "shell", "Run the tests", StepState::Done)),
            ],
        ),
        reply(
            "m073",
            27,
            8,
            vec![text(
                "Yes, and now one can see it from the pier too. The harbor can be played from the first room on.",
            )],
        ),
    ]);
    messages.extend(between(80, 30, "first-room", 16));
    messages.push(notice("m090", "land: Wrote a message"));
    let records = vec![
        task("first", "Light the first room", TaskState::Done),
        task("land", "Draw the land", TaskState::Working),
        task("sky", "Paint the night sky", TaskState::Failed),
        event("sky", 15, Happened::Failed, "Paint the night sky: The folder for the pictures isn't there."),
    ];
    let mut s = with(look, messages, records);
    write_at(&mut s, "m091", 32, vec![does(step("c91", "shell", "Merge the land", StepState::Running))]);
    s
}

fn with_work(look: Look) -> Window {
    at_work(coordinator(look))
}

fn asks_for_work(look: Look) -> Window {
    let mut s = coordinator(look);
    open_all(&mut s, &On::new(ROOM, "m073"), Some([300.0, 560.0]));
    s
}

fn opened(look: Look) -> Window {
    let mut s = coordinator(look);
    s.part.room_mut(ROOM).open.insert("turn-m070".into());
    s
}

/// What the user must not miss, among work that they needn't see.
pub(crate) fn needs(look: Look) -> Window {
    let messages = vec![
        user("m01", 1, "Merge what is ready."),
        reply("m02", 2, 9, vec![tool("c1", "task_list", json!({}), "3 tasks")]),
        Message::Notice(Notice {
            id: "m03".into(),
            ends_turn: true,
            failure: Some(Failure {
                message: "The service is overloaded. Try again later.".into(),
                ..Failure::default()
            }),
            ..Notice::default()
        }),
        notice("m04", "night-sky: Wrote a message"),
        reply("m05", 6, 9, vec![tool("c2", "task_list", json!({}), "3 tasks"), text("(quiet)")]),
        user("m06", 8, "Then merge only the land."),
    ];
    let sky = "Paint the night sky: The folder for the pictures isn't there.";
    let records = vec![
        task("sky", "Paint the night sky", tracker::TaskState::Failed),
        event("sky", 5, tracker::Happened::Failed, sky),
        task("guide", "Write the guide for players", tracker::TaskState::NeedsUser),
        asks("guide", 9, "Write the guide for players: Is it for children too?"),
    ];
    let mut s = with(look, messages, records);
    let asks =
        vec![text("The land is ready. I merge it."), does(step("c3", "shell", "Merge the land", StepState::Waiting))];
    write_at(&mut s, "m07", 8, asks);
    s.hear(Update::Asked(types::Request { session: Some(ROOM.into()), ..recordings::approval() }));
    s
}

/// The thread of a Worker that is in the middle of its task.
pub(crate) fn silent(look: Look) -> Window {
    let messages = vec![
        from_program("m01", 1, "Your task: light the first room."),
        reply("m02", 1, 9, vec![does(step("c1", "read", "docs/rooms.md", StepState::Done))]),
    ];
    let mut s = with(look, messages, Vec::new());
    write_on(&mut s, "m03", vec![does(step("c2", "shell", "Run the tests", StepState::Running))]);
    s
}

fn writing(look: Look) -> Window {
    let words = "## The lamps\n\n| Room | Lamp | Checked |\n|---|---|---|\n| First | Small | Yes |\n| Harbor | None | No |\n\n\
                 The lamp is lit from dusk on, see [the guide](docs/guide.md) and [the web](https://example.com):\n\n\
                 ```rust\nfn lit(hour: u32) -> bool {\n    // From dusk to dawn.\n    hour >= 18 || hour < 6\n}\n```\n\n\
                 1. Take `lamp.rs`.\n2. Light it.\n   - Mind the *wind*.\n\n> Bring a lamp.\n";
    let mut shown = user("m01", 1, "Which rooms have a lamp? I attached the map.");
    if let Message::User(message) = &mut shown {
        message.files = vec![Attachment { name: "map.png".into(), mime: "image/png".into(), data: None }];
    }
    let mut refused = reply("m04", 5, 1, Vec::new());
    if let Message::Reply(reply) = &mut refused {
        let message = "This model can't make pictures.".into();
        reply.failure =
            Some(Failure { kind: "provider.invalid-request".into(), message, used_up: None, stopped: false });
    }
    let messages = vec![
        shown,
        reply("m02", 2, 12, vec![text(words)]),
        Message::Notice(Notice { id: "m025".into(), text: "The model is small now.".into(), ..Notice::default() }),
        user("m03", 5, "Draw the harbor too."),
        refused,
    ];
    with(look, messages, Vec::new())
}

/// A chat beside which the display is closed, on a large screen.
const READING: (f32, f32) = (1500.0, 1560.0);

/// What is read for a while: running text beside what needs the width.
pub(crate) fn reading(look: Look) -> Window {
    let words = "The lamp of the first room is lit from dusk on, and it stays lit until somebody puts it out or the oil \
                 is gone. That was the rule before, but nothing checked the oil, so a lamp could burn through the whole \
                 night with none left. I moved the check into `lit`, which every room asks already, and the harbor \
                 uses it now as well.\n\n\
                 Two things are different from what you asked for, and both are easy to turn back if you would rather \
                 have them as they were:\n\n\
                 - The lamp of the harbor is the large one. With the small one nobody could tell the crane from the \
                 quay, also not in a clear night, and the guide says that the harbor is where a player looks first.\n\
                 - A room without a window has no dusk, so there the lamp follows the clock of the house instead of \
                 the light outside.\n\
                 - Wind puts a small lamp out.\n\n\
                 ## How it is decided\n\n\
                 ```rust\nfn lit(room: &Room, hour: u32, oil: f32) -> bool {\n    // From dusk to dawn, while there is oil, and never in a room where the wind comes through an open door.\n    let dark = hour >= room.dusk || hour < room.dawn;\n    dark && oil > 0.0 && !room.windy\n}\n```\n\n\
                 | Room | Lamp | Lit from | Oil for | What a player sees first |\n|---|---|---|---|---|\n\
                 | First room | Small | Dusk | Two nights | The table with the map, and the door to the land |\n\
                 | Harbor | Large | Dusk | One night | The crane, the quay and the two boats that wait there |\n\
                 | Cellar | Small | Six o'clock | Four nights | Nothing, until the lamp is lit |\n\n\
                 ```diff\n-    hour >= 18 || hour < 6\n+    let dark = hour >= room.dusk || hour < room.dawn;\n+    dark && oil > 0.0 && !room.windy\n```\n\n\
                 > Bring a lamp, the guide says, and it means the small one: the large one is too heavy to carry up \
                 the stairs of the tower, where it would be needed most.\n\n\
                 The tests of all three rooms pass. I didn't touch the tower, because its lamp belongs to another task.";
    let asked = "The lamps burn all night also when the oil is gone, I saw it in the harbor yesterday and then again \
                 in the first room. Can you look at where that is decided and make it right for all rooms at once? \
                 The cellar has no window, so think of that too.";
    let paths = ["docs/guide.md", "src/rooms/harbor.rs", "src/lamp.rs"];
    let changes = paths.iter().zip([12, 3, 71]).map(|(path, lines)| change(path, lines, lines / 3)).collect();
    let parts = vec![does(Step { changes, ..step("c1", "edit", "3 files", StepState::Done) }), text(words)];
    at_work(with(look, vec![user("m01", 1, asked), reply("m02", 2, 134, parts)], Vec::new()))
}

fn thread(look: Look) -> Window {
    let mut s = chat(look);
    s.part.room_mut(ROOM).news = None;
    begin_reply(&mut s, &On::new(ROOM, "m03"));
    s
}

fn edited(look: Look) -> Window {
    let next = format!("The harbour comes next. {} has its map.", types::naming::name("#paint-the-lamp", "ses_paint"));
    let messages = vec![
        user("m01", 1, "Bring a lamp."),
        reply("m02", 2, 3, vec![text("I will.")]),
        user("m03", 3, "This was a mistake."),
        reply("m04", 4, 3, vec![text("All right.")]),
        user("m05", 5, &next),
        reply("m06", 6, 3, vec![text("Then the harbor.")]),
        user("m07", 7, "And the crane."),
        reply("m08", 8, 3, vec![text("And the crane.")]),
    ];
    let mut s = with(look, messages, vec![edit("e1", "m01", Some("Bring the *small* lamp.")), edit("e2", "m03", None)]);
    let known = s.store.session(ROOM).cloned().expect("it was made above");
    s.hear(Update::Session(Box::new(Session { rewound_to: Some("m07".into()), ..known })));
    let words = crate::actions::corrected(&next);
    s.part.room_mut(ROOM).edits.insert("m05".into(), Writing { edit: words, saving: false });
    s
}

/// A correction with a suggested rule, and one that was accepted already.
pub(crate) fn rule(look: Look) -> Window {
    let messages = vec![
        user("m01", 1, "No, the lamps are always small. Look at the guide first."),
        reply("m02", 2, 3, vec![text("I changed them back.")]),
    ];
    let rule = |id: &str, words: &str, state| {
        let from = on("m01");
        record(
            id,
            agent(),
            Content::Rule(tracker::Rule { project: None, text: words.into(), state, from, against: None }),
        )
    };
    let project = tracker::Project {
        name: "Lighthouse".into(),
        directory: "/work/lighthouse".into(),
        state: tracker::ProjectState::Active,
    };
    let records = vec![
        rule("rule_1", "Look at the guide before you change a lamp.", tracker::RuleState::Suggested),
        rule("rule_2", "Lamps are small.", tracker::RuleState::On),
        record("project_1", Author::User, Content::Project(project)),
    ];
    with(look, messages, records)
}

/// The suggestion contradicts the rule that holds, for all projects or for the one with this record.
pub(crate) fn against(look: Look, project: Option<&str>) -> Window {
    let mut s = rule(look);
    for (id, against, project) in [("rule_1", Some("rule_2"), None), ("rule_2", None, project)] {
        let mut record = s.store.records.get(id).cloned().expect("the scene has it");
        let Content::Rule(rule) = &mut record.content else { unreachable!() };
        (rule.against, rule.project) = (against.map(str::to_owned), project.map(str::to_owned));
        s.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
    s
}

pub(crate) fn overwrites(look: Look) -> Window {
    let messages = vec![
        user("m01", 1, "Light the harbor."),
        reply("m02", 2, 9, vec![text("It is lit.")]),
        user("m03", 4, "Now the stairs."),
        reply("m04", 5, 9, vec![text("They are lit too.")]),
    ];
    let mut s = with(look, messages, Vec::new());
    let way = Way::Back {
        to: "m03".into(),
        files: true,
        words: Some("Now the stairs.".into()),
        attached: Vec::new().into(),
        typed: false,
    };
    s.part.room_mut(ROOM).asks = Some(Asks {
        step: Back { session: ROOM.into(), way, overwrite: false },
        files: vec!["docs/stairs.md".into(), "src/lamps.rs".into()],
        unclear: vec!["Cargo.lock".into()],
        stays: vec!["local.env".into()],
        nothing: false,
        why: "This would overwrite files.".into(),
        rewound: None,
        seen: Seen::NotYet,
    });
    s
}

fn menu(look: Look) -> Window {
    let mut s = chat(look);
    open_all(&mut s, &On::new(ROOM, "m08"), None);
    s
}

/// Two messages for each question: 5,000 in all.
pub(crate) fn many(from: usize, to: usize) -> Vec<Message> {
    let one = |at: usize| {
        let id = format!("m{at:06}");
        let minute = at as i64 / 2 - 2500;
        match at % 2 {
            0 => user(&id, minute, &format!("Question {at}: how is the lamp in room {}?", at % 7)),
            _ => {
                let more = "It is lit from dusk on, and it fades over the night. ".repeat(at % 9);
                let read = does(step(&format!("c{at}"), "read", "docs/rooms.md", StepState::Done));
                reply(&id, minute, 20, vec![read, text(&format!("Answer {at}. {more}"))])
            }
        }
    };
    (from..to).map(one).collect()
}

fn long(look: Look) -> Window {
    with(look, many(0, 5000), Vec::new())
}

// What moves

pub(crate) fn moves(look: Look) -> Window {
    let messages = vec![user("m01", 1, "How bright is the lamp?"), reply("m02", 2, 5, vec![text("Bright enough.")])];
    let mut s = with(look, messages, Vec::new());
    poll(&mut s, &mut Tx::default());
    s
}

/// Tells `s` something, as the window does.
pub(crate) fn tell(s: &mut Window, update: Update, tx: &mut Tx) {
    s.hear(update.clone());
    hear(s, &update, tx);
    poll(s, tx);
}

/// The view with a button for each thing that happens to it.
pub(crate) fn stage(s: &Window, cx: &mut Cx<Window>) -> El {
    let button = |key: &'static str, does: fn(&mut Window, &mut Tx)| {
        look::button(&s.look, key, key).press_scale(motion::PRESSED).on_press(does)
    };
    let sent = button("Send", |s, tx| {
        let message = Box::new(user("m03", 3, "Then light the harbor too."));
        tell(s, Update::Message { session: ROOM.into(), message }, tx);
        tell(s, Update::Works { session: ROOM.into(), works: true }, tx);
    });
    let works = button("Work", |s, tx| {
        let parts = vec![
            does(step("c1", "read", "docs/harbor.md", StepState::Done)),
            does(step("c2", "shell", "Light the harbor", StepState::Running)),
        ];
        let Message::Reply(mut one) = reply("m04", 3, 9, parts) else { unreachable!() };
        one.completed = None;
        tell(s, Update::Message { session: ROOM.into(), message: Box::new(Message::Reply(one)) }, tx);
    });
    let done = button("Finish", |s, tx| {
        let steps = vec![
            does(step("c1", "read", "docs/harbor.md", StepState::Done)),
            does(step("c2", "shell", "Light the harbor", StepState::Done)),
        ];
        let answer = reply("m05", 3, 12, vec![text("The harbor is lit. You can see it from the window.")]);
        for message in [reply("m04", 3, 9, steps), answer] {
            tell(s, Update::Message { session: ROOM.into(), message: Box::new(message) }, tx);
        }
        tell(s, Update::Works { session: ROOM.into(), works: false }, tx);
    });
    let react = button("React", |s, _| {
        let one = reaction("r1", agent(), "m03", "👍");
        s.hear_tracker(tracker::Update::Record(Box::new(one)));
    });
    let bar = row().padding(space::S).gap(space::S).fill(s.look.side).child(sent).child(works).child(done).child(react);
    col().w_full().h_full().child(bar.w_full().shrink_by(0.0)).child(draw(s, cx))
}
