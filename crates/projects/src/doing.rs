//! What goes on in each project and channel.

use std::collections::HashMap;

use look::Mark;
use types::{Message, Outcome, Session, State as Doing, StepState};

use crate::ProjectsHost;
use crate::bits::DAY;

/// The folder of the project that `session` belongs to. A thread belongs where its conversation does.
pub fn home_of<'a, H: ProjectsHost>(s: &'a H, session: &str) -> Option<&'a str> {
    let folder = || s.folder(session).map(|directory| s.store().projects.around(directory));
    s.store().home(session).or_else(folder)
}

/// How many sessions of the project in the folder `home` run and don't wait for the person.
pub fn working<H: ProjectsHost>(s: &H, home: &str) -> usize {
    let runs = |id: &&str| state(s, id) == Doing::Works && home_of(s, id) == Some(home);
    s.store().working().filter(runs).count()
}

/// The conversations of the project in the folder `home` with their states, and those of its threads that work or wait,
/// and with the drafts. The most pressing come first, then the latest.
pub fn going_on<'a, H: ProjectsHost>(s: &'a H, home: &str) -> Vec<(&'a str, Doing)> {
    let store = s.store();
    let ours = store.sessions().filter(|info| info.archived.is_none() && home_of(s, &info.id) == Some(home));
    let states = ours.map(|info| (info, state(s, &info.id)));
    let mut found: Vec<_> = states.filter(|(info, state)| info.parent.is_none() || *state <= Doing::Works).collect();
    found.sort_by_key(|(info, _)| (std::cmp::Reverse(info.active()), info.id.clone()));
    let drafts = s.written_in(home).into_iter().map(|id| (id, state(s, id)));
    let mut all: Vec<_> = drafts.chain(found.into_iter().map(|(info, state)| (&*info.id, state))).collect();
    all.sort_by_key(|(_, state)| *state);
    all
}

pub fn state<H: ProjectsHost>(s: &H, session: &str) -> Doing {
    s.state(session)
}

/// What a project shows from outside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub waits: usize,
    pub works: usize,
    pub unsent: usize,
    pub failed: usize,
    pub replies: usize,
    /// Threads that ended since the user looked.
    pub done: usize,
}

impl Sum {
    pub fn news(&self) -> bool {
        self.waits + self.unsent + self.failed + self.replies + self.done > 0
    }

    pub fn add(&mut self, other: Sum) {
        self.waits += other.waits;
        self.works += other.works;
        self.unsent += other.unsent;
        self.failed += other.failed;
        self.replies += other.replies;
        self.done += other.done;
    }

    /// In a few words, the most pressing first.
    pub fn words(&self) -> String {
        let said = [
            (self.waits, if self.waits == 1 { "waits for you" } else { "wait for you" }),
            (self.unsent, "not sent"),
            (self.failed, "failed"),
            (self.works, "working"),
            (self.replies, if self.replies == 1 { "new reply" } else { "new replies" }),
            (self.done, "done"),
        ];
        let said: Vec<String> =
            said.iter().filter(|(count, _)| *count > 0).map(|(count, words)| format!("{count} {words}")).collect();
        if said.is_empty() { "Nothing new".to_owned() } else { said.join(", ") }
    }
}

/// What goes on in every project, by its folder.
pub fn sums<H: ProjectsHost>(s: &H) -> HashMap<String, Sum> {
    let store = s.store();
    let mut sums: HashMap<String, Sum> = HashMap::new();
    for request in store.requests() {
        if let Some(home) = store.home_of_request(request) {
            sums.entry(home.to_owned()).or_default().waits += 1;
        }
    }
    let unheard = store.projects.order().iter().flat_map(|home| s.written_in(home));
    let sessions = store.sessions().filter(|info| info.archived.is_none()).map(|info| &*info.id);
    for id in sessions.chain(unheard) {
        let Some(home) = home_of(s, id) else { continue };
        let asked = store.requests().iter().any(|request| request.session.as_deref() == Some(id));
        let sum = sums.entry(home.to_owned()).or_default();
        match state(s, id) {
            // Its requests are counted above.
            Doing::Waits if asked => {}
            Doing::Waits => sum.waits += 1,
            Doing::Unsent => sum.unsent += 1,
            Doing::Works => sum.works += 1,
            Doing::Failed if fresh(s, id) => sum.failed += 1,
            Doing::NewReply => sum.replies += 1,
            _ if fresh(s, id) => sum.done += 1,
            _ => {}
        }
    }
    sums
}

/// Whether something happened in `session` that the user hasn't seen.
pub fn fresh<H: ProjectsHost>(s: &H, session: &str) -> bool {
    let state = state(s, session);
    match s.store().session(session) {
        Some(info) if info.parent.is_some() => {
            state == Doing::Waits || (state != Doing::Works && info.outcome.is_some() && unread(s, info))
        }
        _ => matches!(state, Doing::Waits | Doing::Unsent | Doing::Failed | Doing::NewReply),
    }
}

/// The harness never marks a thread as read, so this part does.
pub fn unread<H: ProjectsHost>(s: &H, thread: &Session) -> bool {
    let kept = s.projects().kept();
    let read = kept.read.get(&thread.id).copied().unwrap_or(kept.since);
    thread.idle.is_some_and(|idle| idle > read)
}

/// Whether the finished thread or conversation `info` is out of sight: the user put it away, or it has been quiet for a
/// day. It comes back when something happens in it.
pub fn is_away<H: ProjectsHost>(s: &H, info: &Session) -> bool {
    if !rests(s, &info.id) || fresh(s, &info.id) && settled(s, info).is_none() {
        return false;
    }
    settled(s, info).unwrap_or(s.now() - info.active() > DAY)
}

fn settled<H: ProjectsHost>(s: &H, info: &Session) -> Option<bool> {
    let settled = s.projects().kept().settled.get(&info.id)?;
    (settled.at >= info.active()).then_some(settled.away)
}

/// Whether `session` neither works nor waits, so that it can be put away.
pub fn rests<H: ProjectsHost>(s: &H, session: &str) -> bool {
    matches!(state(s, session), Doing::Idle | Doing::Failed | Doing::NewReply)
}

/// The word at the end of a channel's row.
pub fn words<H: ProjectsHost>(s: &H, session: &str) -> (Mark, &'static str) {
    say(s, session, state(s, session))
}

/// The same for a conversation together with its threads.
pub fn whole_words<H: ProjectsHost>(s: &H, root: &str) -> &'static str {
    say(s, root, s.whole_state(root)).1
}

fn say<H: ProjectsHost>(s: &H, session: &str, state: Doing) -> (Mark, &'static str) {
    let thread = s.store().session(session).filter(|info| info.parent.is_some());
    match (state, thread.and_then(|info| info.outcome)) {
        (Doing::Waits, _) => (Mark::Waits, "waits for you"),
        (Doing::Unsent, _) => (Mark::Failed, "not sent"),
        (Doing::Works, _) => (Mark::Works, "works"),
        (Doing::Failed, _) => (Mark::Failed, "failed"),
        (Doing::NewReply, _) => (Mark::Done, "new reply"),
        (Doing::Later, _) => (Mark::Quiet, "goes on later"),
        (Doing::Draft, _) => (Mark::Quiet, "draft"),
        (Doing::Idle, Some(Outcome::Succeeded)) => (Mark::Done, "done"),
        (Doing::Idle, Some(Outcome::Stopped)) => (Mark::Quiet, "stopped"),
        (Doing::Idle, _) => (Mark::Quiet, ""),
    }
}

/// Whether the agent in `session` runs a tool right now. Only known for sessions that were opened.
pub fn runs_tool<H: ProjectsHost>(s: &H, session: &str) -> bool {
    let last = s.store().talk(session).and_then(|talk| talk.messages.last());
    matches!(last, Some(Message::Reply(reply)) if reply.steps().any(|step| step.state == StepState::Running))
}
