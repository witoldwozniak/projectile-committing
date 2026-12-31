//! What the tracker keeps, and how the window talks to it. The HTTP calls, the events and the sign-in are in
//! `format/README.md`, with examples that the tests here and the tracker's own read.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::agents::{PermissionMode, Place, Refusal, Ticket, Waker};
use crate::{ModelChoice, Time};

/// The version of the format. The tracker names it in `GET /v1/health`.
pub const FORMAT: u32 = 1;

/// One thing that the tracker keeps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    /// The number of its last change. Each change in the tracker gets the next number.
    pub revision: u64,
    /// The revision that its last change was made from: 0 when it was made new, and the number of the removal when it was
    /// made again. Whoever knows the record at that revision has missed nothing in between. `None`: the tracker is from
    /// before it said this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_from: Option<u64>,
    pub made: Mark,
    pub changed: Mark,
    #[serde(flatten)]
    pub content: Content,
}

/// Who did something, and when. The tracker writes it, not whoever asks for the change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub by: Author,
    pub at: Time,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    /// The person at the window.
    User,
    /// An agent, by its session.
    Agent(String),
    /// One of our own programs, by its name.
    Program(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "fields", rename_all = "snake_case")]
pub enum Content {
    Project(Project),
    Issue(Issue),
    Task(Box<Task>),
    Event(Event),
    Duel(Duel),
    Report(Report),
    Reaction(Reaction),
    Reply(Reply),
    Bookmark(Bookmark),
    Reminder(Reminder),
    Edit(Edit),
    Forward(Forward),
    Post(Post),
    Rule(Rule),
}

/// The names of the kinds, as they stand in `kind`.
pub const KINDS: [&str; 14] = [
    "project", "issue", "task", "event", "duel", "report", "reaction", "reply", "bookmark", "reminder", "edit",
    "forward", "post", "rule",
];

/// A message of a conversation or a thread.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MessageRef {
    pub session: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    /// The folder of its main checkout. The window finds a project's records by it.
    pub directory: String,
    pub state: ProjectState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectState {
    Active,
    Paused,
    Finished,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    /// The id of the project's record.
    pub project: String,
    pub title: String,
    /// Markdown.
    pub description: String,
    pub size: Size,
    pub priority: Priority,
    pub status: Status,
    /// Its place in the list, the smallest first. One that moves between two others gets a number between theirs.
    pub position: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Unknown,
    Small,
    Medium,
    Large,
}

/// The most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Urgent,
    High,
    Normal,
    Low,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Open,
    InProgress,
    /// The work is there and waits for a reviewer or the user.
    InReview,
    Done,
    /// Nobody will do it.
    Dropped,
}

/// Work given to an agent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    /// The id of the project's record.
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    pub goal: String,
    /// The role that does it, such as "builder".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The model and its effort. `None` takes the one that the coordinator has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionMode>,
    pub place: Place,
    /// How it shows that it is done.
    pub check: String,
    pub state: TaskState,
    /// The session that works on it, once it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The commits that it led to on the main branch, by their full hashes. Undoing the task takes back all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<String>,
    /// The addresses of its pull requests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pull_requests: Vec<String>,
    /// Its place in the list, like [`Issue::position`].
    pub position: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Next,
    Working,
    NeedsUser,
    Done,
    Failed,
}

/// Something that happened, for the timeline. Events of one task belong together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// The id of the project's record.
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Who did it. That needn't be who wrote it down: a Coordinator tells what a Worker did. An agent can only name
    /// agents here.
    pub who: Author,
    pub what: Happened,
    /// In a sentence, for a person to read.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// What kind of answer an `asked` one waits for. Nobody goes by the text, which is for people.
    #[serde(default, deserialize_with = "known", skip_serializing_if = "Option::is_none")]
    pub asks: Option<Asks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leads_to: Option<LeadsTo>,
    /// When it happened.
    pub at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asks {
    /// A Worker is held back, and goes on once the user agrees to what its task gives now.
    GoOn,
    /// The user answers in words, and the question stands until somebody did.
    Answer,
}

/// A word that a newer program wrote and this one doesn't know counts as absent.
fn known<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Asks>, D::Error> {
    let word = Option::<serde_json::Value>::deserialize(from)?;
    Ok(word.and_then(|word| serde_json::from_value(word).ok()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Happened {
    /// A task.
    Started,
    Finished,
    Failed,
    Merged,
    /// A merged task was taken back.
    Undone,
    Decided,
    /// An agent wrote to another one.
    Wrote,
    /// An approval or a question.
    Asked,
    /// The user answered one, or did something else about what happened.
    Answered,
}

/// What a click on an event opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadsTo {
    Message(MessageRef),
    Session(String),
    /// A commit of the project, by its full hash.
    Commit(String),
    /// Its address.
    PullRequest(String),
}

/// One task given to several models at once, to compare them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Duel {
    /// The id of the project's record.
    pub project: String,
    /// The task that was given.
    pub task: String,
    /// A task for each model, in the order of their letters: the first is A. Until there is a choice, nothing may show
    /// whose they are.
    pub attempts: Vec<String>,
    /// Such as "interface" or "tests". The table counts by it.
    pub kind_of_work: String,
    /// `None` until the user has chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<Verdict>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// One of [`Duel::attempts`].
    Winner(String),
    Tie,
    /// None of them is good enough.
    None,
}

/// How a project stands. Its time is when it was made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The id of the project's record.
    pub project: String,
    /// What happens now.
    pub now: String,
    /// What waits for the user. Empty when nothing does.
    pub waits: String,
    /// What is next.
    pub next: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reaction {
    pub on: MessageRef,
    pub emoji: String,
}

/// Says that a message answers another one of the same conversation. All that answer the same one are its reply thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    /// The message that is answered.
    pub on: MessageRef,
    /// The id of the message that answers it.
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub on: MessageRef,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reminder {
    pub on: MessageRef,
    /// When it is due.
    pub at: Time,
    pub note: String,
    /// It was due, and the person was told.
    pub done: bool,
}

/// A correction of a message. The message itself stays as it was sent, and the newest correction counts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    pub on: MessageRef,
    /// What it says now. `None`: it was deleted.
    pub text: Option<String>,
}

/// A message passed on to another conversation or thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Forward {
    pub on: MessageRef,
    /// What it said, so that whoever delivers it needn't look it up.
    pub text: String,
    /// The session that gets it.
    pub to: String,
    /// What the person adds.
    pub note: String,
}

/// What an agent wrote to an agent that isn't its own Coordinator or Worker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub to: Address,
    pub text: String,
}

/// What agents keep to from now on, out of a correction by the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// The id of the project's record that it is for. `None`: for all projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub text: String,
    pub state: RuleState,
    /// The message with the correction.
    pub from: MessageRef,
    /// The id of the rule that it contradicts. That one was there when this was saved, and may be gone since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub against: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleState {
    /// By an agent. It is a note below the message, and no agent is told of it. One that the user waves away is removed.
    Suggested,
    /// The user accepted it, and the agents it is for are told.
    On,
    /// The user switched it off for now.
    Off,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Address {
    Session(String),
    /// The main channel of a project, by the id of its record.
    Project(String),
}

impl Content {
    pub fn kind(&self) -> &'static str {
        match self {
            Content::Project(_) => "project",
            Content::Issue(_) => "issue",
            Content::Task(_) => "task",
            Content::Event(_) => "event",
            Content::Duel(_) => "duel",
            Content::Report(_) => "report",
            Content::Reaction(_) => "reaction",
            Content::Reply(_) => "reply",
            Content::Bookmark(_) => "bookmark",
            Content::Reminder(_) => "reminder",
            Content::Edit(_) => "edit",
            Content::Forward(_) => "forward",
            Content::Post(_) => "post",
            Content::Rule(_) => "rule",
        }
    }

    /// The message it belongs to.
    pub fn on(&self) -> Option<&MessageRef> {
        match self {
            Content::Reaction(Reaction { on, .. })
            | Content::Reply(Reply { on, .. })
            | Content::Bookmark(Bookmark { on, .. })
            | Content::Reminder(Reminder { on, .. })
            | Content::Edit(Edit { on, .. })
            | Content::Forward(Forward { on, .. }) => Some(on),
            Content::Project(_)
            | Content::Issue(_)
            | Content::Task(_)
            | Content::Event(_)
            | Content::Duel(_)
            | Content::Report(_)
            | Content::Post(_)
            | Content::Rule(_) => None,
        }
    }

    /// The id of the project's record that it belongs to.
    pub fn project(&self) -> Option<&str> {
        match self {
            Content::Issue(issue) => Some(&issue.project),
            Content::Task(task) => Some(&task.project),
            Content::Event(event) => Some(&event.project),
            Content::Duel(duel) => Some(&duel.project),
            Content::Report(report) => Some(&report.project),
            Content::Rule(rule) => rule.project.as_deref(),
            _ => None,
        }
    }
}

/// A change that the window or another program asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Makes the record `id`, or replaces what it holds.
    Save {
        /// From [`new_id`] for a new one.
        id: String,
        content: Content,
        /// The [`Record::revision`] that the change was made from, 0 for a new record, and [`Records::removed`] for one
        /// that is made again. The tracker refuses it when the
        /// record has changed since, so that nobody's change is lost.
        revision: u64,
    },
    Remove {
        id: String,
        /// The [`Record::revision`] that the removal was made from. The tracker refuses it when the record has changed
        /// since.
        revision: u64,
    },
}

/// An id for a new record. Whoever makes a record chooses its id, so sending it again makes no second one.
pub fn new_id(content: &Content) -> String {
    let mut random = [0; 16];
    getrandom::fill(&mut random).expect("the system has random numbers");
    format!("{}_{:032x}", content.kind(), u128::from_le_bytes(random))
}

/// The connection to the tracker, as the window uses it. Like [`crate::Agents`], it never waits.
pub trait Tracker {
    fn connect(&mut self, waker: Waker);
    fn send(&mut self, change: Change) -> Ticket;
    fn poll(&mut self) -> Vec<Update>;
}

/// What the tracker says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Update {
    /// All records, for the first time or after a break in the connection. They replace what was known.
    All(Vec<Record>),
    Offline(String),
    /// New or changed.
    Record(Box<Record>),
    /// `revision` is the number of the removal ([`Records::removed`]). It also comes just before a change is refused
    /// because the record was removed.
    Removed {
        id: String,
        revision: u64,
    },
    /// The change was made. A [`Update::Record`] or [`Update::Removed`] says how it turned out.
    Done(Ticket),
    Refused {
        ticket: Ticket,
        why: Refusal,
    },
}

/// Every record the window heard of.
#[derive(Clone, Debug, Default)]
pub struct Records {
    /// Why nothing arrives right now.
    pub offline: Option<String>,
    all: BTreeMap<String, Record>,
    /// The number of each removal it heard of.
    removed: BTreeMap<String, u64>,
    /// The task that each session works on and when that was made, by the session's id. Every thread in a list asks for its own.
    workers: BTreeMap<String, (Time, String)>,
    /// The newest word of the user that started or ended a task, by its id: when they said it, its record, and whether it
    /// stopped the task.
    words: BTreeMap<String, (Time, String, bool)>,
    /// The newest event of each author that says that a task ended, by the task's id: when it was made, and its record.
    ends: BTreeMap<String, Vec<(Author, Time, String)>>,
}

impl Records {
    pub fn apply(&mut self, update: Update) {
        let touched = match &update {
            Update::Record(record) => Some(record.id.clone()),
            Update::Removed { id, .. } => Some(id.clone()),
            Update::All(_) | Update::Offline(_) | Update::Done(_) | Update::Refused { .. } => None,
        };
        let is_all = matches!(update, Update::All(_));
        self.take(update);
        let Some(id) = touched else {
            if is_all {
                self.index_all();
            }
            return;
        };
        let session = match self.all.get(&id).map(|record| &record.content) {
            Some(Content::Task(task)) => task.session.as_ref(),
            _ => None,
        };
        let is_old = |(known, (_, task)): (&String, &(Time, String))| *task == id && Some(known) != session;
        let ends = self.ends.values().flatten().any(|(.., end)| *end == id);
        if ends || self.workers.iter().any(is_old) || self.words.values().any(|(_, word, _)| *word == id) {
            // What it says no longer holds, and another record may count in its place.
            self.index_all();
        } else if let Some(record) = self.all.get(&id).cloned() {
            self.index(&record);
        }
    }

    fn index_all(&mut self) {
        self.workers.clear();
        self.words.clear();
        self.ends.clear();
        let all = std::mem::take(&mut self.all);
        all.values().for_each(|record| self.index(record));
        self.all = all;
    }

    fn index(&mut self, record: &Record) {
        if let Content::Event(Event { task: Some(task), what: Happened::Failed | Happened::Finished, .. }) =
            &record.content
        {
            let (by, at) = (&record.made.by, record.made.at);
            let ends = self.ends.entry(task.clone()).or_default();
            match ends.iter_mut().find(|(author, ..)| author == by) {
                Some((_, last, id)) if *last <= at => (*last, *id) = (at, record.id.clone()),
                Some(_) => {}
                None => ends.push((by.clone(), at, record.id.clone())),
            }
        }
        match &record.content {
            Content::Task(task) => {
                if let Some(session) = &task.session {
                    // Of two tasks the one that was made later counts.
                    let made = (record.made.at, &record.id);
                    if self.workers.get(session).is_none_or(|(at, task)| (*at, task) <= made) {
                        self.workers.insert(session.clone(), (record.made.at, record.id.clone()));
                    }
                }
            }
            // Only the user can make an event in their name.
            Content::Event(Event { task: Some(task), what, .. })
                if record.made.by == Author::User
                    && matches!(what, Happened::Started | Happened::Failed | Happened::Finished) =>
            {
                let word = (record.made.at, record.id.clone(), *what == Happened::Failed);
                if self.words.get(task).is_none_or(|known| *known < word) {
                    self.words.insert(task.clone(), word);
                }
            }
            _ => {}
        }
    }

    /// The task that the conversation `session` works on or worked on.
    pub fn task_of(&self, session: &str) -> Option<(&Record, &Task)> {
        let record = self.get(&self.workers.get(session)?.1)?;
        match &record.content {
            Content::Task(task) => Some((record, task)),
            _ => None,
        }
    }

    /// Whether the event `id` waits for a word of the user about its task, and nothing else tells them so: its Worker asked and
    /// ended its turn, or the task starts once they agree. An approval is a request of the harness, and a session that was cut
    /// off or has used up its limit says that itself.
    pub fn asks_user(&self, id: &str) -> bool {
        let Some(Record { content: Content::Event(event), made, .. }) = self.get(id) else { return false };
        let task = event.task.as_ref().and_then(|task| Some((task, &self.get(task)?.content)));
        let (Happened::Asked, Some((id, Content::Task(task)))) = (event.what, task) else { return false };
        match task.state {
            TaskState::NeedsUser => event.asks == Some(Asks::Answer) || task.session.is_none(),
            // The user started it again, and it gives something else by now. One that has a Worker counts as failed until they agree.
            TaskState::Failed => {
                let started = self.words.get(id).filter(|(_, _, stopped)| !stopped);
                let over = self.ends.get(id).is_some_and(|ends| ends.iter().any(|(_, at, _)| *at > made.at));
                let is_newer = started.is_some_and(|(at, ..)| made.at >= *at);
                is_newer && !over
            }
            _ => false,
        }
    }

    /// The newest question about each task that waits for a word of the user, as the event that asks, with the task. Those about duels
    /// aren't among them.
    pub fn questions(&self) -> Vec<(&Record, &Event, &Task)> {
        let duels = crate::blind::parts(self);
        let mut asked: BTreeMap<&str, (&Record, &Event, &Task)> = BTreeMap::new();
        // They come in the order they were made. The user knows what they wrote down themselves.
        for record in self.iter().filter(|record| record.made.by != Author::User) {
            if let Content::Event(event) = &record.content
                && let Some(id) = event.task.as_deref().filter(|id| !duels.contains_key(id))
                && let Some(Content::Task(task)) = self.get(id).map(|record| &record.content)
                && self.asks_user(&record.id)
            {
                asked.insert(id, (record, event, task));
            }
        }
        let mut asked: Vec<_> = asked.into_values().collect();
        asked.sort_by_key(|(record, ..)| record.revision);
        asked
    }

    /// When the task `record` ended, for one that did: as its Worker or the user wrote it down. Its last change can be much later,
    /// such as when its work is merged. Any other agent can write such an event too, so theirs doesn't count.
    pub fn ended(&self, record: &Record) -> Option<Time> {
        let Content::Task(task) = &record.content else { return None };
        if !matches!(task.state, TaskState::Done | TaskState::Failed) {
            return None;
        }
        let counts = |by: &Author| match by {
            Author::User => true,
            Author::Agent(session) => task.session.as_ref() == Some(session),
            Author::Program(_) => false,
        };
        let ends = self.ends.get(&record.id).into_iter().flatten().filter(|(by, ..)| counts(by));
        Some(ends.map(|(_, at, _)| *at).max().unwrap_or(record.changed.at))
    }

    /// Whether the last thing that the user did with `task` was to stop it.
    pub fn was_stopped(&self, task: &str) -> bool {
        self.words.get(task).is_some_and(|(_, _, stopped)| *stopped)
    }

    fn take(&mut self, update: Update) {
        match update {
            Update::All(records) => {
                self.offline = None;
                // The numbers may be those of an older file now, and then they don't count.
                self.removed.clear();
                self.all = records.into_iter().map(|record| (record.id.clone(), record)).collect();
            }
            Update::Offline(why) => self.offline = Some(why),
            Update::Record(record) => {
                // An answer can be older than a change that came before it.
                if self.revision(&record.id).is_none_or(|known| known <= record.revision) {
                    self.removed.remove(&record.id);
                    self.all.insert(record.id.clone(), *record);
                }
            }
            Update::Removed { id, revision } => {
                if self.revision(&id).is_none_or(|known| known <= revision) {
                    self.all.remove(&id);
                    self.removed.insert(id, revision);
                }
            }
            Update::Done(_) | Update::Refused { .. } => {}
        }
    }

    pub fn get(&self, id: &str) -> Option<&Record> {
        self.all.get(id)
    }

    /// The number of the last change of `id` it heard of, also when that was its removal.
    fn revision(&self, id: &str) -> Option<u64> {
        self.all.get(id).map(|record| record.revision).or_else(|| self.removed(id))
    }

    /// The number of the removal of `id`, when it is gone and that was heard of since the last [`Update::All`]. A
    /// [`Change::Save`] with it as the revision makes the record again. When a removal wasn't heard of, the change is
    /// refused, and the number is here after that.
    pub fn removed(&self, id: &str) -> Option<u64> {
        self.removed.get(id).copied()
    }

    /// In the order they were made.
    pub fn iter(&self) -> impl Iterator<Item = &Record> {
        let mut all: Vec<&Record> = self.all.values().collect();
        all.sort_by_key(|record| (record.made.at, &record.id));
        all.into_iter()
    }

    /// What belongs to a message, in the order it was made: its reactions, replies, bookmarks and so on.
    pub fn on(&self, session: &str, message: &str) -> impl Iterator<Item = &Record> {
        self.iter()
            .filter(move |record| record.content.on().is_some_and(|on| on.session == session && on.message == message))
    }

    /// What belongs to a project, by the id of its record.
    pub fn of_project(&self, project: &str) -> impl Iterator<Item = &Record> {
        self.iter().filter(move |record| record.content.project() == Some(project))
    }

    /// The record of the project in the folder `directory`.
    pub fn project_at(&self, directory: &str) -> Option<&Record> {
        self.iter().find(|record| matches!(&record.content, Content::Project(found) if found.directory == directory))
    }

    /// What the message says after its newest correction. `None` when there is none, `Some(None)` when it was deleted.
    pub fn edited(&self, session: &str, message: &str) -> Option<Option<&str>> {
        let edits = self.on(session, message).filter_map(|record| match &record.content {
            Content::Edit(edit) => Some((record.revision, edit.text.as_deref())),
            _ => None,
        });
        edits.max_by_key(|(revision, _)| *revision).map(|(_, text)| text)
    }
}

/// The question that counts for the task `id`, out of `records` in the order they were made. Who asked it is who made that
/// record: the tracker says that, and the event only who did it.
/// What its own Worker asked stands before all that others write about the task, and one that the user answers in words
/// stands until somebody did.
pub fn question<'a>(
    records: impl IntoIterator<Item = &'a Record>,
    id: &str,
    task: &Task,
) -> Option<(&'a Record, &'a Event)> {
    let waits = task.state == TaskState::NeedsUser;
    let worker = task.session.as_deref().filter(|_| waits);
    let leads_there =
        |event: &Event| matches!((&event.leads_to, worker), (Some(LeadsTo::Session(to)), Some(worker)) if to == worker);
    let (mut others, mut own, mut open) = (None, None, None);
    for other in records {
        let Content::Event(event) = &other.content else { continue };
        if event.task.as_deref() != Some(id) {
            continue;
        }
        let by = &other.made.by;
        let by_worker = matches!((by, worker), (Author::Agent(session), Some(worker)) if session == worker);
        match event.what {
            Happened::Asked if by_worker => {
                own = Some((other, event));
                if event.asks == Some(Asks::Answer) {
                    open = own;
                }
            }
            Happened::Asked => others = Some((other, event)),
            Happened::Answered | Happened::Finished | Happened::Failed if by_worker || *by == Author::User => {
                open = None
            }
            Happened::Started if *by == Author::User => open = None,
            // An agent answered it in the user's place.
            Happened::Wrote if !by_worker && leads_there(event) => open = None,
            _ => {}
        }
    }
    open.or(own).or(others)
}

// The bodies of the HTTP calls

/// What `PUT /v1/records/{id}` is sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Save {
    pub revision: u64,
    #[serde(flatten)]
    pub content: Content,
}

/// What `GET /v1/records` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct List {
    /// Names the row of changes that the numbers count. It is another one when an older file took the place of the
    /// records, such as a backup. Whoever kept a number from before lists everything again.
    pub history: String,
    /// The number of the tracker's last change. `GET /v1/changes?after=` goes on from it without a gap.
    pub revision: u64,
    pub records: Vec<Record>,
}

/// The `data` of each message of `GET /v1/changes`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Changed {
    pub revision: u64,
    pub id: String,
    /// `None`: it was removed.
    pub record: Option<Record>,
}

/// What an answer that isn't a success holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub error: ProblemKind,
    /// For a person to read.
    pub message: String,
    /// The record as it is, for [`ProblemKind::Conflict`]. It is `null` when it was removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<Record>,
    /// The number of the removal, for [`ProblemKind::Conflict`] about a record that was removed. An older tracker
    /// doesn't say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// 400: the body or the address is not in the format.
    Invalid,
    /// 401: no token, or a wrong one.
    SignedOut,
    /// 403: the token is not for this, or a tool call doesn't say which agent makes it.
    NotAllowed,
    /// 404: no such record.
    Unknown,
    /// 409: the record has changed since.
    Conflict,
}

impl ProblemKind {
    pub fn status(self) -> u16 {
        match self {
            ProblemKind::Invalid => 400,
            ProblemKind::SignedOut => 401,
            ProblemKind::NotAllowed => 403,
            ProblemKind::Unknown => 404,
            ProblemKind::Conflict => 409,
        }
    }
}

/// The file `tracker.json` in the data folder, which says where the running tracker is and how to sign in.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    pub url: String,
    pub tokens: Tokens,
    /// Known to the tracker and to whoever reads this file, and never sent. The tracker shows with it that it is the
    /// one, before anybody sends it a token.
    pub proof: String,
}

/// Who holds a token decides who made a change ([`Author`]).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    /// The window's. Its changes are the user's.
    pub window: String,
    /// For the tools of agents. It opens `/mcp` only.
    pub agents: String,
    /// For the program that delivers to agents.
    pub delivery: String,
}

/// Without the secrets, so none gets into a log or a panic.
impl fmt::Debug for Access {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Access").field("url", &self.url).finish_non_exhaustive()
    }
}

/// Without the secrets too.
impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Tokens").finish_non_exhaustive()
    }
}

/// Where a tool call carries the session of the agent that makes it, in the `_meta` of MCP. OpenCode puts it there.
pub const SESSION_META: &str = "ai.opencode/sessionID";

/// A record as a test or a scene needs one.
pub fn sample(id: &str, by: Author, at: Time, content: Content) -> Record {
    Record {
        id: id.into(),
        revision: 1,
        changed_from: Some(0),
        made: Mark { by: by.clone(), at },
        changed: Mark { by, at },
        content,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> MessageRef {
        MessageRef { session: "ses_1".into(), message: "msg_1".into() }
    }

    fn edit(id: &str, revision: u64, text: Option<&str>) -> Update {
        let content = Content::Edit(Edit { on: on(), text: text.map(str::to_owned) });
        Update::Record(Box::new(Record { revision, ..sample(id, Author::User, 1, content) }))
    }

    #[test]
    fn the_newest_correction_counts() {
        let mut records = Records::default();
        assert_eq!(records.edited("ses_1", "msg_1"), None);
        records.apply(edit("edit_b", 1, Some("one")));
        records.apply(edit("edit_a", 2, Some("two")));
        assert_eq!(records.edited("ses_1", "msg_1"), Some(Some("two")));
        records.apply(edit("edit_c", 3, None));
        assert_eq!(records.edited("ses_1", "msg_1"), Some(None), "it was deleted");
        records.apply(Update::Removed { id: "edit_c".into(), revision: 4 });
        assert_eq!(records.edited("ses_1", "msg_1"), Some(Some("two")));
    }

    /// What is kept beside the records says the same as looking through all of them, whatever changes, comes late or goes.
    #[test]
    fn whose_task_it_is_and_who_stopped_it_follow_every_change() {
        let mut seed = 7_u64;
        let mut dice = |sides: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % sides
        };
        let mut records = Records::default();
        for revision in 1..4000_u64 {
            let is_task = dice(2) == 0;
            let nth = dice(if is_task { 4 } else { 6 });
            let id = format!("{}_{nth}", if is_task { "task" } else { "event" });
            let content = if is_task {
                Content::Task(Box::new(Task {
                    project: "project_1".into(),
                    issue: None,
                    goal: "Light it".into(),
                    agent: None,
                    model: None,
                    permissions: None,
                    place: Place::Folder("/work".into()),
                    check: String::new(),
                    state: TaskState::Failed,
                    session: (dice(4) > 0).then(|| format!("ses_{}", dice(3))),
                    commits: Vec::new(),
                    pull_requests: Vec::new(),
                    position: 1.0,
                }))
            } else {
                Content::Event(Event {
                    project: "project_1".into(),
                    task: Some(format!("task_{}", dice(4))),
                    who: Author::User,
                    what: [Happened::Started, Happened::Failed, Happened::Wrote][dice(3) as usize],
                    text: String::new(),
                    why: None,
                    asks: None,
                    leads_to: None,
                    at: 1,
                })
            };
            // Who made a record, and when, never changes.
            let by = if nth % 3 > 0 { Author::User } else { Author::Agent("ses_a".into()) };
            let made = (nth * 7 % 4) as Time;
            // Some are older than what is known.
            let revision = revision.saturating_sub(dice(9));
            let record = Record { revision, ..sample(&id, by, made, content) };
            records.apply(match dice(12) {
                0..=8 => Update::Record(Box::new(record)),
                9 | 10 => Update::Removed { id, revision },
                _ => Update::All(records.iter().filter(|_| dice(5) > 0).cloned().collect()),
            });
            for at in 0..4 {
                let session = format!("ses_{at}");
                let slow = records.iter().filter(|record| match &record.content {
                    Content::Task(task) => task.session.as_ref() == Some(&session),
                    _ => false,
                });
                let slow = slow.last().map(|record| record.id.clone());
                assert_eq!(records.task_of(&session).map(|(record, _)| record.id.clone()), slow, "{revision}");
                let task = format!("task_{at}");
                let words = records.iter().filter(|record| record.made.by == Author::User);
                let words = words.filter_map(|record| match &record.content {
                    Content::Event(event) if event.task.as_ref() == Some(&task) => Some(event.what),
                    _ => None,
                });
                let last = words.filter(|what| *what != Happened::Wrote).last();
                assert_eq!(records.was_stopped(&task), last == Some(Happened::Failed), "{revision}");
            }
        }
    }

    #[test]
    fn an_older_answer_does_not_undo_a_newer_change() {
        let mut records = Records::default();
        records.apply(edit("edit_a", 5, Some("new")));
        records.apply(edit("edit_a", 4, Some("old")));
        assert_eq!(records.edited("ses_1", "msg_1"), Some(Some("new")));
    }

    #[test]
    fn a_removal_leaves_its_number_until_the_record_is_made_again() {
        let removed = |revision| Update::Removed { id: "edit_a".into(), revision };
        let mut records = Records::default();
        records.apply(edit("edit_a", 5, Some("one")));
        records.apply(removed(4));
        assert!(records.get("edit_a").is_some() && records.removed("edit_a").is_none(), "that one was before");
        records.apply(removed(6));
        records.apply(edit("edit_a", 5, Some("one")));
        assert!(records.get("edit_a").is_none(), "an older answer doesn't bring it back");
        assert_eq!(records.removed("edit_a"), Some(6));
        records.apply(edit("edit_a", 7, Some("two")));
        records.apply(removed(6));
        assert!(records.get("edit_a").is_some() && records.removed("edit_a").is_none());
        records.apply(removed(8));
        records.apply(Update::All(Vec::new()));
        assert_eq!(records.removed("edit_a"), None, "the numbers can be others now");
    }

    #[test]
    fn no_two_records_get_the_same_id() {
        let content = Content::Reaction(Reaction { on: on(), emoji: "👍".into() });
        let ids: std::collections::HashSet<String> = (0..1000).map(|_| new_id(&content)).collect();
        assert_eq!(ids.len(), 1000);
        assert!(ids.iter().all(|id| id.starts_with("reaction_")));
    }

    #[test]
    fn a_log_never_shows_how_to_sign_in() {
        let secret = |name: &str| format!("secret-{name}");
        let tokens = Tokens { window: secret("window"), agents: secret("agents"), delivery: secret("delivery") };
        let access = Access { url: "http://127.0.0.1:1".into(), tokens, proof: secret("proof") };
        let shown = format!("{access:?} {access:#?} {:?}", access.tokens);
        assert!(shown.contains("127.0.0.1:1") && !shown.contains("secret"), "{shown}");
    }
}
