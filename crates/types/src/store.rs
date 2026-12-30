use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::agents::{Background, Terminal, Unanswered, Waiting};
use crate::session::COORDINATOR;
use crate::tracker::{Event, Record, Task, TaskState};
use crate::{
    Catalog, Context, Family, Halt, Halted, Limit, Message, Model, ModelChoice, Outcome, Part, Plan, Projects, Request,
    Session, Time, Update, UsedUp, Versions, tracker,
};

/// Everything the harness and the tracker said, as it is now. The window draws from this and nothing else.
#[derive(Clone, Debug, Default)]
pub struct Store {
    /// Why nothing arrives from the harness right now.
    pub offline: Option<String>,
    /// What may be out of date or missing.
    pub trouble: Vec<String>,
    /// Why it isn't known who answers in new conversations, by folder.
    unanswered: HashMap<String, Unanswered>,
    pub projects: Projects,
    pub family: Family,
    sessions: HashMap<String, Session>,
    gone: HashSet<String>,
    works: HashSet<String>,
    threads: HashMap<String, ThreadsNote>,
    talks: HashMap<String, Talk>,
    /// The commands that agents left running, the oldest first.
    background: Vec<Background>,
    requests: Vec<Request>,
    /// Requests whose answer is on its way.
    answering: HashSet<String>,
    pub waits: Waits,
    /// By folder.
    catalogs: HashMap<String, Result<Catalog, String>>,
    pub records: tracker::Records,
    /// Every subscription. `None` until the harness told.
    pub plans: Option<Vec<Plan>>,
    pub versions: Versions,
}

/// The messages of an open session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    pub messages: Vec<Message>,
    /// They arrived once. Until then some may be missing.
    pub loaded: bool,
    /// Whether there are older ones to ask for.
    pub older: bool,
    /// Why they didn't load, or may be out of date.
    pub problem: Option<String>,
    /// The messages that the agent hasn't read yet, the next one first.
    pub waiting: Vec<Waiting>,
    /// How full it is, once that is known.
    pub context: Option<Context>,
    pub terminals: Vec<Terminal>,
}

/// A limit that is used up, and the sessions that it stopped. The user is asked once for all of them. It can stop one more
/// after it renewed: `used_up` is the one that renews last.
#[derive(Clone, Debug, PartialEq)]
pub struct UsedUpBy<'a> {
    pub used_up: &'a UsedUp,
    pub sessions: Vec<&'a Session>,
}

/// Whether everything is known that waits for the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Waits {
    /// The harness wasn't heard yet.
    #[default]
    Unknown,
    /// Something may wait that the harness couldn't be asked about.
    Unsure,
    Known,
}

/// Why the threads of a conversation may not be all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadsNote {
    Loading,
    /// They didn't arrive in time and were asked for again.
    Late,
}

/// What a conversation or a thread is up to, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Waits,
    /// A message the person sent from it didn't get to the harness.
    Unsent,
    Works,
    Failed,
    NewReply,
    /// It goes on by itself when a limit renews, as the person chose.
    Later,
    /// The person started writing, and the harness hasn't heard of it.
    Draft,
    Idle,
}

/// Something the person wrote and hasn't sent. The text box keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub session: String,
    /// The folder the session works in, or will.
    pub directory: String,
    /// Its first words, when there are any.
    pub words: Option<String>,
    /// It was sent and came back.
    pub unsent: bool,
    /// Its words were written in another conversation, which was deleted.
    pub was_in: Option<Deleted>,
    /// It begins in place of a conversation that was deleted, as the Coordinator of its project if that has none.
    pub replaces: bool,
    /// It takes the place of the project's main channel, with its name and its Coordinator, once its first message is there.
    pub afresh: bool,
}

/// A conversation or a thread that is no more.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deleted {
    /// `None`: nobody knows it any more.
    pub name: Option<String>,
}

impl Deleted {
    /// For the user, about what they wrote in it.
    pub fn says(&self) -> String {
        match &self.name {
            Some(name) => format!("These words were in #{name}, which was deleted."),
            None => "These words were in a conversation that was deleted.".into(),
        }
    }
}

impl Store {
    /// Why it isn't known who answers in the conversations in `directory` that have no agent.
    pub fn unanswered(&self, directory: &str) -> Option<&Unanswered> {
        self.unanswered.get(directory)
    }

    /// The same for the conversation `session` there. `picked`: the person picked an agent for its next message.
    pub fn unanswered_in(&self, session: &str, directory: &str, picked: bool) -> &[String] {
        let Some(unanswered) = self.unanswered.get(directory) else { return &[] };
        let is_nameless = match self.session(session) {
            // A thread reports to another conversation, and nobody waits for it here.
            Some(info) => info.agent.is_none() && info.parent.is_none() && !unanswered.except.contains(&info.id),
            None => !picked && !unanswered.begun,
        };
        if is_nameless { &unanswered.why } else { &[] }
    }

    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Connected => self.offline = None,
            Update::Offline(why) => self.offline = Some(why),
            Update::Trouble(trouble) => self.trouble = trouble,
            Update::Unanswered { directory, unanswered: None } => _ = self.unanswered.remove(&directory),
            Update::Unanswered { directory, unanswered: Some(unanswered) } => {
                self.unanswered.insert(directory, unanswered);
            }
            Update::Projects(projects) => self.projects.listed(projects),
            Update::Session(session) => {
                self.family.learn(&session.id, session.parent.as_deref());
                self.gone.remove(&session.id);
                let stopped = matches!(&session.halted, Some(Halted { why: Halt::UsedUp(_), .. }));
                self.sessions.insert(session.id.clone(), *session);
                if stopped {
                    self.learn_renewals();
                }
            }
            Update::Gone(session) => {
                self.sessions.remove(&session);
                self.works.remove(&session);
                self.threads.remove(&session);
                self.talks.remove(&session);
                self.gone.insert(session);
            }
            Update::Works { session, works } => {
                if works {
                    self.works.insert(session);
                } else {
                    self.works.remove(&session);
                }
            }
            Update::Threads { session, note } => {
                match note {
                    Some(note) => self.threads.insert(session, note),
                    None => self.threads.remove(&session),
                };
            }
            Update::Messages { session, messages, older } => {
                let talk = self.talks.entry(session).or_default();
                (talk.messages, talk.loaded, talk.older, talk.problem) = (messages, true, older, None);
            }
            Update::Older { session, messages, older } => {
                let talk = self.talks.entry(session).or_default();
                talk.messages.splice(0..0, messages);
                talk.older = older;
            }
            Update::MessagesFailed { session, why } => self.talks.entry(session).or_default().problem = Some(why),
            Update::Message { session, message } => {
                let messages = &mut self.talks.entry(session).or_default().messages;
                match messages.iter_mut().rfind(|known| known.id() == message.id()) {
                    Some(known) => *known = *message,
                    None => messages.push(*message),
                }
            }
            Update::Text { session, message, part, text } => {
                match self.part(&session, &message, part) {
                    Some(Part::Text { text: known } | Part::Reasoning { text: known, .. }) => known.push_str(&text),
                    found => panic!("text for part {part} of {message}, which is {found:?}"),
                };
            }
            Update::Part { session, message, part, content } => {
                let Some(Message::Reply(reply)) = self.message(&session, &message) else {
                    panic!("part {part} of {message}, which is no reply")
                };
                assert!(part <= reply.parts.len(), "part {part} of {message} came before the one in front of it");
                if part == reply.parts.len() { reply.parts.push(*content) } else { reply.parts[part] = *content }
            }
            Update::MessageGone { session, message } => {
                if let Some(talk) = self.talks.get_mut(&session) {
                    talk.messages.retain(|known| known.id() != message);
                }
            }
            Update::Queue { session, waiting } => self.talks.entry(session).or_default().waiting = waiting,
            Update::Context { session, context } => self.talks.entry(session).or_default().context = Some(context),
            Update::Background(commands) => self.background = commands,
            Update::Terminals { session, terminals } => self.talks.entry(session).or_default().terminals = terminals,
            Update::Limits(plans) => {
                self.plans = Some(plans);
                self.learn_renewals();
            }
            Update::Versions(versions) => self.versions = versions,
            // One that is known may have changed: the call that asks can be known only later.
            Update::Asked(request) => match self.requests.iter_mut().find(|known| known.id == request.id) {
                Some(known) => *known = request,
                None => self.requests.push(request),
            },
            Update::Answering { request, sent } => {
                if sent {
                    self.answering.insert(request);
                } else {
                    self.answering.remove(&request);
                }
            }
            Update::Answered(request) => {
                self.answering.remove(&request);
                self.requests.retain(|known| known.id != request);
            }
            Update::Waits(waits) => self.waits = waits,
            Update::Catalog { directory, catalog } => {
                self.catalogs.insert(directory, catalog);
            }
            // These answer whoever asked, and are nothing to keep.
            Update::NewestSessions
            | Update::AllSessions
            | Update::Ended { .. }
            | Update::Problem(_)
            | Update::Done(_)
            | Update::Refused { .. }
            | Update::Forked { .. }
            | Update::Sent { .. }
            | Update::NotSent { .. }
            | Update::Composed { .. }
            | Update::RanWith { .. }
            | Update::Found { .. }
            | Update::Listed { .. }
            | Update::File { .. }
            | Update::Written { .. }
            | Update::AskedChange { .. }
            | Update::Changes { .. }
            | Update::Running { .. }
            | Update::BackgroundOutput { .. }
            | Update::Usage { .. }
            | Update::FileChanged { .. }
            | Update::Display { .. }
            | Update::Setups { .. }
            | Update::Accounts { .. }
            | Update::AccountsChanged
            | Update::PluginsChanged => {}
        }
    }

    fn message(&mut self, session: &str, message: &str) -> Option<&mut Message> {
        self.talks.get_mut(session)?.messages.iter_mut().rfind(|known| known.id() == message)
    }

    fn part(&mut self, session: &str, message: &str, part: usize) -> Option<&mut Part> {
        match self.message(session, message)? {
            Message::Reply(reply) => reply.parts.get_mut(part),
            _ => None,
        }
    }

    /// Shows the projects of the conversations and the folders in `open`. See [`Projects::arrange`].
    pub fn arrange(&mut self, open: &[String]) {
        let conversations = self.sessions.values().filter(|session| is_conversation(session));
        self.projects.arrange(conversations, open);
    }

    // Sessions

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.get(id)
    }

    /// Whether the harness said that there's no such session any more.
    pub fn is_gone(&self, id: &str) -> bool {
        self.gone.contains(id)
    }

    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.sessions.values()
    }

    /// The conversations a person started, without the archived ones, the latest first.
    pub fn all_conversations(&self) -> Vec<&Session> {
        let mut found: Vec<&Session> = self.sessions().filter(|session| is_conversation(session)).collect();
        found.sort_by_key(|session| (std::cmp::Reverse(session.active()), session.id.clone()));
        found
    }

    /// Whether some conversations may belong to the project in the folder `home`, and the harness hasn't said it yet.
    pub fn is_loading(&self, home: &str) -> bool {
        let unknown = self.sessions().filter(|session| is_conversation(session) && !self.projects.is_placed(session));
        let unknown: std::collections::HashSet<&String> = unknown.filter_map(|one| one.project.as_ref()).collect();
        // Mostly there are none, and then nobody looks through all of them.
        !unknown.is_empty()
            && (self.projects.at(home).is_some_and(|project| unknown.contains(&project.id))
                || self
                    .conversations(home)
                    .iter()
                    .any(|one| one.project.as_ref().is_some_and(|id| unknown.contains(id))))
    }

    /// Those of the project in the folder `home`, the latest first.
    pub fn conversations(&self, home: &str) -> Vec<&Session> {
        let ours = |session: &&Session| self.projects.home(session) == home && self.projects.is_placed(session);
        self.all_conversations().into_iter().filter(ours).collect()
    }

    /// The Coordinator of the project in the folder `home`: the conversation with that role in the folder itself that was
    /// started last. The tasks' plugin has the same rule, and both read `format/coordinator.json`.
    pub fn coordinator(&self, home: &str) -> Option<&Session> {
        let is_one = |session: &&Session| session.agent.as_deref() == Some(COORDINATOR) && session.directory == home;
        let all = self.sessions().filter(|session| is_conversation(session)).filter(is_one);
        all.max_by_key(|session| (session.created, &session.id))
    }

    /// Every thread that the conversation `root` started, directly or through others, the newest first.
    pub fn threads(&self, root: &str) -> Vec<&Session> {
        let started = |session: &&Session| session.id != root && self.family.descends(&session.id, root);
        let mut found: Vec<&Session> = self.sessions().filter(started).collect();
        found.sort_by_key(|session| (std::cmp::Reverse(session.created), session.id.clone()));
        found
    }

    pub fn threads_note(&self, root: &str) -> Option<ThreadsNote> {
        self.threads.get(root).copied()
    }

    /// The conversation `session` belongs to: the first of its line that is known.
    pub fn root<'a>(&'a self, session: &'a str) -> &'a str {
        self.family.root(session).unwrap_or(session)
    }

    /// The folder of the project that `session` belongs to. A thread belongs where its conversation does. `None` for a
    /// session that the harness doesn't have yet, or whose clone it hasn't named: [`Projects::around`] its folder says it then.
    pub fn home(&self, session: &str) -> Option<&str> {
        let found = self.session(self.root(session)).or_else(|| self.session(session));
        found.filter(|session| self.projects.is_placed(session)).map(|session| self.projects.home(session))
    }

    /// Whether the agent works on it, or is about to.
    pub fn works(&self, session: &str) -> bool {
        self.works.contains(session)
    }

    /// All that work.
    pub fn working(&self) -> impl Iterator<Item = &str> {
        self.works.iter().map(String::as_str)
    }

    // Messages

    /// The messages of `session`, if it was opened and any arrived.
    pub fn talk(&self, session: &str) -> Option<&Talk> {
        self.talks.get(session)
    }

    // Requests

    /// All that wait, in the order they came.
    pub fn requests(&self) -> &[Request] {
        &self.requests
    }

    pub fn request(&self, id: &str) -> Option<&Request> {
        self.requests.iter().find(|request| request.id == id)
    }

    pub fn answering(&self, id: &str) -> bool {
        self.answering.contains(id)
    }

    /// Whether `request` is to be answered in `session`, which works in `directory`: its own requests and those of what
    /// it started. A conversation also has those of its folder that no session made.
    pub fn shows(&self, session: &str, directory: &str, request: &Request) -> bool {
        match &request.session {
            None => self.family.parent(session).is_none() && request.directory.as_deref() == Some(directory),
            Some(asker) => self.family.descends(asker, session),
        }
    }

    /// The folder of the project that `request` comes from. `None` while that isn't known.
    pub fn home_of_request<'a>(&'a self, request: &'a Request) -> Option<&'a str> {
        match &request.session {
            None => request.directory.as_deref().map(|directory| self.projects.around(directory)),
            Some(session) => self.home(session),
        }
    }

    /// The name of the agent `id` in `session`, as the harness shows it, or its id with a capital letter.
    pub fn agent_name(&self, session: &str, id: &str) -> String {
        let catalog = self.session(session).and_then(|session| self.catalog(&session.directory));
        let known = catalog.and_then(|catalog| catalog.as_ref().ok());
        let known = known.and_then(|catalog| catalog.agents.iter().find(|agent| agent.id == id));
        if let Some(agent) = known.filter(|agent| !agent.name.is_empty()) {
            return agent.name.clone();
        }
        let mut letters = id.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    }

    /// What can be picked in `directory`. `None` until it arrived.
    pub fn catalog(&self, directory: &str) -> Option<&Result<Catalog, String>> {
        self.catalogs.get(directory)
    }

    /// What a model is called, when any folder's catalog that has arrived knows it.
    pub fn model(&self, choice: &ModelChoice) -> Option<&Model> {
        self.catalogs.values().flatten().find_map(|catalog| catalog.model(choice))
    }

    /// When the limit that stopped a session renews is told by the provider's refusal or by its list of limits. Whoever shows
    /// one finds it in the session, wherever it came from.
    fn learn_renewals(&mut self) {
        let plans = self.plans.as_deref().unwrap_or_default();
        for session in self.sessions.values_mut() {
            let Some(Halted { why: Halt::UsedUp(used_up), .. }) = &mut session.halted else { continue };
            if used_up.renews.is_some() {
                continue;
            }
            let limits = plans.iter().filter(|plan| plan.provider == used_up.provider).flat_map(|plan| &plan.limits);
            // One with room again has renewed since, and its next renewal is another.
            let is_it = |limit: &&Limit| limit.used_up && used_up.limit.as_ref().is_none_or(|name| *name == limit.name);
            // Without a name it can be any of them, and all have to renew.
            let renews: Option<Vec<Time>> = limits.filter(is_it).map(|limit| limit.renews).collect();
            used_up.renews = renews.and_then(|all| all.into_iter().max());
        }
    }

    /// The limits that are used up, with the sessions that wait for the person to say how to go on, the first by name.
    pub fn used_up(&self) -> Vec<UsedUpBy<'_>> {
        let mut found: Vec<UsedUpBy> = Vec::new();
        let mut sessions: Vec<&Session> = self.sessions().filter(|session| self.waits_to_go_on(session)).collect();
        sessions.sort_by_key(|session| (session.created, &session.id));
        for session in sessions {
            let Some(Halted { why: Halt::UsedUp(used_up), .. }) = &session.halted else { continue };
            let same = |known: &&mut UsedUpBy| {
                (&known.used_up.provider, &known.used_up.limit) == (&used_up.provider, &used_up.limit)
            };
            match found.iter_mut().find(same) {
                Some(known) => {
                    known.sessions.push(session);
                    if used_up.renews > known.used_up.renews {
                        known.used_up = used_up;
                    }
                }
                None => found.push(UsedUpBy { used_up, sessions: vec![session] }),
            }
        }
        found.sort_by_key(|found| (&found.used_up.provider, &found.used_up.limit));
        found
    }

    /// The questions about tasks that wait for a word of the user ([`tracker::Records::questions`]), each with the conversation that
    /// the answer goes to.
    pub fn questions(&self) -> Vec<(&Record, &Event, Option<&str>)> {
        let asked =
            self.records.questions().into_iter().map(|(record, event, task)| (record, event, task.session.as_deref()));
        // One that works was answered, and the tracker hears of that later.
        let waits = |session: &str| !self.works(session) && !self.is_gone(session);
        asked.filter(|(.., session)| session.is_none_or(waits)).collect()
    }

    // What goes on

    /// What `session` itself is up to, whatever its threads do. `draft` is what the text box keeps for it.
    pub fn state(&self, session: &str, draft: Option<&Draft>) -> State {
        if self.requests.iter().any(|request| request.session.as_deref() == Some(session))
            || self.session(session).is_some_and(|session| self.waits_to_go_on(session))
        {
            State::Waits
        } else if draft.is_some_and(|draft| draft.unsent) {
            State::Unsent
        } else if self.works(session) {
            State::Works
        } else {
            self.rest(session, draft)
        }
    }

    /// What the conversation `root` and its threads are up to together.
    pub fn whole_state(&self, root: &str, draft: Option<&Draft>) -> State {
        let ours = |session: &str| self.family.descends(session, root);
        if self.requests.iter().any(|request| request.session.as_deref().is_some_and(ours))
            || self.sessions().any(|session| self.waits_to_go_on(session) && ours(&session.id))
        {
            State::Waits
        } else if draft.is_some_and(|draft| draft.unsent) {
            State::Unsent
        } else if self.working().any(ours) {
            State::Works
        } else {
            self.rest(root, draft)
        }
    }

    /// Whether it stands still until the person says how to go on.
    fn waits_to_go_on(&self, session: &Session) -> bool {
        session.halted.as_ref().is_some_and(|halted| halted.until.is_none()) && !self.is_over(session)
    }

    /// The task of a Worker that has ended, with its record, and when that was.
    fn task_ended(&self, session: &Session) -> Option<(&Record, &Task, Time)> {
        session.parent.as_ref()?;
        let (record, task) = self.records.task_of(&session.id)?;
        Some((record, task, self.records.ended(record)?))
    }

    /// Whether nothing of a Worker's task is left to go on with: the user stopped it while a limit was used up, for example. A run
    /// that began after that is one that they wanted.
    fn is_over(&self, session: &Session) -> bool {
        self.task_ended(session).is_some_and(|(.., ended)| !ran_after(session, ended))
    }

    /// How `session` ended. A Worker that says that its task failed ends its turn well, so for the harness it succeeded. When the user
    /// talks to it again, only what goes wrong then counts more than the task: a task that failed isn't done because its Worker
    /// answered a question about it.
    pub fn outcome(&self, session: &Session) -> Option<Outcome> {
        let Some((record, task, ended)) = self.task_ended(session) else { return session.outcome };
        if ran_after(session, ended) && matches!(session.outcome, Some(Outcome::Failed | Outcome::Stopped)) {
            return session.outcome;
        }
        Some(match task.state {
            TaskState::Done => Outcome::Succeeded,
            _ if self.records.was_stopped(&record.id) => Outcome::Stopped,
            _ => Outcome::Failed,
        })
    }

    /// The commands that the agent of `session` left running, the oldest first.
    pub fn background(&self, session: &str) -> impl Iterator<Item = &Background> {
        self.background.iter().filter(move |command| command.session == session)
    }

    /// The state of a session that neither works nor waits.
    fn rest(&self, session: &str, draft: Option<&Draft>) -> State {
        match self.session(session) {
            Some(session) if session.halted.is_some() && !self.is_over(session) => State::Later,
            // A thread is never marked as read: it reports to its coordinator, which has the reply for the person.
            Some(session) if session.parent.is_some() => match self.outcome(session) {
                Some(Outcome::Failed) => State::Failed,
                _ => State::Idle,
            },
            // The harness keeps the outcome until the next run, and an error the person has seen isn't news.
            Some(session) if session.unread() => match session.outcome {
                Some(Outcome::Failed) => State::Failed,
                _ => State::NewReply,
            },
            Some(_) => State::Idle,
            None if draft.is_some_and(|draft| draft.words.is_some()) => State::Draft,
            None => State::Idle,
        }
    }
}

/// What a phone's notification about one of [`Store::questions`] is called, so that it can be taken away again.
pub fn question_name(event: &Record) -> String {
    format!("task/{}", event.id)
}

/// Whether the last run of `session` began after `ended`.
fn ran_after(session: &Session, ended: Time) -> bool {
    session.began.is_some_and(|began| began > ended)
}

fn is_conversation(session: &Session) -> bool {
    session.parent.is_none() && session.archived.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reply;

    fn reply(parts: Vec<Part>) -> Update {
        let message = Box::new(Message::Reply(Box::new(Reply { id: "m".into(), parts, ..Reply::default() })));
        Update::Message { session: "s".into(), message }
    }

    fn words(store: &Store) -> String {
        let Message::Reply(reply) = &store.talk("s").unwrap().messages[0] else { panic!("no reply") };
        reply.text()
    }

    #[test]
    fn a_reply_grows() {
        let mut store = Store::default();
        store.apply(reply(vec![Part::Text { text: "Hel".into() }]));
        let more = Update::Text { session: "s".into(), message: "m".into(), part: 0, text: "lo".into() };
        store.apply(more);
        assert_eq!(words(&store), "Hello");
        let second = Box::new(Part::Text { text: "there".into() });
        store.apply(Update::Part { session: "s".into(), message: "m".into(), part: 1, content: second });
        assert_eq!(words(&store), "Hello\n\nthere");
        assert_eq!(store.talk("s").unwrap().messages.len(), 1);
    }

    #[test]
    #[should_panic(expected = "came before the one in front of it")]
    fn a_part_that_skips_one_is_a_defect() {
        let mut store = Store::default();
        store.apply(reply(Vec::new()));
        let content = Box::new(Part::Text { text: "late".into() });
        store.apply(Update::Part { session: "s".into(), message: "m".into(), part: 1, content });
    }

    #[test]
    fn a_used_up_limit_is_asked_about_once() {
        let mut store = Store::default();
        let halted = |id: &str, provider: &str, until| {
            let used_up = UsedUp { provider: provider.into(), limit: Some("Week".into()), renews: Some(9) };
            let halted = Some(Halted { why: Halt::UsedUp(used_up), until });
            Update::Session(Box::new(Session { id: id.into(), halted, ..Session::default() }))
        };
        for (id, provider) in [("a", "one"), ("b", "two"), ("c", "one")] {
            store.apply(halted(id, provider, None));
        }
        let asked = |store: &Store| -> Vec<Vec<String>> {
            store.used_up().iter().map(|by| by.sessions.iter().map(|session| session.id.clone()).collect()).collect()
        };
        assert_eq!(asked(&store), [vec!["a", "c"], vec!["b"]]);
        // One that it stopped again, after it renewed.
        let mut later = halted("d", "one", None);
        let Update::Session(session) = &mut later else { unreachable!() };
        let Some(Halted { why: Halt::UsedUp(used_up), .. }) = &mut session.halted else { unreachable!() };
        used_up.renews = Some(90);
        let mut again = store.clone();
        again.apply(later);
        assert_eq!(asked(&again), [vec!["a", "c", "d"], vec!["b"]]);
        assert_eq!(again.used_up()[0].used_up.renews, Some(90));
        assert_eq!(store.state("a", None), State::Waits);
        store.apply(halted("a", "one", Some(9)));
        assert_eq!(asked(&store), [vec!["c"], vec!["b"]]);
        assert_eq!((store.state("a", None), store.whole_state("a", None)), (State::Later, State::Later));
    }

    /// A store with the thread "a", whose task ended at 9 and was changed at `changed`, and whose last run is `run`. `ended`: who
    /// wrote the event about the end, and when.
    fn with_task(state: TaskState, changed: Time, ended: &[(tracker::Author, Time)], run: Session) -> Store {
        use crate::tracker::{Author, Content, Happened, Mark, Task, sample};
        let mut store = Store::default();
        let task = Task {
            project: "project_1".into(),
            issue: None,
            goal: "Light it".into(),
            agent: None,
            model: None,
            permissions: None,
            place: crate::agents::Place::Folder("/work".into()),
            check: String::new(),
            state,
            session: Some("a".into()),
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 1.0,
        };
        let mut record = sample("task_1", Author::User, 1, Content::Task(Box::new(task)));
        record.changed = Mark { by: Author::User, at: changed };
        let ends = ended.iter().enumerate().map(|(number, (by, at))| {
            let event = Event {
                project: "project_1".into(),
                task: Some("task_1".into()),
                who: by.clone(),
                what: if state == TaskState::Done { Happened::Finished } else { Happened::Failed },
                text: "It ended.".into(),
                why: None,
                asks: None,
                leads_to: None,
                at: *at,
            };
            sample(&format!("event_{number}"), by.clone(), *at, Content::Event(event))
        });
        for record in std::iter::once(record).chain(ends) {
            store.records.apply(tracker::Update::Record(Box::new(record)));
        }
        store.apply(Update::Session(Box::new(Session { id: "a".into(), parent: Some("lead".into()), ..run })));
        store
    }

    #[test]
    fn a_task_that_ended_waits_for_no_limit_and_no_restart() {
        use crate::tracker::Author;
        let used_up = Halt::UsedUp(UsedUp { provider: "one".into(), limit: None, renews: None });
        let worker = || vec![(Author::Agent("a".into()), 9)];
        for (state, began, changed, ended, waits) in [
            (TaskState::Working, 5, 9, vec![], true),
            (TaskState::NeedsUser, 5, 9, vec![], true),
            (TaskState::Failed, 5, 9, worker(), false),
            (TaskState::Done, 5, 9, worker(), false),
            // The user had its Worker go on after that.
            (TaskState::Failed, 50, 9, worker(), true),
            // Its work was merged since, or something else was changed about it.
            (TaskState::Done, 50, 60, worker(), true),
            (TaskState::Done, 5, 60, worker(), false),
            // Another agent can't make it look as if it ended later.
            (TaskState::Done, 50, 9, vec![(Author::Agent("a".into()), 9), (Author::Agent("b".into()), 60)], true),
            // Nobody wrote it down.
            (TaskState::Failed, 5, 9, vec![], false),
        ] {
            for why in [used_up.clone(), Halt::Restart] {
                let halted = Some(Halted { why: why.clone(), until: None });
                // Its last words can end after the task did.
                let run = Session { halted, began: Some(began), idle: Some(began + 7), ..Session::default() };
                let store = with_task(state, changed, &ended, run);
                let name = format!("{state:?} {began} {changed} {ended:?}");
                let limits = if waits && why != Halt::Restart { 1 } else { 0 };
                assert_eq!(store.used_up().len(), limits, "{name}");
                assert_eq!(store.state("a", None) == State::Waits, waits, "{name}");
                assert_eq!(store.whole_state("a", None) == State::Waits, waits, "{name}");
            }
        }
    }

    /// What the user asked of a Worker afterwards can go another way than the task did.
    #[test]
    fn what_goes_wrong_after_the_end_of_a_task_is_said_too() {
        use crate::tracker::Author;
        let worker = [(Author::Agent("a".into()), 9)];
        for (state, began, ran, says) in [
            (TaskState::Done, 5, Outcome::Failed, Outcome::Succeeded),
            (TaskState::Failed, 5, Outcome::Succeeded, Outcome::Failed),
            (TaskState::Done, 50, Outcome::Failed, Outcome::Failed),
            // It answered what the user asked about the failure.
            (TaskState::Failed, 50, Outcome::Succeeded, Outcome::Failed),
            (TaskState::Done, 50, Outcome::Stopped, Outcome::Stopped),
            (TaskState::Working, 5, Outcome::Failed, Outcome::Failed),
        ] {
            let run = Session { began: Some(began), idle: Some(began + 7), outcome: Some(ran), ..Session::default() };
            // Its work is merged much later.
            let store = with_task(state, 60, &worker, run);
            let name = format!("{state:?} {began} {ran:?}");
            assert_eq!(store.outcome(store.session("a").unwrap()), Some(says), "{name}");
            assert_eq!(store.state("a", None) == State::Failed, says == Outcome::Failed, "{name}");
        }
    }

    #[test]
    fn when_a_used_up_limit_renews_is_learned_from_the_list_of_limits() {
        let stopped = |limit: Option<&str>, renews| {
            let used_up = UsedUp { provider: "one".into(), limit: limit.map(str::to_owned), renews };
            let halted = Some(Halted { why: Halt::UsedUp(used_up), until: None });
            Update::Session(Box::new(Session { id: "a".into(), halted, ..Session::default() }))
        };
        let limit = |name: &str, used_up, renews| Limit { name: name.into(), used_up, renews, ..Limit::default() };
        let of = |provider: &str, limits| Plan { provider: provider.into(), limits, ..Plan::default() };
        let renews = |session: Update, plans: Vec<Plan>| {
            let told = [session, Update::Limits(plans)];
            let [first, second] = [[0, 1], [1, 0]].map(|order| {
                let mut store = Store::default();
                order.into_iter().for_each(|at: usize| store.apply(told[at].clone()));
                store.used_up()[0].used_up.renews
            });
            assert_eq!(first, second, "whichever comes first");
            first
        };
        let both = || vec![limit("Day", true, Some(5)), limit("Week", true, Some(9)), limit("Month", false, Some(99))];
        assert_eq!(renews(stopped(Some("Day"), None), vec![of("one", both())]), Some(5));
        assert_eq!(renews(stopped(Some("Day"), Some(7)), vec![of("one", both())]), Some(7), "the refusal knows better");
        assert_eq!(renews(stopped(None, None), vec![of("one", both())]), Some(9), "all of them have to renew");
        assert_eq!(renews(stopped(Some("Month"), None), vec![of("one", both())]), None, "it has room again");
        assert_eq!(renews(stopped(Some("Day"), None), vec![of("two", both())]), None);
        assert_eq!(renews(stopped(None, None), vec![of("one", vec![limit("Day", true, None)])]), None);
    }

    #[test]
    fn why_nobody_is_known_to_answer_stands_only_where_there_is_no_agent() {
        let mut store = Store::default();
        let of = |id: &str, agent: Option<&str>, parent: Option<&str>| {
            let (agent, parent) = (agent.map(str::to_owned), parent.map(str::to_owned));
            Update::Session(Box::new(Session { id: id.into(), agent, parent, ..Session::default() }))
        };
        let sessions = [of("none", None, None), of("lead", Some("lead"), None), of("thread", None, Some("lead"))];
        sessions.into_iter().chain([of("picked", None, None)]).for_each(|session| store.apply(session));
        for begun in [false, true] {
            let unanswered = Unanswered { why: vec!["No.".into()], begun, except: vec!["picked".into()] };
            store.apply(Update::Unanswered { directory: "/a".into(), unanswered: Some(unanswered) });
            let said = |session: &str, directory: &str, picked| store.unanswered_in(session, directory, picked).len();
            assert_eq!((said("none", "/a", false), said("none", "/b", false)), (1, 0));
            assert_eq!(said("none", "/a", true), 1, "until the message goes out");
            assert_eq!(
                (said("lead", "/a", false), said("thread", "/a", false), said("picked", "/a", false)),
                (0, 0, 0)
            );
            // One that isn't begun.
            assert_eq!((said("new", "/a", false), said("new", "/a", true)), (usize::from(!begun), 0));
        }
        store.apply(Update::Unanswered { directory: "/a".into(), unanswered: None });
        assert!(store.unanswered_in("none", "/a", false).is_empty());
    }

    #[test]
    fn messages_that_load_again_leave_the_queue_alone() {
        let mut store = Store::default();
        let waiting = vec![Waiting { message: crate::UserMessage::default(), when: crate::agents::When::Queued }];
        store.apply(Update::Queue { session: "s".into(), waiting: waiting.clone() });
        store.apply(Update::Context { session: "s".into(), context: Context { used: 5, holds: Some(10) } });
        store.apply(Update::Messages { session: "s".into(), messages: Vec::new(), older: false });
        let talk = store.talk("s").unwrap();
        assert!(talk.loaded);
        assert_eq!((&talk.waiting, talk.context.unwrap().used), (&waiting, 5));
    }

    #[test]
    fn a_deleted_session_that_comes_back_is_not_gone() {
        let mut store = Store::default();
        let session = Session { id: "s".into(), ..Session::default() };
        store.apply(Update::Gone("s".into()));
        assert!(store.is_gone("s"));
        store.apply(Update::Session(Box::new(session)));
        assert!(!store.is_gone("s") && store.session("s").is_some());
    }
}
