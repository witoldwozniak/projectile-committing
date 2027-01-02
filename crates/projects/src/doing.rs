//! What goes on in each project and channel.

use std::collections::{HashMap, HashSet};

use look::Mark;
use types::tracker::TaskState;
use types::{Deleted, Draft, Message, Outcome, Session, State as Doing, StepState};

use crate::bits::DAY;
use crate::denied;
use crate::waits::{self, Waiting};
use crate::{ProjectsHost, asks, tidy};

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

/// The sessions of every project with their states, by the project's folder.
pub type Goings<'a> = HashMap<&'a str, Vec<(&'a Session, Doing)>>;

/// Looks at each session once, for whoever needs more than one project.
pub fn goings<H: ProjectsHost>(s: &H) -> Goings<'_> {
    let mut goings: Goings = HashMap::new();
    for info in s.store().sessions().filter(|info| info.archived.is_none()) {
        if let Some(home) = home_of(s, &info.id) {
            goings.entry(home).or_default().push((info, state(s, &info.id)));
        }
    }
    goings
}

/// The conversations of the project in the folder `home` with their states, and those of its threads that work or wait,
/// and with the drafts. The most pressing come first, then the latest.
pub fn going_on<'a, H: ProjectsHost>(s: &'a H, home: &str) -> Vec<(&'a str, Doing)> {
    pressing(s, home, &goings(s))
}

pub fn pressing<'a, H: ProjectsHost>(s: &'a H, home: &str, goings: &Goings<'a>) -> Vec<(&'a str, Doing)> {
    let ours = goings.get(home).map(Vec::as_slice).unwrap_or_default().iter();
    let mut found: Vec<_> = ours.filter(|(info, state)| info.parent.is_none() || *state <= Doing::Works).collect();
    found.sort_by_key(|(info, _)| (std::cmp::Reverse(info.active()), info.id.clone()));
    let drafts = s.written_in(home).into_iter().map(|id| (id, state(s, id)));
    let mut all: Vec<_> = drafts.chain(found.into_iter().map(|(info, state)| (&*info.id, *state))).collect();
    all.sort_by_key(|(_, state)| *state);
    all
}

pub fn state<H: ProjectsHost>(s: &H, session: &str) -> Doing {
    crate::work::did("state");
    // Its turn is over, so for the store it is done.
    if asks::asking(s).contains(session) || moved(s, session).is_some() { Doing::Waits } else { s.state(session) }
}

/// What the user wrote in a conversation that was deleted, while it stands in the new one `session` and nothing was sent
/// from there. They may have been elsewhere, and never saw where it went.
pub fn moved<H: ProjectsHost>(s: &H, session: &str) -> Option<(Draft, Deleted)> {
    if s.store().session(session).is_some() {
        return None;
    }
    let draft = s.draft(session)?;
    let was_in = draft.was_in.clone()?;
    Some((draft, was_in))
}

/// What a project shows from outside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub waits: usize,
    pub works: usize,
    pub unsent: usize,
    pub failed: usize,
    pub replies: usize,
    /// Threads that were stopped since the user looked. One that is done told its Coordinator so, and is no news.
    pub stopped: usize,
}

impl Sum {
    pub fn news(&self) -> bool {
        self.waits + self.unsent + self.failed + self.replies + self.stopped > 0
    }

    pub fn add(&mut self, other: Sum) {
        self.waits += other.waits;
        self.works += other.works;
        self.unsent += other.unsent;
        self.failed += other.failed;
        self.replies += other.replies;
        self.stopped += other.stopped;
    }

    /// In a few words, the most pressing first.
    pub fn words(&self) -> String {
        let said: Vec<String> = self.parts().into_iter().map(|(_, words)| words).collect();
        if said.is_empty() { "Nothing new".to_owned() } else { said.join(", ") }
    }

    /// The same in its parts, each with the state it tells. Only that decides its color, so one that needs the user doesn't
    /// color what stands beside it.
    pub fn parts(&self) -> Vec<(Mark, String)> {
        let said = [
            (Mark::Waits, self.waits, if self.waits == 1 { "needs you" } else { "need you" }),
            (Mark::Failed, self.unsent, "not sent"),
            (Mark::Failed, self.failed, "failed"),
            (Mark::Works, self.works, "working"),
            (Mark::Quiet, self.replies, if self.replies == 1 { "new reply" } else { "new replies" }),
            (Mark::Quiet, self.stopped, "stopped"),
        ];
        let said = said.iter().filter(|(_, count, _)| *count > 0);
        said.map(|(mark, count, words)| (*mark, format!("{count} {words}"))).collect()
    }
}

/// What goes on in every project, by its folder.
pub fn sums<H: ProjectsHost>(s: &H, goings: &Goings) -> HashMap<String, Sum> {
    let store = s.store();
    let mut sums: HashMap<String, Sum> = HashMap::new();
    let mut asked: HashSet<&str> = HashSet::new();
    // The state of who asks is counted with it.
    asked.extend(store.requests().iter().filter_map(|request| request.session.as_deref()));
    for request in waits::requests(s) {
        if let Some(home) = store.home_of_request(request) {
            sums.entry(home.to_owned()).or_default().waits += 1;
        }
    }
    for waiting in waits::tasks(s) {
        let (record, task) = match &waiting {
            Waiting::Word(record, task) | Waiting::Talk(record, task, _) => (*record, *task),
            Waiting::Proposals(_, tasks) => tasks[0],
            _ => continue,
        };
        asked.extend(task.session.as_deref());
        if let Some(home) = asks::home_of(s, record) {
            sums.entry(home.to_owned()).or_default().waits += 1;
        }
    }
    for (root, _) in denied::groups(s) {
        // The task that stays put for it is counted.
        if !asked.contains(root)
            && let Some(home) = home_of(s, root)
        {
            sums.entry(home.to_owned()).or_default().waits += 1;
        }
    }
    for waiting in waits::duels(s) {
        let Waiting::Duel(record, ..) = waiting else { continue };
        if let Some(home) = asks::home_of(s, record) {
            sums.entry(home.to_owned()).or_default().waits += 1;
        }
    }
    for home in store.projects.order() {
        let unheard = s.written_in(home).into_iter().map(|id| (id, None, state(s, id)));
        let known = goings.get(home.as_str()).map(Vec::as_slice).unwrap_or_default().iter();
        let known = known.map(|(info, state)| (info.id.as_str(), Some(*info), *state));
        let sum = sums.entry(home.clone()).or_default();
        for (id, info, state) in unheard.chain(known) {
            let fresh = is_fresh(s, info, state);
            match state {
                // What it asked is counted above.
                Doing::Waits if asked.contains(id) => {}
                Doing::Waits => sum.waits += 1,
                Doing::Unsent => sum.unsent += 1,
                Doing::Works => sum.works += 1,
                Doing::Failed if fresh => sum.failed += 1,
                Doing::NewReply if fresh => sum.replies += 1,
                _ if info.is_some_and(|info| tidy::has_reply(s, info)) => sum.replies += 1,
                // What its task still asks is counted above.
                _ if fresh && info.is_some_and(|info| tidy::goes_on(s, info).is_none()) => sum.stopped += 1,
                _ => {}
            }
        }
    }
    sums
}

/// Whether something happened in `session` that the user hasn't seen.
pub fn fresh<H: ProjectsHost>(s: &H, session: &str) -> bool {
    is_fresh(s, s.store().session(session), state(s, session))
}

fn is_fresh<H: ProjectsHost>(s: &H, info: Option<&Session>, state: Doing) -> bool {
    match (state, info) {
        (Doing::Waits | Doing::Unsent, _) => true,
        // Whoever put it away has seen how it ended.
        (_, Some(info)) if settled(s, info) == Some(true) => false,
        (Doing::Works, _) => false,
        (Doing::Idle, Some(info)) if tidy::has_reply(s, info) => true,
        // What is done told its Coordinator so, and what rests while its task goes on has nothing to say.
        (Doing::Idle, Some(info)) if tidy::is_done(s, info, state) => false,
        (Doing::Idle, Some(info)) if tidy::goes_on(s, info) == Some(TaskState::Working) => false,
        (_, Some(info)) if info.parent.is_some() => {
            info.outcome.is_some() && unread(s, info) && !tidy::has_left(s, info, state)
        }
        _ => matches!(state, Doing::Failed | Doing::NewReply),
    }
}

/// The harness never marks a thread as read, so this part does.
pub fn unread<H: ProjectsHost>(s: &H, thread: &Session) -> bool {
    let kept = s.projects().kept();
    let read = kept.read.get(&thread.id).copied().unwrap_or(kept.since);
    thread.idle.is_some_and(|idle| idle > read)
}

/// Whether the user put `info` away, and nothing happened in it since.
pub fn was_put_away<H: ProjectsHost>(s: &H, info: &Session) -> bool {
    settled(s, info) == Some(true)
}

/// Whether the finished thread or conversation `info` is out of sight: the user put it away, nothing is left to do in the
/// thread ([`tidy`]), or the conversation has been quiet for a day. It comes back when something happens in it.
pub fn is_away<H: ProjectsHost>(s: &H, info: &Session) -> bool {
    hides(s, info, state(s, &info.id))
}

/// The same for one whose state is known to be `state`.
pub fn hides<H: ProjectsHost>(s: &H, info: &Session, state: Doing) -> bool {
    let by_itself = || match info.parent {
        Some(_) => tidy::has_left(s, info, state),
        None => !is_fresh(s, Some(info), state) && s.now() - info.active() > DAY,
    };
    is_rest(state) && settled(s, info).unwrap_or_else(by_itself)
}

fn settled<H: ProjectsHost>(s: &H, info: &Session) -> Option<bool> {
    let settled = s.projects().kept().settled.get(&info.id)?;
    (settled.at >= info.active()).then_some(settled.away)
}

/// Whether `session` neither works nor waits, so that it can be put away.
pub fn rests<H: ProjectsHost>(s: &H, session: &str) -> bool {
    is_rest(state(s, session))
}

pub fn is_rest(state: Doing) -> bool {
    matches!(state, Doing::Idle | Doing::Failed | Doing::NewReply)
}

/// The word at the end of a channel's row.
pub fn words<H: ProjectsHost>(s: &H, session: &str) -> (Mark, &'static str) {
    say(s, session, state(s, session))
}

/// The same for a conversation together with its threads.
pub fn whole_words<H: ProjectsHost>(s: &H, root: &str) -> &'static str {
    let asks = asks::asking(s).iter().any(|session| s.store().family.descends(session, root));
    say(s, root, if asks { Doing::Waits } else { s.whole_state(root) }).1
}

fn say<H: ProjectsHost>(s: &H, session: &str, state: Doing) -> (Mark, &'static str) {
    let info = s.store().session(session);
    let thread = info.filter(|info| info.parent.is_some());
    let goes_on = thread.filter(|_| state == Doing::Idle).and_then(|info| tidy::goes_on(s, info));
    match (state, thread.and_then(|info| s.store().outcome(info))) {
        (Doing::Waits, _) if moved(s, session).is_some() => (Mark::Waits, "not sent"),
        (Doing::Waits, _) => (Mark::Waits, "needs you"),
        (Doing::Unsent, _) => (Mark::Failed, "not sent"),
        (Doing::Works, _) if info.is_some_and(|info| info.no_network) => (Mark::Quiet, "waiting for the network"),
        (Doing::Works, _) => (Mark::Works, "working"),
        (Doing::Failed, _) => (Mark::Failed, "failed"),
        (Doing::NewReply, _) => (Mark::Quiet, "new reply"),
        (Doing::Later, _) => (Mark::Quiet, "continues later"),
        (Doing::Draft, _) => (Mark::Quiet, "draft"),
        (Doing::Idle, _) if goes_on == Some(TaskState::NeedsUser) => (Mark::Waits, "needs you"),
        // Its agent waits for something that runs, or is told to go on in a moment.
        (Doing::Idle, _) if goes_on == Some(TaskState::Working) => (Mark::Works, "working"),
        (Doing::Idle, _) if thread.is_some_and(|info| tidy::has_reply(s, info)) => (Mark::Quiet, "new reply"),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// On a project's card only the part that needs the user or failed has a color, and each part says what it is.
    #[test]
    fn each_part_of_a_sum_has_the_color_of_its_own_state() {
        let sum = Sum { waits: 2, works: 2, unsent: 1, failed: 1, replies: 1, stopped: 1 };
        let parts = sum.parts();
        let marks: Vec<Mark> = parts.iter().map(|(mark, _)| *mark).collect();
        assert_eq!(marks, [Mark::Waits, Mark::Failed, Mark::Failed, Mark::Works, Mark::Quiet, Mark::Quiet]);
        let look = look::Look::dark();
        let colored = parts.iter().filter(|(mark, _)| look.state(*mark) != look.muted).map(|(_, words)| &**words);
        assert_eq!(colored.collect::<Vec<_>>(), ["2 need you", "1 not sent", "1 failed"]);
        // The line as a whole is these parts, so a span of one never colors another.
        let said: Vec<&str> = parts.iter().map(|(_, words)| &**words).collect();
        assert_eq!(sum.words(), said.join(", "));
        assert_eq!(sum.words(), "2 need you, 1 not sent, 1 failed, 2 working, 1 new reply, 1 stopped");
        assert_eq!(Sum::default().parts(), []);
    }

    /// In the list of threads and on a card of Home. No state is told by its color alone: each has words that no other
    /// has, and only those that ask for the user have a color.
    #[test]
    fn each_state_has_words_of_its_own() {
        let look = look::Look::dark();
        let mut stage = crate::scenes::start(look);
        let thread = "ses_player_guide";
        let known = stage.store.session(thread).expect("the recording has it").clone();
        let states =
            [Doing::Waits, Doing::Unsent, Doing::Works, Doing::Failed, Doing::NewReply, Doing::Later, Doing::Draft];
        let mut said: Vec<(Mark, &str)> = states.iter().map(|state| say(&stage, thread, *state)).collect();
        for outcome in [Outcome::Succeeded, Outcome::Stopped] {
            let ended = Session { outcome: Some(outcome), ..known.clone() };
            stage.hear(types::Update::Session(Box::new(ended)));
            said.push(say(&stage, thread, Doing::Idle));
        }
        let words: HashSet<&str> = said.iter().map(|(_, words)| *words).collect();
        assert!(words.len() == said.len() && !words.contains(""), "{said:?}");
        let colored = said.iter().filter(|(mark, _)| look.state(*mark) != look.muted).map(|(_, words)| *words);
        assert_eq!(colored.collect::<Vec<_>>(), ["needs you", "not sent", "failed"]);
        let signed = said.iter().filter(|(mark, _)| mark.sign().is_some()).map(|(_, words)| *words);
        assert_eq!(signed.collect::<Vec<_>>(), ["done"]);
    }
}
