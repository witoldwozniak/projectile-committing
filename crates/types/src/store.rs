use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{Catalog, Family, Message, Outcome, Part, Projects, Request, Session, Update, tracker};

/// Everything the harness and the tracker said, as it is now. The window draws from this and nothing else.
#[derive(Clone, Debug, Default)]
pub struct Store {
    /// Why nothing arrives from the harness right now.
    pub offline: Option<String>,
    /// What may be out of date or missing.
    pub trouble: Vec<String>,
    pub projects: Projects,
    pub family: Family,
    sessions: HashMap<String, Session>,
    gone: HashSet<String>,
    works: HashSet<String>,
    threads: HashMap<String, ThreadsNote>,
    talks: HashMap<String, Talk>,
    requests: Vec<Request>,
    /// Requests whose answer is on its way.
    answering: HashSet<String>,
    pub waits: Waits,
    /// By folder.
    catalogs: HashMap<String, Result<Catalog, String>>,
    pub records: tracker::Records,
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
}

impl Store {
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Connected => self.offline = None,
            Update::Offline(why) => self.offline = Some(why),
            Update::Trouble(trouble) => self.trouble = trouble,
            Update::Projects(projects) => self.projects.listed(projects),
            Update::Session(session) => {
                self.family.learn(&session.id, session.parent.as_deref());
                self.gone.remove(&session.id);
                self.sessions.insert(session.id.clone(), *session);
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
                self.talks.insert(session, Talk { messages, loaded: true, older, problem: None });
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
            Update::Asked(request) => {
                if self.request(&request.id).is_none() {
                    self.requests.push(request);
                }
            }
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
            Update::AllSessions
            | Update::Problem(_)
            | Update::Done(_)
            | Update::Refused { .. }
            | Update::Forked { .. }
            | Update::Sent { .. }
            | Update::NotSent { .. }
            | Update::Found { .. }
            | Update::Listed { .. }
            | Update::File { .. }
            | Update::Changes { .. }
            | Update::FileChanged { .. }
            | Update::Display { .. }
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

    /// Those of the project in the folder `home`, the latest first.
    pub fn conversations(&self, home: &str) -> Vec<&Session> {
        self.all_conversations().into_iter().filter(|session| self.projects.home(session) == home).collect()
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
    /// session that the harness doesn't have yet: [`Projects::around`] its folder says it then.
    pub fn home(&self, session: &str) -> Option<&str> {
        let found = self.session(self.root(session)).or_else(|| self.session(session));
        found.map(|session| self.projects.home(session))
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

    /// What can be picked in `directory`. `None` until it arrived.
    pub fn catalog(&self, directory: &str) -> Option<&Result<Catalog, String>> {
        self.catalogs.get(directory)
    }

    // What goes on

    /// What `session` itself is up to, whatever its threads do. `draft` is what the text box keeps for it.
    pub fn state(&self, session: &str, draft: Option<&Draft>) -> State {
        if self.requests.iter().any(|request| request.session.as_deref() == Some(session)) {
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
        if self.requests.iter().any(|request| request.session.as_deref().is_some_and(ours)) {
            State::Waits
        } else if draft.is_some_and(|draft| draft.unsent) {
            State::Unsent
        } else if self.working().any(ours) {
            State::Works
        } else {
            self.rest(root, draft)
        }
    }

    /// The state of a session that neither works nor waits.
    fn rest(&self, session: &str, draft: Option<&Draft>) -> State {
        match self.session(session) {
            // A thread is never marked as read: it reports to its coordinator, which has the reply for the person.
            Some(session) if session.parent.is_some() => match session.outcome {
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
    fn a_deleted_session_that_comes_back_is_not_gone() {
        let mut store = Store::default();
        let session = Session { id: "s".into(), ..Session::default() };
        store.apply(Update::Gone("s".into()));
        assert!(store.is_gone("s"));
        store.apply(Update::Session(Box::new(session)));
        assert!(!store.is_gone("s") && store.session("s").is_some());
    }
}
