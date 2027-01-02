//! The interface to whatever runs the agents, called the harness here. OpenCode is behind it today, in the crate
//! `opencode`. The window and other programs send it [`Command`]s and hear [`Update`]s, and know nothing else about it.
//!
//! A [`crate::Store`] turns updates into the current state. Every command is taken in at once, and what it leads to
//! arrives as updates. A command that didn't work comes back as [`Update::Refused`], also one that the harness has no
//! counterpart for: nothing is dropped in silence. Which commands the adapter carries out today is in
//! `crates/opencode/README.md`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Answer, Attachment, Catalog, Change, Context, Ended, Message, ModelChoice, Overdue, Part, Plan, Project, Request,
    Session, Spent, ThreadsNote, Time, UsageOf, UserMessage, Versions, Waits,
};

/// Called from any thread when [`Agents::poll`] has something.
pub type Waker = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Names a command, to tell which one an [`Update::Done`] or [`Update::Refused`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Ticket(pub u64);

/// Whatever runs the agents.
pub trait Agents {
    /// Starts to listen. Nothing is read or sent before this.
    fn connect(&mut self, waker: Waker);

    /// Asks for something to be done. Its effects come out of [`Self::poll`], the ones that are known at once right
    /// after this call.
    fn send(&mut self, command: Command) -> Ticket;

    /// What changed since the last call, in order. Never waits.
    fn poll(&mut self) -> Vec<Update>;

    /// An id for a session that doesn't exist yet. A later one comes first in the alphabet.
    fn session_id(&self) -> String;

    /// An id for a message. A later one comes last in the alphabet.
    fn message_id(&self) -> String;
}

/// What the harness can be asked to do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    // Reading
    /// The window shows `session`, or a new one that will work in `directory`. Its messages arrive and stay current
    /// until [`Command::Close`].
    Open {
        session: String,
        directory: String,
    },
    /// Asks the harness for `session` when it hasn't named it: one that is archived or old isn't on its list. It arrives as
    /// [`Update::Session`], and with its messages when it is open, or it is [`Update::Gone`]. Only for one that exists: a
    /// new one, whose first message wasn't sent, would be gone too.
    LookUp {
        session: String,
    },
    /// Its messages aren't needed any more.
    Close {
        session: String,
    },
    /// Reads the messages again.
    Reload {
        session: String,
    },
    /// Reads the messages before the oldest that is here ([`Update::Older`]).
    Older {
        session: String,
    },
    /// Reads what can be picked in `directory` ([`Update::Catalog`]).
    Catalog {
        directory: String,
    },
    /// Looks for files of `directory` by a part of their path ([`Update::Found`]).
    Find {
        directory: String,
        words: String,
    },
    /// Reads the entries of a folder ([`Update::Listed`]). `path` is one in `directory`, empty for itself.
    List {
        directory: String,
        path: String,
    },
    /// Reads a file ([`Update::File`]).
    Read {
        directory: String,
        path: String,
    },
    /// Reads the whole change that an approval asks for, also where [`crate::Approval::cut`] names the file. Answered by
    /// [`Update::AskedChange`]. Refused once the request is answered or gone.
    AskedChange {
        request: String,
        path: String,
    },
    /// Replaces a file, or makes it. Answered by [`Update::Written`], or by [`Refusal::Changed`] when the file isn't the
    /// one that it was changed from. Then nothing is written, and whoever asked reads it again and brings both together.
    Write {
        directory: String,
        path: String,
        text: String,
        /// The version that `text` was made from: that of [`Update::File`] or [`Update::Written`]. `None`: there was no
        /// such file.
        from: Option<String>,
    },
    /// Reads which terminals `session` has ([`Update::Terminals`]).
    Terminals {
        session: String,
    },
    /// Starts one in the session's folder. It shows up in [`Update::Terminals`].
    StartTerminal {
        session: String,
        name: String,
        /// What runs in it first, such as the command for a sign-in. The terminal stays when that ends.
        command: Option<String>,
    },
    /// Asks what runs in the terminals of all conversations and threads ([`Update::Running`]).
    Running,
    /// Ends what runs in it, and forgets it.
    EndTerminal {
        terminal: String,
    },
    /// Ends a command that the agent of `session` left running ([`Update::Background`]). The agent is told that the user did it.
    StopBackground {
        session: String,
        id: String,
    },
    /// Reads the end of what such a command wrote ([`Update::BackgroundOutput`]).
    BackgroundOutput {
        session: String,
        id: String,
    },
    /// Tells of changes to a file from now on ([`Update::FileChanged`]).
    Watch {
        directory: String,
        path: String,
    },
    /// Reads what changed in `directory` since the last commit, or since the branch left the main one
    /// ([`Update::Changes`]). [`Refusal::NoRepository`] when nothing keeps versions there.
    Changes {
        directory: String,
        since: Since,
    },
    /// Reads what changed since its last commit in the repository `path` inside of `directory`
    /// ([`ChangeKind::Repository`](crate::ChangeKind::Repository)). Answered by [`Update::Changes`], with paths that begin in
    /// `directory`'s repository.
    Within {
        directory: String,
        path: String,
    },
    /// Starts a repository in `directory`, which has none, and commits nothing. Only for a click of the user. Refused while
    /// an agent there waits for an answer: the harness would forget the question.
    StartGit {
        directory: String,
    },

    // Talking
    /// Starts `session` with its first message.
    Start(Box<Start>),
    Send {
        session: String,
        prompt: Prompt,
        when: When,
    },
    /// Moves a message that waits in the queue into the running turn, or back.
    Move {
        session: String,
        message: String,
        when: When,
    },
    /// Puts the messages that wait in this order. They are all of [`Update::Queue`].
    Order {
        session: String,
        messages: Vec<String>,
    },
    /// Changes a message that waits. [`Refusal::Unsure`]: it can be changed all the same, or gone, and then
    /// [`Update::NotSent`] brought it back before this. Any other refusal: nothing was done.
    Rewrite {
        session: String,
        message: String,
        text: String,
    },
    /// Takes back a message that the agent hasn't read.
    Withdraw {
        session: String,
        message: String,
    },
    /// Ends the running turn. Messages that wait in the queue stay there until [`Command::GoOn`] or the next message.
    Stop {
        session: String,
    },
    /// Goes on with a session that was stopped or is [`Session::halted`].
    GoOn {
        session: String,
        /// Who goes on with it. `None`: the same as before.
        model: Option<ModelChoice>,
        /// Not before this time, such as when a limit renews. It stands in [`crate::Halted::until`] until then.
        at: Option<Time>,
    },
    /// Tells the agent something that the user didn't type. Sending the same `id` twice adds it once.
    Tell {
        session: String,
        id: String,
        text: String,
        /// What the conversation shows in its place.
        label: Option<String>,
        /// Whether the agent starts to work on it. Otherwise it reads it in its next run.
        wake: bool,
    },
    Answer {
        request: String,
        answer: Answer,
    },
    /// A window is open from now on, where the user sees what waits. Only then does the time count after which a request is
    /// denied that nobody answers. [`Update::Overdue`] says when that is.
    Attend,
    /// Answers a request that was denied because nobody answered it in time ([`crate::Denied`]). With `allow` the agent may do
    /// exactly that once, and goes on.
    AnswerLate {
        request: String,
        allow: bool,
    },

    /// Has a model write one text from `prompt` alone: without a session, without anything that was said before, and without
    /// tools. Nothing of it is stored. Answered by [`Update::Composed`].
    Compose {
        prompt: String,
        /// `None`: the one that the harness takes by itself.
        model: Option<ModelChoice>,
    },

    /// Asks with which model `session` wrote the last reply that began no later than `at`. That is a time on the clock of the
    /// computer that the harness runs on, such as one of a message, or one of the tracker, which runs beside it. The
    /// window's own clock can be another one. Answered by [`Update::RanWith`], or refused when it couldn't be found out.
    RanWith {
        session: String,
        at: Time,
    },

    // Changing sessions
    /// Makes a copy of the conversation as it was before `before`, or as it is now. Answered by [`Update::Forked`].
    /// `agent` answers in the copy. `None`: the same as in the conversation.
    Fork {
        session: String,
        before: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    /// Hides the message `to` and all after it. They're gone for good once the next message is sent.
    Rewind {
        session: String,
        to: String,
        /// Whether the files go back too.
        files: bool,
        /// Whether files that the person changed by hand, or may have, can be overwritten. Otherwise nothing is done when there are any
        /// ([`Refusal::Overwrites`]).
        overwrite: bool,
    },
    /// Brings back what [`Command::Rewind`] hid.
    UndoRewind {
        session: String,
        /// The same for files that were changed since the step back.
        overwrite: bool,
    },
    Compact {
        session: String,
    },
    Rename {
        session: String,
        title: String,
    },
    Archive {
        session: String,
        archived: bool,
    },
    Delete {
        session: String,
    },
    /// From now on it works in the folder `directory`, and so do its threads that worked beside it. This also gets a
    /// conversation going again whose folder was moved.
    WorkIn {
        session: String,
        directory: String,
    },
    /// A person has read it up to `until` ([`Session::idle`]).
    Viewed {
        session: String,
        until: Time,
    },

    // What is used up, and what is new
    /// Whether interrupted sessions go on by themselves after a restart. Otherwise they are [`Session::halted`].
    GoOnAfterRestart(bool),
    /// Reads what was used from `from` up to `to` ([`Update::Usage`]).
    Usage {
        of: UsageOf,
        from: Time,
        to: Time,
    },
    /// Reads the limits of every subscription again ([`Update::Limits`]).
    Limits,
    /// Looks for new versions ([`Update::Versions`]).
    Versions,

    /// Something about the accounts at the services with models ([`crate::accounts`]). Answered by [`Update::Accounts`], or
    /// by [`Update::Done`] when there is nothing to tell. No agent, plugin or phone can send it.
    Accounts(crate::accounts::Ask),

    /// Asks the display's own plugin, which keeps what each session shows. The adapter passes `input` and the answer on
    /// without looking inside: their format is in format/README.md. Answered by [`Update::Display`].
    Display {
        session: String,
        directory: String,
        method: String,
        input: Value,
    },
    /// Asks the plugin for tools and project setups, like [`Command::Display`]. Answered by [`Update::Setups`].
    Setups {
        directory: String,
        method: String,
        input: Value,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Start {
    /// From [`Agents::session_id`].
    pub session: String,
    pub place: Place,
    /// The session that it reports to. `None` starts a conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// What it is called. `None`: the harness names it after what it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `None` keeps to what the harness's own settings say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionMode>,
    pub prompt: Prompt,
}

/// Where a session works.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Folder(String),
    /// A new Git worktree of the repository in the folder `of`, on `branch` or on the one that is checked out there.
    NewWorktree {
        of: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
}

/// What an agent may do without asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    AskFirst,
    AcceptEdits,
    FullAccess,
}

/// When an agent that works gets a message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// Before its next step.
    #[default]
    Now,
    /// After what it does now.
    Queued,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Since {
    LastCommit,
    MainBranch,
}

/// A message to an agent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prompt {
    /// From [`Agents::message_id`].
    pub id: String,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attachment>,
    /// The [`crate::Shortcut::id`] to run, with `text` as its input.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<String>,
    /// Who answers from now on, and with what. `None` changes nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionMode>,
}

/// A message that the agent hasn't read yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub message: UserMessage,
    pub when: When,
}

/// Why something wasn't done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The harness has no way to do it.
    NotSupported(String),
    Failed(String),
    /// The harness says that there is no such file. For [`Command::Write`]: it was deleted since it was read, and nothing
    /// was done. Any other reason, such as no connection or no right to see it, is another refusal.
    NoFile {
        why: String,
        path: String,
    },
    /// Neither the folder nor one above it is a repository. [`Command::StartGit`] makes it one.
    NoRepository(String),
    /// It was changed by somebody else since, so nothing was done.
    Changed(String),
    /// It would overwrite files that may hold something of the person's, or leave some as they are although the person wants
    /// them back. So nothing was done. The command can be given
    /// again with `overwrite`, once the person knows. The paths begin at the root of the repository.
    Overwrites {
        why: String,
        /// Those that the person changed by hand.
        files: Vec<String>,
        /// Those where nobody can tell who changed them: they changed while the agent worked, and no tool that edits files
        /// named them. The agent may have done it with a command, or the person in the meantime.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        unclear: Vec<String>,
        /// Those that the agent changed and that don't go back: the harness keeps no older version of them, because Git
        /// doesn't know them. There may be more that a command changed.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        stays: Vec<String>,
        /// No file goes back at all.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        nothing: bool,
    },
    /// These files were changed since the agent asked to change them, and allowing it would undo that. So the request wasn't
    /// answered and goes on waiting. The paths are those in [`crate::Approval::step`], and [`crate::Moved::from`] for a file
    /// that would be moved. It can be allowed all the same with
    /// [`crate::Answer::Anyway`].
    Outdated {
        why: String,
        files: Vec<String>,
    },
    /// The connection broke before an answer came: it may have been done.
    Unsure(String),
}

/// What the harness says. A recording ([`crate::recordings`]) is a list of these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
// Not `expect`: in the browser it is small enough.
#[allow(clippy::large_enum_variant, reason = "a request comes seldom, and every part matches on it")]
pub enum Update {
    // The connection
    /// Updates come in from now on, for the first time or again. Everything that may have changed arrives anew.
    Connected,
    /// Nothing comes in, and why. The adapter tries again by itself.
    Offline(String),
    /// What may be out of date or missing, and why, until the next one of these. Empty when all is well.
    Trouble(Vec<String>),
    /// It isn't known who answers in a new conversation in `directory`, or nobody can. `None` when that is over.
    Unanswered {
        directory: String,
        unanswered: Option<Unanswered>,
    },
    /// Something went wrong that no other update says.
    Problem(String),
    /// A command that has no update of its own was carried out.
    Done(Ticket),
    Refused {
        ticket: Ticket,
        why: Refusal,
    },

    // Projects and sessions
    /// All that the harness knows.
    Projects(Vec<Project>),
    /// The newest conversations arrived, each in a [`Update::Session`] before this. There are more, which follow, and then
    /// [`Update::AllSessions`]. A short list has only that.
    NewestSessions,
    /// The list of conversations arrived: every one of them was in a [`Update::Session`] before this.
    AllSessions,
    /// A session, new or changed.
    Session(Box<Session>),
    /// It was deleted.
    Gone(String),
    /// Whether the agent works on it, or is about to.
    Works {
        session: String,
        works: bool,
    },
    /// Whether all threads of the conversation are known.
    Threads {
        session: String,
        note: Option<ThreadsNote>,
    },
    Forked {
        ticket: Ticket,
        session: String,
    },

    // Messages. They come for open sessions only.
    /// The messages arrived, all in place of those before.
    Messages {
        session: String,
        messages: Vec<Message>,
        /// Whether there are older ones to ask for.
        older: bool,
    },
    /// Older messages, to put before the others.
    Older {
        session: String,
        messages: Vec<Message>,
        older: bool,
    },
    /// The messages didn't load, and why. The adapter tries again by itself.
    MessagesFailed {
        session: String,
        why: String,
    },
    /// A message, new or changed.
    Message {
        session: String,
        message: Box<Message>,
    },
    /// More of a text or a thought. The part exists already.
    Text {
        session: String,
        message: String,
        part: usize,
        text: String,
    },
    /// A part of a reply, new or changed.
    Part {
        session: String,
        message: String,
        part: usize,
        content: Box<Part>,
    },
    MessageGone {
        session: String,
        message: String,
    },
    /// The harness has the user's message.
    Sent {
        session: String,
        message: String,
    },
    /// It doesn't, or didn't say so. The text goes back to where it was written.
    NotSent {
        session: String,
        message: String,
        text: String,
        /// With their content, when the server still had it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<Attachment>,
        why: Refusal,
    },

    /// The messages that wait for the agent, all of them, the next one first. They aren't among the others until the agent
    /// reads them.
    Queue {
        session: String,
        waiting: Vec<Waiting>,
    },
    /// How full the conversation is.
    Context {
        session: String,
        context: Context,
    },

    /// What the model wrote for the command `ticket`.
    Composed {
        ticket: Ticket,
        text: String,
    },

    /// The answer to [`Command::RanWith`]. `None`: there is no such reply, or it names no model.
    RanWith {
        ticket: Ticket,
        model: Option<ModelChoice>,
    },

    // Requests
    Asked(Request),
    /// An answer is on its way, or `false`: it didn't get through and can be given again.
    Answering {
        request: String,
        sent: bool,
    },
    /// How a request ended. It comes right before its [`Update::Answered`].
    Ended {
        request: String,
        how: Ended,
    },
    /// It was answered here or elsewhere, or isn't asked any more.
    Answered(String),
    /// Whether everything that waits is known.
    Waits(Waits),

    // What is used up, and what is new
    /// Every subscription, in place of those before.
    Limits(Vec<Plan>),
    Versions(Versions),
    /// One entry for each model.
    Usage {
        ticket: Ticket,
        spent: Vec<Spent>,
    },

    /// The answer to a [`Command::Accounts`].
    Accounts {
        ticket: Ticket,
        told: crate::accounts::Told,
    },
    /// Somebody signed in or out, maybe in another window.
    AccountsChanged,

    // Answers to questions
    Catalog {
        directory: String,
        catalog: Result<Catalog, String>,
    },
    Found {
        ticket: Ticket,
        paths: Vec<String>,
    },
    Listed {
        ticket: Ticket,
        entries: Vec<Entry>,
    },
    File {
        ticket: Ticket,
        file: Attachment,
        /// Names this content, for [`Command::Write`]. Two contents that differ never have the same.
        version: String,
    },
    /// The whole change that `request` would make to `path`: every part of it, one diff after the other. It can be very
    /// large. It stands here as the agent wrote it, also with control characters and signs that turn the direction of
    /// writing around, so whoever shows it has to make them visible.
    AskedChange {
        request: String,
        path: String,
        patch: String,
    },
    /// The file was written.
    Written {
        ticket: Ticket,
        version: String,
    },
    /// Every terminal of the session.
    Terminals {
        session: String,
        terminals: Vec<Terminal>,
    },
    /// All commands that agents left running in the background, of every conversation and thread, the oldest first. It comes at the
    /// start and whenever one begins or ends.
    Background(Vec<Background>),
    BackgroundOutput {
        ticket: Ticket,
        text: String,
        /// There was more before that.
        cut: bool,
    },
    Changes {
        ticket: Ticket,
        changes: Vec<Change>,
    },
    /// What runs in terminals. A shell that waits for a command isn't among them, and neither is what a shell runs in the
    /// background.
    Running {
        ticket: Ticket,
        programs: Vec<Running>,
    },
    /// A file that is watched changed.
    FileChanged {
        directory: String,
        path: String,
    },
    /// The display's plugin answered the command `ticket`, or, without one, says that what `session` shows has changed.
    Display {
        ticket: Option<Ticket>,
        session: String,
        answer: Result<Value, DisplayRefusal>,
    },
    /// The plugin for tools and project setups answered the command `ticket`, or, without one, says that something
    /// changed for the folder.
    Setups {
        ticket: Option<Ticket>,
        directory: String,
        answer: Result<Value, DisplayRefusal>,
    },
    /// What becomes of the requests that nobody answers, all of it, whenever it changes.
    Overdue(Overdue),
    /// The plugins of the harness changed: one that was missing may be there now.
    PluginsChanged,
}

/// An entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// In the folder that was asked about.
    pub path: String,
    pub folder: bool,
}

/// A command that an agent started in the background, such as a server. It runs on when the agent has ended its turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Background {
    pub id: String,
    pub session: String,
    /// As the agent wrote it.
    pub command: String,
    pub started: Time,
}

/// A terminal on the server. It runs on when nobody looks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terminal {
    pub id: String,
    /// What it was called when it was started. It stays, whatever the shell calls itself.
    pub name: String,
    /// Whether somebody gave it that name. Otherwise it is what the program in it says, which can say anything.
    #[serde(default)]
    pub named: bool,
    /// Where it was started. Empty when nobody knows.
    #[serde(default)]
    pub folder: String,
    /// What runs in it besides its shell.
    #[serde(default)]
    pub program: Option<String>,
    /// Whether the program in it still runs.
    pub runs: bool,
}

impl Terminal {
    /// The name for a new one, which none of `all` has.
    pub fn free_name(all: &[Terminal]) -> String {
        let mut names = (1..).map(|at| format!("Terminal {at}"));
        names.find(|name| all.iter().all(|one| one.name != *name)).expect("there is always a next number")
    }
}

/// Why it isn't known who answers in the conversations of a folder that have no agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unanswered {
    pub why: Vec<String>,
    /// Whether that is only about conversations that began already.
    pub begun: bool,
    /// Conversations where the person picked who answers, and that have no agent all the same: the harness doesn't keep it
    /// when that agent answered there last.
    pub except: Vec<String>,
}

/// Something that runs in a terminal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub session: String,
    /// The [`Terminal::name`].
    pub terminal: String,
    /// The name of the program, without what it was given. `None` when the harness can't tell whether something runs.
    pub program: Option<String>,
}

/// Why a plugin of ours did nothing: the display's, or the one for tools and project setups.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayRefusal {
    /// The harness runs without it.
    NoPlugin,
    /// It said no, and why.
    Refused(String),
    /// It couldn't be asked, or its answer was lost.
    Failed(String),
}

impl Refusal {
    pub fn words(&self) -> &str {
        match self {
            Refusal::NotSupported(why)
            | Refusal::Failed(why)
            | Refusal::NoRepository(why)
            | Refusal::Changed(why)
            | Refusal::NoFile { why, .. }
            | Refusal::Overwrites { why, .. }
            | Refusal::Outdated { why, .. }
            | Refusal::Unsure(why) => why,
        }
    }
}
