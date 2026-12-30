//! The whole window, used at random: clicks, keys, sizes, and news from a server, a tracker and the program that delivers,
//! which are all played here. Nothing may end the app, whatever comes when.
//!
//! What finds something is that not every step is polled and drawn. A click or a letter then acts on what was drawn before,
//! while the state behind it has changed. It isn't part of the normal tests: `dev/README.md` says how to run it.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use delivery::notices::{Choice, Kind, Notice, Opens};
use delivery::windows::{About, Problem, Told};
use host::Place;
use host::random::{Dice, Log, apart, numbers, side_by_side};
use opencode::testing::session;
use rune::{AppSpec, Env, Key, KeyEvent, Mods, Runtime};
use serde_json::{Value, json};
use types::agents::{self, DisplayRefusal, Entry, Terminal};
use types::tracker::{self as records, Author, Content, Happened, LeadsTo, MessageRef, Record, Tracker, sample};
use types::{Approval, Ask, Attachment, ChangeKind, Message, Moved, Refusal, Request, UserMessage};

use super::*;
use crate::kept::Kept;
use crate::launch::{Conversation, Launch};
use crate::parts::projects::delivery as notes;

mod rules;

/// How often something happens in one window, and how many windows are used when nobody sets the time.
const STEPS: usize = 200;
const WINDOWS: u64 = 48;

const SESSIONS: [&str; 3] = ["ses_a", "ses_b", "ses_c"];
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const FILES: [&str; 14] = [
    "docs/guide.md",
    "docs/rooms.csv",
    "src/lamp.rs",
    "docs/map.svg",
    "data.jsonl",
    "a.sheet.json",
    "b.slides.html",
    "c.excalidraw",
    "d.design.html",
    "e.blend",
    "notes.md",
    "f.pdf",
    "long.rs",
    "g.tsv",
];

#[test]
#[ignore = "a window doesn't do the same twice, so this could fail for a change that has nothing to do with it: dev/README.md"]
fn nothing_ends_the_window_whatever_comes_when() {
    if !apart("app::random::nothing_ends_the_window_whatever_comes_when") {
        return;
    }
    let work = |nth| {
        let used = numbers(WINDOWS, nth, side_by_side()).map(use_window).count();
        println!("{used} windows were used");
    };
    std::thread::scope(|threads| (0..side_by_side()).for_each(|nth| _ = threads.spawn(move || work(nth))));
}

// Who the window talks to

/// The tracker. It holds records, and answers when the test lets it.
#[derive(Default)]
struct Desk {
    says: Vec<records::Update>,
    asked: VecDeque<(Ticket, records::Change)>,
    tickets: u64,
    records: BTreeMap<String, Record>,
    revision: u64,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Desk>>);

impl Tracker for Shared {
    fn connect(&mut self, _: rune::Waker) {}
    fn send(&mut self, change: records::Change) -> Ticket {
        let mut desk = self.0.lock().unwrap();
        desk.tickets += 1;
        let ticket = Ticket(desk.tickets);
        desk.asked.push_back((ticket, change));
        ticket
    }
    fn poll(&mut self) -> Vec<records::Update> {
        std::mem::take(&mut self.0.lock().unwrap().says)
    }
}

impl Desk {
    fn put(&mut self, id: String, by: Author, content: Content) {
        self.revision += 1;
        let record = Record {
            changed_from: Some(self.records.get(&id).map_or(0, |old| old.revision)),
            revision: self.revision,
            ..sample(&id, by, 1_000 * self.revision as i64, content)
        };
        self.records.insert(id, record.clone());
        self.says.push(records::Update::Record(Box::new(record)));
    }

    fn take(&mut self, id: String) {
        if self.records.remove(&id).is_some() {
            self.revision += 1;
            self.says.push(records::Update::Removed { id, revision: self.revision });
        }
    }

    fn tell_all(&mut self) {
        self.says.push(records::Update::All(self.records.values().cloned().collect()));
    }

    /// Answers the oldest change.
    fn answer(&mut self, refuses: bool) {
        let Some((ticket, change)) = self.asked.pop_front() else { return };
        if refuses {
            let why = Refusal::Failed("The tracker refused it.".into());
            return self.says.push(records::Update::Refused { ticket, why });
        }
        match change {
            records::Change::Save { id, content, .. } => self.put(id, Author::User, content),
            records::Change::Remove { id, .. } => self.take(id),
        }
        self.says.push(records::Update::Done(ticket));
    }
}

/// The display of one session, as the plugin on the server keeps it.
#[derive(Default)]
struct Canvas {
    revision: u64,
    tabs: u64,
    front: usize,
    ratio: Option<f64>,
    /// The tab that is open, and all of them with what they show.
    sides: Vec<(String, Vec<(String, Value)>)>,
    /// The tabs that the person types in. No agent covers one.
    held: HashSet<String>,
}

impl Canvas {
    fn told(&mut self) -> Value {
        self.revision += 1;
        self.front = self.front.min(self.sides.len().saturating_sub(1));
        let tab = |(id, item): &(String, Value)| json!({"id": id, "item": item, "by": "agent", "shown": self.revision});
        let side =
            |(open, tabs): &(String, Vec<_>)| json!({"open": open, "tabs": tabs.iter().map(tab).collect::<Vec<_>>()});
        json!({
            "revision": self.revision, "next": self.tabs.max(1), "front": self.front,
            "ratio": self.ratio.unwrap_or(0.5), "sides": self.sides.iter().map(side).collect::<Vec<_>>(),
        })
    }

    fn show(&mut self, item: Value, beside: bool) {
        for (at, (open, tabs)) in self.sides.iter_mut().enumerate() {
            if let Some((id, _)) = tabs.iter().find(|(_, one)| *one == item) {
                open.clone_from(id);
                self.front = at;
                return;
            }
        }
        self.tabs += 1;
        let id = self.tabs.to_string();
        if self.sides.is_empty() || beside && self.sides.len() == 1 {
            self.sides.push((id.clone(), vec![(id, item)]));
            self.front = self.sides.len() - 1;
        } else {
            let (open, tabs) = &mut self.sides[self.front];
            tabs.push((id.clone(), item));
            *open = id;
        }
    }

    /// An agent shows something. It waits behind a tab that is held.
    fn show_unless_held(&mut self, item: Value, beside: bool) {
        let before: Vec<String> = self.sides.iter().map(|(open, _)| open.clone()).collect();
        let keeps = before.get(self.front).is_some_and(|open| self.held.contains(open)).then_some(self.front);
        self.show(item, beside);
        // Also when only one side has room.
        self.front = keeps.unwrap_or(self.front);
        for (before, (open, _)) in before.into_iter().zip(&mut self.sides) {
            if self.held.contains(&before) {
                *open = before;
            }
        }
    }

    fn close(&mut self, tab: &str) {
        for (open, tabs) in &mut self.sides {
            tabs.retain(|(id, _)| id != tab);
            if let Some((last, _)) = tabs.last().filter(|_| open == tab) {
                open.clone_from(last);
            }
        }
        self.sides.retain(|(_, tabs)| !tabs.is_empty());
        self.front = self.front.min(self.sides.len().saturating_sub(1));
    }

    fn open(&mut self, tab: &str) {
        for (at, (open, tabs)) in self.sides.iter_mut().enumerate() {
            if tabs.iter().any(|(id, _)| id == tab) {
                tab.clone_into(open);
                self.front = at;
            }
        }
    }

    /// Does what the window asks for.
    fn does(&mut self, method: &str, input: &Value) {
        let tab = input["tab"].as_str().unwrap_or_default();
        match method {
            "show" => self.show(input["item"].clone(), input["beside"] == true),
            "close" => self.close(tab),
            "open" => self.open(tab),
            "typing" if input["until"].as_i64() > Some(0) => _ = self.held.insert(tab.to_owned()),
            "typing" => _ = self.held.remove(tab),
            "resize" => self.ratio = input["ratio"].as_f64().map(|ratio| ratio.clamp(0.1, 0.9)),
            _ => {}
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut words = String::new();
    for three in bytes.chunks(3) {
        let bits = (0..3).fold(0, |bits, at| bits << 8 | usize::from(three.get(at).copied().unwrap_or(0)));
        let letter = |at: usize| if at > three.len() { '=' } else { LETTERS[bits >> (18 - 6 * at) & 63] as char };
        words.extend((0..4).map(letter));
    }
    words
}

/// What stands in the file `path`. Another `number` changes it.
fn content(path: &str, number: usize) -> Vec<u8> {
    let ending = path.rsplit('.').next().unwrap();
    match ending {
        "rs" if path == "long.rs" => format!("let a{number} = 1;\n").repeat(3000),
        "rs" => format!("fn main() {{\n    let a = {number};\n}}\n").repeat(12),
        "csv" => format!("A,B,C\n{}", format!("{number},two,3\n").repeat(40)),
        "md" => format!(
            "# Title {number}\n\nWords with [a link](rooms.csv) and `code`.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- one\n- two\n"
        ),
        "svg" => "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='40'><circle cx='20' cy='20' r='9'/></svg>".into(),
        "jsonl" => format!("{{\"a\":{number},\"b\":\"x\"}}\n").repeat(9),
        _ => editors::editor(path).map_or_else(|| "%PDF-1.4 x".into(), |editor| editor.blank()),
    }
    .into_bytes()
}

/// A record that may be new, or change one that is there. Some of them lead to what doesn't exist.
fn record(dice: &mut Dice, folder: &str) -> (String, Author, Content) {
    let on = |dice: &mut Dice| {
        let session = dice.of(&["ses_a", "ses_b", "ses_c", "ses_gone"]);
        MessageRef { session: session.into(), message: format!("msg_{session}_{:03}", dice.upto(14)) }
    };
    let project = dice.of(&["project_a", "project_a", "project_b", "project_gone"]).to_owned();
    let number = dice.upto(5);
    let agent = |session: &str| Author::Agent(session.into());
    let by = dice.of(&[Author::User, agent("ses_c"), agent("ses_gone"), Author::Program("delivery".into())]);
    let (kind, content) = match dice.upto(18) {
        0 => {
            let directory = if number == 0 { folder.to_owned() } else { format!("/work/{number}") };
            let state = dice.of(&[
                records::ProjectState::Active,
                records::ProjectState::Paused,
                records::ProjectState::Finished,
            ]);
            ("project", Content::Project(records::Project { name: format!("P{number}"), directory, state }))
        }
        1 => {
            let issue = records::Issue {
                project,
                title: format!("Issue {number}"),
                description: "Words".into(),
                size: records::Size::Small,
                priority: records::Priority::High,
                status: dice.of(&[records::Status::Open, records::Status::InProgress, records::Status::Done]),
                position: 1.0,
            };
            ("issue", Content::Issue(issue))
        }
        2..=4 => {
            use records::TaskState::{Done, Failed, NeedsUser, Next, Working};
            let task = records::Task {
                project,
                issue: dice.one_in(3).then(|| "issue_1".into()),
                goal: format!("Goal {number}"),
                agent: None,
                model: None,
                permissions: None,
                place: agents::Place::Folder(folder.into()),
                check: "It works.".into(),
                state: dice.of(&[Next, Working, NeedsUser, Done, Failed]),
                session: dice.one_in(2).then(|| "ses_c".into()),
                commits: vec![COMMIT.into(); dice.upto(3)],
                pull_requests: vec!["https://example.org/pull/1".into(); dice.upto(2)],
                position: dice.upto(9) as f64,
            };
            ("task", Content::Task(Box::new(task)))
        }
        5..=7 => {
            use Happened::{Answered, Asked, Decided, Failed, Finished, Merged, Started, Undone, Wrote};
            let leads_to = match dice.upto(5) {
                0 => Some(LeadsTo::Message(on(dice))),
                1 => Some(LeadsTo::Session("ses_b".into())),
                2 => Some(LeadsTo::Commit(COMMIT.into())),
                _ => None,
            };
            let event = records::Event {
                project,
                task: dice.one_in(2).then(|| format!("task_{}", dice.upto(5))),
                who: by.clone(),
                what: dice.of(&[Started, Finished, Failed, Merged, Undone, Decided, Wrote, Asked, Answered]),
                text: format!("Something {number}"),
                why: dice.one_in(2).then(|| "Because.".into()),
                asks: None,
                leads_to,
                at: 1_000 * dice.upto(5000) as i64,
            };
            ("event", Content::Event(event))
        }
        8 => {
            let winner = records::Verdict::Winner(format!("task_{}", dice.upto(5)));
            let duel = records::Duel {
                project,
                task: format!("task_{}", dice.upto(5)),
                attempts: (0..dice.upto(4)).map(|at| format!("task_{at}")).collect(),
                kind_of_work: "tests".into(),
                choice: dice.of(&[None, Some(records::Verdict::Tie), Some(records::Verdict::None), Some(winner)]),
            };
            ("duel", Content::Duel(duel))
        }
        9 => {
            let waits = if number > 2 { "You".into() } else { String::new() };
            ("report", Content::Report(records::Report { project, now: "Now".into(), waits, next: "Next".into() }))
        }
        10 => (
            "reaction",
            Content::Reaction(records::Reaction { on: on(dice), emoji: dice.of(&["👍", "❤️", ""]).into() }),
        ),
        11 => {
            let on = on(dice);
            let message = format!("msg_{}_{:03}", on.session, dice.upto(14));
            ("reply", Content::Reply(records::Reply { on, message }))
        }
        12 => ("bookmark", Content::Bookmark(records::Bookmark { on: on(dice), note: "Note".into() })),
        13 => {
            let (at, done) = (1_000 * dice.upto(9000) as i64, dice.one_in(2));
            ("reminder", Content::Reminder(records::Reminder { on: on(dice), at, note: "Look".into(), done }))
        }
        14 => {
            let text = dice.one_in(2).then(|| "Corrected".into());
            ("edit", Content::Edit(records::Edit { on: on(dice), text }))
        }
        15 => {
            let (text, to, note) = ("Words".into(), "ses_b".into(), String::new());
            ("forward", Content::Forward(records::Forward { on: on(dice), text, to, note }))
        }
        16 => {
            let session = records::Address::Session("ses_a".into());
            let to = if number > 2 { records::Address::Project(project) } else { session };
            ("post", Content::Post(records::Post { to, text: "Hello".into() }))
        }
        _ => {
            use records::RuleState::{Off, On, Suggested};
            let rule = records::Rule {
                project: dice.one_in(2).then_some(project),
                text: format!("Rule {number}"),
                state: dice.of(&[Suggested, Suggested, On, Off]),
                from: on(dice),
                against: dice.one_in(3).then(|| format!("rule_{}", dice.upto(5))),
            };
            ("rule", Content::Rule(rule))
        }
    };
    // The names of projects are those that the others lead to.
    let id = if kind == "project" { ["project_a", "project_b"][number % 2].into() } else { format!("{kind}_{number}") };
    (id, by, content)
}

/// What the program that delivers says. `None`: it is gone.
fn told(dice: &mut Dice) -> Option<Told> {
    let key = format!("note_{}", dice.upto(4));
    let message = MessageRef { session: "ses_b".into(), message: format!("msg_ses_b_{:03}", dice.upto(14)) };
    let session = |id: &str| Opens::Session(id.into());
    let opens = dice.of(&[Opens::Home, Opens::Usage, session("ses_a"), session("ses_gone"), Opens::Message(message)]);
    Some(match dice.upto(11) {
        0..=4 => {
            use Kind::{Failure, Finished, Merge, Message, Question, Reminder, Usage};
            let choice = |at| Choice { id: format!("choice_{at}"), label: format!("Choice {at}") };
            Told::Note(Notice {
                key,
                kind: dice.of(&[Question, Failure, Merge, Finished, Message, Reminder, Usage]),
                title: "Title".into(),
                text: "Some words".into(),
                text_when_locked: String::new(),
                opens,
                session: None,
                home: None,
                choices: (0..dice.upto(3)).map(choice).collect(),
            })
        }
        5 | 6 => Told::NoteGone(key),
        7 => Told::Open { opens, token: None },
        8 => Told::Rests(dice.one_in(2)),
        9 => Told::Wrong(vec![Problem { about: About::Tracker, words: "Something is wrong".into() }]),
        _ => return None,
    })
}

// The window

/// The middle of everything that a screen reader finds in the window, and what it is.
fn targets(drawn: &Runtime<App>, dice: &mut Dice) -> Vec<(f32, f32, String)> {
    let tree = drawn.accessibility_tree();
    let nodes: HashMap<_, _> = tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let above: HashMap<_, _> =
        tree.nodes.iter().flat_map(|(id, node)| node.children().iter().map(move |below| (*below, *id))).collect();
    let mut targets = Vec::new();
    for (id, node) in &tree.nodes {
        let role = format!("{:?}", node.role());
        // Most of what is there is text, which a click does little with.
        let plain = ["Label", "TextRun", "GenericContainer", "Window"].contains(&&*role);
        let Some(bounds) = node.bounds().filter(|_| !plain || dice.one_in(7)) else { continue };
        // Each stands where the one above it puts it.
        let up = std::iter::successors(Some(*id), |id| above.get(id).copied());
        let moved = up.filter_map(|id| nodes[&id].transform()).map(|moved| moved.as_coeffs());
        let (x, y) = moved.fold((0.0, 0.0), |(x, y), moved| (x + moved[4], y + moved[5]));
        let (x, y) = ((bounds.x0 + bounds.x1) / 2.0 + x, (bounds.y0 + bounds.y1) / 2.0 + y);
        if (0.0..1400.0).contains(&x) && (0.0..900.0).contains(&y) {
            let label: String = node.label().unwrap_or_default().chars().take(40).collect();
            targets.push((x as f32, y as f32, format!("{role} {label:?}")));
        }
    }
    targets
}

struct Used {
    dice: Dice,
    log: Log,
    drawn: Runtime<App>,
    desk: Shared,
    /// The project's folder on this computer, and the same files as the server has them, each with its version.
    folder: PathBuf,
    files: BTreeMap<&'static str, (Vec<u8>, u32)>,
    displays: HashMap<String, Canvas>,
    /// What the window asked the server and has no answer to.
    waiting: VecDeque<(Ticket, Command)>,
    approvals: Vec<String>,
    asked: usize,
}

/// Opens one window, and uses it.
fn use_window(seed: u64) {
    let home = std::env::temp_dir().join(format!("window-{}-{seed}", std::process::id()));
    let mut used = Used::new(seed, &home);
    for _ in 0..STEPS {
        used.step();
        // Often nothing is drawn in between, so that what comes next meets something else than what is on screen.
        if !used.dice.one_in(3) {
            let clock = used.drawn.state.clock() + 0.05;
            used.change(|app, tx| _ = App::poll(app, clock, tx));
        }
        if !used.dice.one_in(3) {
            // Now and then for so long that something that moves arrives.
            let frames = if used.dice.one_in(8) { 30 } else { 1 + used.dice.upto(2) };
            (0..frames).for_each(|_| _ = used.drawn.frame(1.0 / 60.0));
        }
    }
    drop(used);
    std::fs::remove_dir_all(home).unwrap();
}

impl Used {
    fn new(seed: u64, home: &Path) -> Used {
        let mut dice = Dice::new(seed);
        let folder = home.join("work");
        let path = folder.to_str().unwrap().to_owned();
        for file in FILES {
            std::fs::create_dir_all(folder.join(file).parent().unwrap()).unwrap();
            std::fs::write(folder.join(file), content(file, 1)).unwrap();
        }
        let desk = Shared::default();
        let mut app = App::new(Launch {
            agents: opencode::testing::opencode().0,
            tracker: Box::new(desk.clone()),
            directory: path.clone(),
            conversation: Conversation::Open("ses_a".into()),
            start: false,
            by_chance: false,
            kept: Kept::read(home.join("kept")).unwrap(),
        });
        app.attach(Arc::new(|| {}));
        app.focused = true;
        let parents = [None, None, Some("ses_a")];
        let sessions = SESSIONS.iter().zip(parents).zip(1..);
        app.agents.hear_lists(sessions.map(|((id, parent), at)| session(id, parent, &path, at)).collect());
        app.listen(&mut Tx::default());
        SESSIONS.iter().for_each(|session| app.store.apply(messages(session)));
        let project =
            types::Project { id: "prj_a".into(), name: "Work".into(), directory: path, picture: None, color: None };
        app.store.apply(Update::Projects(vec![project]));
        let mut display = Canvas::default();
        for _ in 0..2 + dice.upto(3) {
            display.show(json!({"kind": "file", "path": dice.of(&FILES)}), dice.one_in(3));
        }
        // As in `main.rs`: a key that nothing takes goes to the window.
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            on_key: Some(crate::on_key),
            ..AppSpec::new("test", (1400.0, 900.0), || unreachable!("the state is made above"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime((1400.0, 900.0), Env::new(true, 1.0));
        drawn.frame(0.0);
        drawn.window_focus(true);
        let used = Used {
            dice,
            log: Log::new(format!("The window {seed}")),
            drawn,
            desk,
            folder,
            files: FILES.map(|file| (file, (content(file, 1), 1))).into(),
            displays: [("ses_a".to_owned(), display)].into(),
            waiting: VecDeque::new(),
            approvals: Vec::new(),
            asked: 0,
        };
        used.fill_the_desk()
    }

    fn fill_the_desk(mut self) -> Used {
        let folder = self.folder.to_str().unwrap();
        let mut desk = self.desk.0.lock().unwrap();
        for _ in 0..25 {
            let (id, by, content) = record(&mut self.dice, folder);
            desk.put(id, by, content);
        }
        desk.says.clear();
        desk.tell_all();
        drop(desk);
        self
    }

    /// Changes the app: from outside, as it hears news, or right after a key and before the frame that takes the key in.
    /// `Runtime::update` alone would draw before that, and hide what only happens then.
    fn change(&mut self, change: impl FnOnce(&mut App, &mut Tx)) {
        if self.dice.one_in(3) {
            change(&mut self.drawn.state, &mut Tx::default());
        } else {
            self.drawn.update(change);
        }
    }

    fn hear(&mut self, update: Update) {
        self.log.say(format!("heard {}", format!("{update:?}").chars().take(140).collect::<String>()));
        self.change(|app, tx| {
            app.store.apply(update.clone());
            app.arrange();
            app.hear(&update, tx);
        });
    }

    fn step(&mut self) {
        let asked = std::mem::take(&mut self.drawn.state.asked);
        self.waiting.extend(asked);
        self.others();
        match self.dice.upto(30) {
            0..=6 => (0..1 + self.dice.upto(6)).for_each(|_| self.answer()),
            7 | 8 => self.show_or_close(),
            9 => self.change_file(),
            10 => {
                let update = if self.dice.one_in(2) {
                    Update::Offline("The server is gone.".into())
                } else {
                    // Whatever was asked before is never answered.
                    self.waiting.clear();
                    Update::Connected
                };
                self.hear(update);
            }
            11 => self.ask(),
            12 if !self.approvals.is_empty() => {
                let answered = self.approvals.remove(0);
                self.hear(Update::Answered(answered));
            }
            13 => self.change_session(),
            14 => {
                let page =
                    self.dice.of(&[Page::Talk, Page::Talk, Page::Talk, Page::Start, Page::Setup, Page::Accounts]);
                self.log.say(format!("goes to the page {page:?}"));
                self.change(|app, _| app.page = page);
            }
            15 => {
                let size = self.dice.of(&[(1400.0, 900.0), (700.0, 800.0), (1000.0, 500.0), (480.0, 400.0)]);
                self.log.say(format!("is {size:?} large"));
                self.drawn.set_viewport(size, 1.0);
            }
            16..=21 => {
                self.point();
                // Whoever clicks on a field or opens a list goes on with the keyboard.
                if self.dice.one_in(2) {
                    self.drawn.frame(1.0 / 60.0);
                    self.press();
                }
            }
            22 => {
                let (x, y) = (self.dice.upto(1400) as f32, self.dice.upto(900) as f32);
                let by = self.dice.upto(3000) as f32 - 1500.0;
                self.log.say(format!("the wheel turns by {by} at {x}, {y}"));
                self.drawn.wheel(x, y, by);
            }
            _ => self.press(),
        }
    }

    /// The tracker, and the program that delivers.
    fn others(&mut self) {
        match self.dice.upto(9) {
            0 => {
                let (id, by, content) = record(&mut self.dice, self.folder.to_str().unwrap());
                self.log.say(format!("the tracker has {id} by {by:?}"));
                self.desk.0.lock().unwrap().put(id, by, content);
            }
            1 => {
                let mut desk = self.desk.0.lock().unwrap();
                let ids: Vec<String> = desk.records.keys().cloned().collect();
                if !ids.is_empty() {
                    let id = self.dice.of(&ids);
                    self.log.say(format!("the tracker loses {id}"));
                    desk.take(id);
                }
            }
            2 => {
                let refuses = self.dice.one_in(5);
                self.log.say(format!("the tracker answers, and refuses: {refuses}"));
                self.desk.0.lock().unwrap().answer(refuses);
            }
            3 if self.dice.one_in(6) => {
                self.log.say("the tracker is gone".into());
                self.desk.0.lock().unwrap().says.push(records::Update::Offline("No tracker.".into()));
            }
            3 if self.dice.one_in(4) => {
                self.log.say("the tracker tells everything again".into());
                self.desk.0.lock().unwrap().tell_all();
            }
            4 => {
                let told = told(&mut self.dice);
                self.log.say(format!("delivery says {told:?}"));
                self.change(|app, tx| notes::says(app, told, tx));
            }
            5 if self.dice.one_in(3) => {
                let session = |id: &str| Place::Session(id.into());
                let places = [Place::Home, Place::Usage, Place::Settings, session("ses_a"), session("ses_gone")];
                let place = self.dice.of(&places);
                self.log.say(format!("goes to {place:?}"));
                self.change(|app, tx| app.go(place, tx));
            }
            _ => {}
        }
    }

    /// The server answers the oldest question, unless it leaves it open.
    fn answer(&mut self) {
        let Some((ticket, command)) = self.waiting.pop_front() else { return };
        let refused = |why: &str| Update::Refused { ticket, why: Refusal::Failed(why.into()) };
        let update = match command {
            Command::Read { path, .. } => match self.files.get(&*path) {
                Some((content, version)) if !self.dice.one_in(12) => {
                    let file = Attachment { name: path, mime: String::new(), data: Some(base64(content)) };
                    Update::File { ticket, file, version: version.to_string() }
                }
                _ => {
                    let why = Refusal::NoFile { why: "There is no such file.".into(), path };
                    Update::Refused { ticket, why }
                }
            },
            Command::Write { .. } if self.dice.one_in(5) => refused("The disk is full."),
            Command::Write { path, text, .. } => {
                // One of another name is written, and never read again.
                let known = FILES.iter().find(|file| **file == path);
                let version = self.files.get(&*path).map_or(1, |(_, version)| version + 1);
                known.map(|file| self.files.insert(file, (text.into_bytes(), version)));
                Update::Written { ticket, version: version.to_string() }
            }
            Command::List { .. } => {
                let entry = |path: &str| Entry { path: path.into(), folder: !path.contains('.') };
                Update::Listed { ticket, entries: ["docs", "src", "notes.md"].map(entry).into() }
            }
            Command::Changes { .. } => {
                let patch = Some("@@ -1,2 +1,2 @@\n a\n-b\n+c\n".into());
                let path = "src/lamp.rs".into();
                let change = types::Change { path, change: ChangeKind::Modified, added: 1, removed: 1, patch };
                Update::Changes { ticket, changes: vec![change] }
            }
            Command::AskedChange { request, path } => {
                // A long one is drawn in another way.
                let lines = self.dice.of(&[3, 6001]);
                let patch = format!("@@ -0,0 +1,{lines} @@\n{}", "+let a = 1;\n".repeat(lines));
                Update::AskedChange { request, path, patch }
            }
            Command::Display { session, method, input, .. } => {
                let display = self.displays.entry(session.clone()).or_default();
                let answer = if method == "trash" {
                    // The window would show an answer that isn't about the trash, whole, over what they click on.
                    Ok(json!({"folder": "/trash", "days": 7, "files": [], "new": []}))
                } else {
                    display.does(&method, &input);
                    Ok(display.told())
                };
                let answer = if self.dice.one_in(20) { Err(DisplayRefusal::Failed("No.".into())) } else { answer };
                Update::Display { ticket: Some(ticket), session, answer }
            }
            Command::Terminals { session } => {
                let terminal =
                    Terminal { id: "pty_1".into(), name: "Terminal 1".into(), runs: true, ..Default::default() };
                Update::Terminals { session, terminals: vec![terminal] }
            }
            _ if self.dice.one_in(3) => refused("The server refused it."),
            _ => return,
        };
        self.hear(update);
        if self.dice.one_in(2) {
            self.drawn.frame(1.0 / 60.0);
        }
    }

    /// An agent shows something on the display of the open session, or closes something there.
    fn show_or_close(&mut self) {
        let session = self.drawn.state.here().to_owned();
        let display = self.displays.entry(session.clone()).or_default();
        if self.dice.one_in(2) {
            let item = match self.dice.upto(12) {
                0 => json!({"kind": "folder", "path": ""}),
                1 | 2 => json!({"kind": "changes", "since": "last_commit"}),
                3 => json!({"kind": "chat", "session": "ses_c"}),
                4 if !self.approvals.is_empty() => {
                    json!({"kind": "asked", "request": self.dice.of(&self.approvals), "path": "src/lamp.rs"})
                }
                _ => json!({"kind": "file", "path": self.dice.of(&FILES)}),
            };
            display.show_unless_held(item, self.dice.one_in(3));
        } else if self.dice.one_in(3) {
            display.sides.clear();
        } else {
            let tabs: Vec<String> =
                display.sides.iter().flat_map(|(_, tabs)| tabs.iter().map(|(id, _)| id.clone())).collect();
            if !tabs.is_empty() {
                display.close(&self.dice.of(&tabs));
            }
        }
        let answer = Ok(display.told());
        self.hear(Update::Display { ticket: None, session, answer });
    }

    /// Somebody changes a file, or deletes it.
    fn change_file(&mut self) {
        let file = self.dice.of(&FILES);
        if self.dice.one_in(3) {
            self.files.remove(file);
            // It may be gone already.
            std::fs::remove_file(self.folder.join(file)).ok();
        } else {
            let content = content(file, self.dice.upto(99));
            std::fs::write(self.folder.join(file), &content).unwrap();
            let version = self.files.get(file).map_or(1, |(_, version)| version + 1);
            self.files.insert(file, (content, version));
        }
        let directory = self.folder.to_str().unwrap().to_owned();
        self.hear(Update::FileChanged { directory, path: file.into() });
    }

    /// An agent asks whether it may change a file. Half the time the person looks at the whole change.
    fn ask(&mut self) {
        self.asked += 1;
        let (id, path) = (format!("per_{}", self.asked), "src/lamp.rs".to_owned());
        self.approvals.push(id.clone());
        let approval = Approval {
            moves: vec![Moved { from: "src/old.rs".into(), to: path.clone() }],
            replaces: vec![path.clone()],
            cut: vec![path.clone()],
            ..Approval::default()
        };
        let session = Some(self.dice.of(&SESSIONS).to_owned());
        self.hear(Update::Asked(Request { id: id.clone(), session, directory: None, ask: Ask::Approval(approval) }));
        if self.dice.one_in(2) {
            self.log.say(format!("looks at the whole change of {id}"));
            self.change(|app, tx| app.show(types::Item::Asked { request: id, path }, host::Beside::Over, tx));
        }
    }

    fn change_session(&mut self) {
        let session = self.dice.of(&SESSIONS);
        match self.dice.upto(5) {
            // Somebody deletes it elsewhere.
            0 => {
                self.log.say(format!("{session} is deleted"));
                let gone = json!({"sessionID": session});
                self.change(|app, _| app.agents.hear_event("session.deleted", &gone));
            }
            1 => self.hear(messages(session)),
            2 => {
                let message = format!("msg_{session}_{:03}", self.dice.upto(12));
                self.hear(Update::MessageGone { session: session.into(), message });
            }
            _ => {
                self.log.say(format!("opens {session}"));
                self.change(|app, tx| {
                    if app.store.session(session).is_some() {
                        app.open(session, tx);
                    }
                });
            }
        }
    }

    fn point(&mut self) {
        let targets = targets(&self.drawn, &mut self.dice);
        if targets.is_empty() {
            return;
        }
        let (x, y, what) = self.dice.of(&targets);
        let how =
            self.dice.of(&["moves over", "drags", "holds", "clicks twice", "clicks", "clicks", "clicks", "clicks"]);
        self.log.say(format!("{how} {what} at {x:.0}, {y:.0}"));
        let drawn = &mut self.drawn;
        drawn.pointer_move(x, y);
        if how == "moves over" {
            return;
        }
        drawn.pointer_down(x, y);
        if how == "drags" {
            drawn.pointer_move(x + 80.0, y + 30.0);
            if self.dice.one_in(2) {
                drawn.frame(1.0 / 60.0);
            }
            drawn.pointer_move(x + 160.0, y - 60.0);
        }
        if how != "holds" {
            drawn.pointer_up(x, y);
        }
        if how == "clicks twice" {
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
        }
    }

    /// Some keys, before anything is drawn.
    fn press(&mut self) {
        let named = [Key::Escape, Key::Escape, Key::Tab, Key::Tab, Key::Enter, Key::Backspace, Key::Delete];
        let arrows = [Key::Up, Key::Down, Key::Left, Key::Right];
        let letters = [" ", "x", "x", "k", "a", "z", "/", "@"].map(|letter| Key::Text(letter.into()));
        let keys: Vec<Key> = named.into_iter().chain(arrows).chain(letters).collect();
        let mods = self.dice.of(&[Mods::NONE, Mods::NONE, Mods::NONE, Mods::NONE, Mods::CTRL, Mods::SHIFT, Mods::ALT]);
        for _ in 0..1 + self.dice.upto(6) {
            let key = self.dice.of(&keys);
            self.log.say(format!("presses {key:?} with {mods:?}"));
            let event = KeyEvent { key, mods };
            self.drawn.key(event.clone());
            self.drawn.key_up(event);
        }
    }
}

fn messages(session: &str) -> Update {
    let message = |at| {
        let text = format!("Lamp {at} is lit. See docs/guide.md and [x](src/lamp.rs)");
        let id = format!("msg_{session}_{at:03}");
        Message::User(UserMessage { id, created: Some(at), text, ..UserMessage::default() })
    };
    Update::Messages { session: session.into(), older: false, messages: (0..12).map(message).collect() }
}
