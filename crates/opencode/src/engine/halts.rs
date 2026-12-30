//! Sessions that stand still in the middle of their work: a limit that is used up, a run that was cut off, and those that
//! go on later.

use types::{Halt, Halted, ModelChoice};

use super::*;
use crate::calls::{GoOn, Why};
use crate::halts::{Details, Later, Note, no_network, used_up};

/// How often in a row a session goes on by itself after a restart, as OpenCode's own server does it.
const RESTARTS: u32 = 10;
/// Only what was cut off so recently goes on by itself: nobody expects work of long ago to begin again.
const RECENT: Time = 24 * 60 * 60 * 1000;
/// No limit lasts longer, so an older failure stops nobody any more.
const LIMITS_LAST: Time = 31 * RECENT;
/// How long the adapter sleeps at most until it looks whether a session is due. A computer that was asleep notices then.
const LOOK: Duration = Duration::from_secs(60);

/// When going on later doesn't get through, it is tried again as often as [`LOOK`] for so long, then so often, and after so
/// long the work waits for the person.
const OFTEN: Time = 60 * 60 * 1000;
const SELDOM: Duration = Duration::from_secs(10 * 60);
const AT_MOST: Time = 24 * 60 * 60 * 1000;

/// What is known about sessions that stand still.
#[derive(Default)]
pub(crate) struct Halts {
    /// Whether what was cut off goes on by itself. `None` until the window said so: then it waits.
    pub go_on: Option<bool>,
    pub details: HashMap<String, Details>,
    /// The number of the look that brought the details of each session.
    looks: HashMap<String, u64>,
    /// What was to go on later until the person stopped it, by the id of its message.
    stopped: HashSet<String>,
    /// When the person stopped sessions whose details weren't known yet.
    stopped_blind: HashMap<String, Time>,
    /// The limits that stopped a session, or that OpenCode tries again and again.
    used_up: HashMap<String, types::UsedUp>,
    /// Sessions whose model can't be reached. The plugin for tasks holds their runs back until it can (team/config/tasks/network.ts).
    pub no_network: HashSet<String>,
    /// Through whom each session reached its model the last time. The session itself names nobody when that is the one of
    /// the settings.
    providers: HashMap<String, String>,
    /// Runs that began and never ended, though the server doesn't work on them. It may be about to go on by itself, so
    /// they are looked at once more after a while.
    suspects: HashMap<String, Time>,
    pub suspected: Option<Instant>,
    cut_off: HashSet<String>,
    /// Sessions that should have gone to work on a message when the server ended, with that message.
    pub unread: HashMap<String, String>,
    /// Messages that left an inbox since the connection was made, until the answer about those comes, which can be older.
    out: Option<HashSet<String>>,
    /// What was read since the connection was made.
    read: HashSet<List>,
    looked: bool,
    /// Sessions that the server goes on with by itself after a restart.
    resumed: HashSet<String>,
    /// The messages on their way that tell sessions to go on, by session.
    going: HashMap<String, Vec<Going>>,
    /// When the person last stopped each session here.
    marks: HashMap<String, Time>,
    /// When each session was last told to go on.
    told: HashMap<String, Instant>,
    /// How often in a row that didn't get through.
    failed: HashMap<String, u32>,
    /// Rings when it's time to look at those that go on later.
    clock: Option<Receiver<()>>,
}

/// A message on its way that tells a session to go on.
struct Going {
    id: String,
    after_restart: bool,
}

/// The message that tells a session to go on whose run began at `busy`. Every window makes the same one, so it arrives
/// once. Ids of messages begin with their time (`message_id` in OpenCode's client).
fn after_restart(session: &str, busy: Time) -> String {
    let letters: Vec<char> = session.chars().filter(char::is_ascii_alphanumeric).collect();
    let end: String = letters[letters.len().saturating_sub(14)..].iter().collect();
    format!("msg_{:012x}{end}", (busy as u64).wrapping_mul(0x1000) & 0xffff_ffff_ffff)
}

impl Halts {
    /// The moment of a stop here, which is later than any that is known.
    pub fn mark(&mut self, session: &str) -> Time {
        let known = self.stops(session).unwrap_or_default().into_iter().max().unwrap_or(0);
        let at = now().max(known + 1);
        self.marks.insert(session.to_owned(), at);
        at
    }

    /// The last stops of `session` that this window knows, its own and what the session says. `None`: it knows nothing of the
    /// session.
    fn stops(&self, session: &str) -> Option<Vec<Time>> {
        let details = self.details.get(session)?;
        let said = details.note.as_ref().and_then(|note| note.stopped);
        Some(said.into_iter().chain(self.marks.get(session).copied()).collect())
    }

    /// The messages on their way that tell `session` to go on.
    pub fn going(&self, session: &str) -> Vec<String> {
        self.going.get(session).into_iter().flatten().map(|going| going.id.clone()).collect()
    }
}

impl Opencode {
    /// Why `info` stands still.
    pub(super) fn halted(&self, info: &SessionInfo) -> Option<Halted> {
        let id: &str = &info.id;
        let note = self.note(info);
        let until = note.and_then(|note| note.later.as_ref()).map(|later| later.at);
        if let Some(limit) = self.halts.used_up.get(id).or(note.and_then(|note| note.limit.as_ref())) {
            return Some(Halted { why: Halt::UsedUp(limit.clone()), until });
        }
        let cut_off = self.halts.cut_off.contains(id)
            || self.halts.unread.contains_key(id)
            || note.is_some_and(|note| note.restart);
        (cut_off && !self.runs.on(id)).then_some(Halted { why: Halt::Restart, until })
    }

    /// What was kept in `info`, unless a run has begun since.
    fn note(&self, info: &SessionInfo) -> Option<&Note> {
        let note = self.halts.details.get(&*info.id)?.note.as_ref()?;
        info.busy.get().is_none_or(|busy| busy <= note.made).then_some(note)
    }

    /// The moment to write into a note about `info`: later than its last run, also when the server's clock is ahead.
    fn moment(info: &SessionInfo) -> Time {
        now().max(info.busy.get().unwrap_or(0) + 1)
    }

    /// `look` is the number of the look that brought `details`. Several are on their way at once, and an older one that
    /// arrives late is dropped.
    pub(super) fn learn_details(&mut self, session: &str, mut details: Details, look: u64) {
        let last = self.halts.looks.entry(session.to_owned()).or_default();
        if look < *last {
            return;
        }
        *last = look;
        if let Some(note) = &mut details.note
            && let Some(later) = &note.later
        {
            // It was read before the person's word reached the server.
            let forgotten = later.id.clone();
            let known = self.halts.stopped.contains(&forgotten);
            let blind = self.halts.stopped_blind.remove(session).is_some_and(|at| note.made <= at);
            if known || blind {
                self.halts.stopped.insert(forgotten.clone());
                note.later = None;
            }
            if blind {
                self.call(None, What::Forget { session: session.to_owned(), id: forgotten });
            }
        }
        if details.permissions.is_some() {
            self.guards.unheard.remove(session);
        }
        if self.halts.details.get(session) != Some(&details) {
            let under = details.under.clone();
            self.halts.details.insert(session.to_owned(), details);
            self.find_place(session);
            self.tell_session(session);
            // It may be an old one that is on no list.
            if let Some(under) = under.filter(|under| self.sessions.get(under).is_none() && self.link.is_some()) {
                self.refresh(&under);
            }
            self.sort_out(None);
        }
    }

    // Limits

    /// `error` ended a run of `session`, or OpenCode tries again after it.
    pub(super) fn failed_with(&mut self, session: &str, error: Option<&StepError>, at: Time) {
        let model = self.sessions.get(session).and_then(|info| info.model.as_deref());
        let provider = self.halts.providers.get(session).or(model.map(|model| &model.provider));
        let provider = provider.cloned().unwrap_or_default();
        let limit = error.and_then(|error| used_up(error, &provider, at));
        let changed = self.halts.used_up.get(session) != limit.as_ref();
        match limit {
            Some(limit) => self.halts.used_up.insert(session.to_owned(), limit),
            None => self.halts.used_up.remove(session),
        };
        if changed {
            self.tell_session(session);
        }
    }

    /// The server was asked why the last run of `session` failed.
    pub(super) fn learn_failure(&mut self, session: &str, provider: String, failure: Option<(StepError, Time)>) {
        let still = |info: &SessionInfo| info.outcome == theirs::SessionOutcome::Failed;
        if self.sessions.get(session).is_some_and(still)
            && !self.runs.on(session)
            && let Some((error, at)) = failure
        {
            self.halts.providers.insert(session.to_owned(), provider);
            self.failed_with(session, Some(&error), at);
        }
    }

    // Restarts

    /// Everything is read again: a server that comes back may have left runs in the middle.
    pub(super) fn look_for_cut_off(&mut self) {
        self.halts.read.clear();
        self.halts.looked = false;
        self.halts.suspects.clear();
        self.halts.suspected = None;
        self.halts.cut_off.clear();
        self.halts.unread.clear();
        self.halts.out = Some(HashSet::new());
        self.halts.no_network.clear();
        self.call(None, What::AllDetails { asked: self.sessions.now() });
    }

    /// The server's newest sessions, asked for when [`Sessions::now`] was `asked`.
    pub(super) fn learn_all(&mut self, rows: &[Value], asked: u64, look: u64) {
        let mut news = Vec::new();
        for row in rows {
            let info = theirs::parse_session(row);
            let id = info.id.to_string();
            if permissions::looks_inherited(row).is_some() {
                self.guards.unheard.insert(id.clone());
            }
            self.learn_details(&id, Details::of(row), look);
            let recent = info.idle.get().is_some_and(|idle| idle > now() - LIMITS_LAST);
            if info.outcome == theirs::SessionOutcome::Failed && recent && !self.halts.used_up.contains_key(&id) {
                self.call(None, What::Failure { session: id.clone() });
            }
            if self.sessions.is_news(&id, asked) { news.push(info) } else { self.tell_session(&id) }
        }
        self.take_infos(news);
        self.look(List::Conversations);
        self.guard_all(None);
    }

    /// `list` arrived.
    pub(super) fn look(&mut self, list: List) {
        self.halts.read.insert(list);
        let both = [List::Conversations, List::Running].iter().all(|list| self.halts.read.contains(list));
        if both && !self.halts.looked {
            self.halts.looked = true;
            let left = self.sessions.iter().filter_map(|info| Some((info.id.to_string(), self.left_at(info)?)));
            self.halts.suspects = left.collect();
            self.halts.suspected = (!self.halts.suspects.is_empty()).then(Instant::now);
            self.ask_whether_resumed();
            self.look_for_unread();
        } else if list == List::Running && self.halts.suspected.is_some_and(|since| since.elapsed() >= ASK_AGAIN) {
            self.halts.suspected = None;
            for (session, busy) in std::mem::take(&mut self.halts.suspects) {
                let still = self.sessions.get(&session).and_then(|info| self.left_at(info));
                if still == Some(busy) {
                    self.halts.cut_off.insert(session.clone());
                    self.tell_session(&session);
                }
            }
            self.go_on_with_cut_off();
        }
    }

    /// A session in which something happened after its last run can have a message that it should have gone to work on.
    fn look_for_unread(&mut self) {
        let since = now() - RECENT;
        let sessions: Vec<String> = self
            .sessions
            .iter()
            .filter(|info| self.rests(info) && info.updated > since.max(info.idle.get().unwrap_or(0)))
            .map(|info| info.id.to_string())
            .collect();
        if self.computer.is_some() && !sessions.is_empty() {
            self.call(None, What::Unread { sessions, since });
        }
    }

    /// Whether nobody works in `info`, and its last run came to its end.
    fn rests(&self, info: &SessionInfo) -> bool {
        !self.runs.on(&info.id) && !info.is_archived() && self.left_at(info).is_none()
    }

    pub(super) fn learn_unread(&mut self, left: Vec<(String, String)>) {
        let out = self.halts.out.take().unwrap_or_default();
        for (session, message) in left {
            if !out.contains(&message) && self.sessions.get(&session).is_some_and(|info| self.rests(info)) {
                self.halts.unread.insert(session.clone(), message);
                self.tell_session(&session);
            }
        }
        self.go_on_with_cut_off();
    }

    /// `message` isn't in the inbox of `session` any more, or was put there again.
    pub(super) fn is_out(&mut self, session: &str, message: &str) {
        self.halts.out.iter_mut().for_each(|out| _ = out.insert(message.to_owned()));
        if self.halts.unread.get(session).is_some_and(|unread| unread == message) {
            self.halts.unread.remove(session);
            self.tell_session(session);
        }
    }

    /// When the run of `info` began that never ended, though the server doesn't work on it.
    pub(super) fn left_at(&self, info: &SessionInfo) -> Option<Time> {
        let busy = info.busy.get().filter(|_| !self.runs.on(&info.id) && !info.is_archived())?;
        info.idle.get().is_none_or(|idle| idle < busy).then_some(busy)
    }

    /// The person decided what happens to sessions that were cut off.
    pub(super) fn go_on_after_restart(&mut self, go_on: bool) {
        self.halts.go_on = Some(go_on);
        if !go_on {
            // Also those that wait for a model.
            let restarted = |(session, all): (&String, &Vec<Going>)| {
                let ids: Vec<String> = all.iter().filter(|one| one.after_restart).map(|one| one.id.clone()).collect();
                (!ids.is_empty()).then(|| (session.clone(), ids))
            };
            for (session, going) in self.halts.going.iter().filter_map(restarted).collect::<Vec<_>>() {
                self.call(None, What::Stop { session, on_way: Vec::new(), going, mark: None });
            }
        }
        if self.link.is_some() && !self.offline {
            self.go_on_with_cut_off();
            self.ask_whether_resumed();
        }
    }

    fn go_on_with_cut_off(&mut self) {
        if self.halts.go_on != Some(true) {
            return;
        }
        let waits = |info: &&SessionInfo| {
            if info.is_archived() || self.note(info).is_some_and(|note| note.stopped.is_some()) {
                return false;
            }
            let halted = self.halted(info);
            halted.is_some_and(|halted| halted.why == Halt::Restart && halted.until.is_none())
        };
        let recent = |info: &&SessionInfo| info.updated.max(info.busy.get().unwrap_or(0)) > now() - RECENT;
        let ids: Vec<String> =
            self.sessions.iter().filter(waits).filter(recent).map(|info| info.id.to_string()).collect();
        for session in ids {
            let info = self.sessions.get(&session).expect("just found");
            let before = self.halts.details.get(&session).and_then(|details| details.note.as_ref());
            // A run that ended since the last time starts the count anew.
            let before = before.filter(|note| info.idle.get().is_none_or(|idle| idle < note.made));
            let restarts = before.map_or(0, |note| note.restarts) + 1;
            if restarts > RESTARTS {
                let why = format!("{} was cut off {RESTARTS} times in a row, so it needs you.", info.title);
                self.news.push(Update::Problem(why));
                continue;
            }
            let note = Note { made: Self::moment(info), restart: true, restarts, ..Note::default() };
            let id = after_restart(&session, info.busy.get().unwrap_or(0));
            let waiting = self.halts.unread.get(&session).cloned();
            self.tell_to_go_on(
                None,
                GoOn { session, stop: false, id, model: None, waiting, why: Why::Restart(note.into()), failed: 0 },
            );
        }
    }

    /// A server that OpenCode's own app started goes on by itself, whatever the person chose.
    fn ask_whether_resumed(&mut self) {
        if self.halts.go_on == Some(false) {
            let running: Vec<String> = self.runs.iter().map(str::to_owned).collect();
            running.into_iter().for_each(|session| self.call(None, What::Resumed { session }));
        }
    }

    pub(super) fn resumed(&mut self, session: &str) {
        let Some(info) = self.sessions.get(session) else { return };
        if self.halts.go_on == Some(false) && self.runs.on(session) {
            let note = Note { made: Self::moment(info), restart: true, ..Note::default() };
            self.call(None, What::Keep { session: session.to_owned(), note: Some(note), stop: true });
        }
    }

    pub(super) fn halts_event(&mut self, session: &str, ty: &str, data: &Value) {
        let waits =
            ty == "session.retry.scheduled" && StepError::parse(&data["error"]).is_some_and(|error| no_network(&error));
        // The model answers again, or fails in another way, or the run is over.
        let is_over = ["text.", "reasoning.", "tool.", "step.", "execution.", "retry."]
            .iter()
            .any(|kind| ty.strip_prefix("session.").is_some_and(|ty| ty.starts_with(kind)));
        let changed = if waits {
            self.halts.no_network.insert(session.to_owned())
        } else {
            is_over && self.halts.no_network.remove(session)
        };
        if changed {
            self.tell_session(session);
        }
        match ty {
            "session.synthetic" if calls::is_restart(data) => {
                self.halts.resumed.insert(session.to_owned());
            }
            "session.execution.started" => {
                self.halts.cut_off.remove(session);
                self.halts.unread.remove(session);
                self.halts.suspects.remove(session);
                self.halts.told.remove(session);
                self.halts.failed.remove(session);
                self.failed_with(session, None, 0);
                self.tell_session(session);
                if self.halts.resumed.remove(session) {
                    self.resumed(session);
                }
                self.refresh(session);
            }
            "session.execution.failed" | "session.retry.scheduled" => {
                self.failed_with(session, StepError::parse(&data["error"]).as_ref(), now());
            }
            "session.step.started" => {
                // By now its first message is there, which names who made it.
                if self.guards.unheard.contains(session) && !self.guards.flying.contains(session) {
                    self.look_at_rules(session.to_owned(), Begun::Unheard);
                    self.guards.last.insert(session.to_owned());
                }
                let provider = data["model"]["providerID"].as_str().unwrap_or_default();
                self.halts.providers.insert(session.to_owned(), provider.to_owned());
            }
            "session.step.ended" => self.failed_with(session, None, 0),
            "session.permissions" | "session.metadata.updated" => {
                self.call(None, What::Details { session: session.to_owned() });
            }
            _ => {}
        }
    }

    // Going on

    pub(super) fn go_on(&mut self, ticket: Ticket, session: String, model: Option<ModelChoice>, at: Option<Time>) {
        let no = |why: &str| Refusal::Failed(why.to_owned());
        let Some(info) = self.sessions.get(&session) else {
            return self.refuse(ticket, no("The app doesn't have this conversation."));
        };
        let halted = self.halted(info);
        if halted.is_none() && self.runs.on(&session) {
            return self.refuse(ticket, no("The agent works already."));
        }
        let Some(at) = at.filter(|at| *at > now()) else {
            let queued = self.talks.get(&session).and_then(|talk| talk.queue(&self.runs).into_iter().next());
            // After a stop the queue is what waits. Work in the middle comes before it.
            let waiting = queued.filter(|_| halted.is_none()).map(|waiting| waiting.message.id);
            let unread = self.halts.unread.get(&session).cloned();
            let waiting = unread.or(waiting);
            let model = model.as_ref().map(translate::their_model);
            let over = self.halts.stops(&session);
            let go_on = GoOn {
                stop: self.runs.on(&session),
                session,
                id: client::message_id(),
                model,
                waiting,
                why: Why::Asked { over },
                failed: 0,
            };
            return self.tell_to_go_on(Some(ticket), go_on);
        };
        let Some(Halted { why, .. }) = halted else {
            return self.refuse(ticket, no("Only work that was cut off or that used up a limit can go on later."));
        };
        self.halts.stopped_blind.remove(&session);
        let later = Some(Later { at, id: client::message_id(), model, tried: None });
        let (restart, limit) = match why {
            Halt::Restart => (true, None),
            Halt::UsedUp(limit) => (false, Some(limit)),
        };
        let note = Note { made: Self::moment(info), restart, limit, later, ..Note::default() };
        let stop = self.runs.on(&session);
        self.call(Some(ticket), What::Keep { session, note: Some(note), stop });
    }

    fn tell_to_go_on(&mut self, ticket: Option<Ticket>, go_on: GoOn) {
        let failed = self.halts.failed.get(&go_on.session).copied().unwrap_or(0);
        let go_on = GoOn { failed, ..go_on };
        self.halts.told.insert(go_on.session.clone(), Instant::now());
        self.halts
            .going
            .entry(go_on.session.clone())
            .or_default()
            .push(Going { id: go_on.id.clone(), after_restart: matches!(go_on.why, Why::Restart(_)) });
        self.call(ticket, What::GoOn(Box::new(go_on)));
    }

    pub(super) fn went_on(&mut self, session: &str, id: &str, failed: Option<String>, asked_for: bool) {
        if let Some(going) = self.halts.going.get_mut(session) {
            going.retain(|known| known.id != id);
        }
        let Some(why) = failed.filter(|_| !asked_for) else { return };
        let times = self.halts.failed.entry(session.to_owned()).or_default();
        *times += 1;
        // What was to go on later is told again when the clock rings the next time. That isn't said each time: the
        // conversation says it once it goes on.
        let is_first = *times == 1;
        let info = self.sessions.get(session);
        let title = info.map(|info| info.title.to_string()).unwrap_or_default();
        let later = info.and_then(|info| self.note(info)).and_then(|note| note.later.as_ref());
        if later.and_then(|later| later.tried).is_some_and(|tried| now() - tried >= AT_MOST) {
            self.give_up(session);
            let why = format!("{title} couldn't go on for a whole day, so it needs you now. The last reason: {why}");
            self.news.push(Update::Problem(why));
        } else if is_first {
            let again = " It is tried again, every minute at first, and for a day at most.";
            let again = if later.is_some() { again } else { "" };
            self.news.push(Update::Problem(format!("{title} couldn't go on: {why}{again}")));
        }
    }

    /// The person stopped `session`, so it doesn't go on by itself either. The server hears of that with the stop.
    pub(super) fn forget_later(&mut self, session: &str) {
        if self.halts.details.contains_key(session) {
            self.drop_later(session);
        } else {
            self.halts.stopped_blind.insert(session.to_owned(), now());
        }
    }

    fn give_up(&mut self, session: &str) {
        if let Some(id) = self.drop_later(session) {
            self.call(None, What::Forget { session: session.to_owned(), id });
        }
    }

    /// At once: its time can come while the server is being told. Returns the message that isn't sent any more.
    fn drop_later(&mut self, session: &str) -> Option<String> {
        let later = self.halts.details.get_mut(session)?.note.as_mut()?.later.take()?;
        self.halts.stopped.insert(later.id.clone());
        self.tell_session(session);
        Some(later.id)
    }

    /// Tells every session to go on whose time has come, and sets the clock for the next one.
    pub(super) fn look_at_clock(&mut self) {
        if self.halts.clock.as_ref().is_some_and(|clock| clock.try_recv().is_ok()) {
            self.halts.clock = None;
        }
        if self.offline || self.halts.clock.is_some() {
            return;
        }
        // Nobody waits for one that is archived. When it comes back, its time may have come.
        let later = |info: &SessionInfo| {
            let note = self.note(info).filter(|_| !info.is_archived())?;
            Some((info.id.to_string(), note.later.clone()?))
        };
        let all: Vec<(String, Later)> = self.sessions.iter().filter_map(later).collect();
        let Some(next) = all.iter().map(|(_, later)| later.at).min() else { return };
        for (session, mut later) in all.into_iter().filter(|(_, later)| later.at <= now()) {
            let tried = *later.tried.get_or_insert_with(now);
            let pause = if now() - tried < OFTEN { LOOK } else { SELDOM };
            if self.halts.told.get(&session).is_some_and(|told| told.elapsed() < pause) {
                continue;
            }
            // The note stays until the run begins, so nothing is lost when this doesn't get through.
            let note = self.halts.details.get_mut(&session).and_then(|details| details.note.as_mut());
            note.expect("it was just read").later = Some(later.clone());
            let model = later.model.as_ref().map(translate::their_model);
            self.tell_to_go_on(
                None,
                GoOn { session, stop: false, id: later.id, model, waiting: None, why: Why::Later { tried }, failed: 0 },
            );
        }
        let wait = Duration::from_millis(u64::try_from(next - now()).unwrap_or(0).max(1));
        let wait = if next <= now() { LOOK } else { wait.min(LOOK) };
        let (ring, clock) = channel();
        self.halts.clock = Some(clock);
        let waker = self.link().waker.clone();
        let rung = Box::pin(async move {
            // Nobody listens any more once the window is closed.
            if ring.send(()).is_ok() {
                waker();
            }
        });
        spawn_boxed_after("go-on-later", wait, rung).expect("no timer thread");
    }
}

#[cfg(any(test, feature = "testing"))]
impl Opencode {
    /// Whatever looked cut off has done so since `long_ago`.
    pub(crate) fn halts_grow_old(&mut self, long_ago: Instant) {
        self.halts.suspected = self.halts.suspected.map(|_| long_ago);
    }
}

#[cfg(test)]
impl Halts {
    pub fn forget_clock(&mut self) {
        self.clock = None;
    }

    /// Whatever was told to go on was told `minutes` ago.
    pub fn told_ago(&mut self, minutes: u64) {
        let then = Instant::now().checked_sub(Duration::from_secs(60 * minutes)).expect("a computer that ran so long");
        self.told.values_mut().for_each(|told| *told = then);
        self.clock = None;
    }
}
