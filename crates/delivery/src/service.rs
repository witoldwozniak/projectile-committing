//! Everything that this program decides. It hears what the tracker, the harness, the desktop and the windows say, and
//! asks them for something. It waits for nothing and starts no threads, so a test can play all of them and the clock.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use serde::Serialize;
use types::tracker::{
    Content, Event, Happened, LeadsTo, MessageRef, Record, Records, Reminder, RuleState, Update as Written,
};
use types::{
    Agents, BankedReset, Command, Halt, Message, Outcome, Refusal, Session, Settings, Sound, Store, Ticket, Time,
    Update, UsedUp, Versions, Waits,
};

use crate::awake::Awake;
use crate::desktop::{self, Desktop};
use crate::files;
use crate::letters::{self, Quote, To, shorten};
use crate::memory::{Known, Memory};
use crate::notices::{self, Kind, Looking, Notice, Opens, Way};
use crate::policy;
use crate::sounds::{self, Speaker};
use crate::tracker::{self, Tracker};
use crate::windows::{self, Said, Told, Who, Windows};

/// What this program acts on.
pub struct Outside {
    pub agents: Box<dyn Agents>,
    pub tracker: Box<dyn Tracker>,
    pub desktop: Box<dyn Desktop>,
    pub windows: Box<dyn Windows>,
    pub speaker: Box<dyn Speaker>,
    pub awake: Box<dyn Awake>,
}

/// What it hears.
#[derive(Debug)]
pub enum Heard {
    /// [`Agents::poll`] has something.
    Agents,
    Tracker(tracker::News),
    Settings(Result<Settings, String>),
    Desktop(desktop::News),
    Windows(windows::News),
    /// What is wrong with one of the parts, by its name. `None` when it is well again.
    Problem(&'static str, Option<String>),
}

/// The part of [`Heard::Problem`] whose problem the user is told of also when no window is open: without the tracker,
/// nothing that is done with a message is kept.
pub const TRACKER: &str = "keeper";

/// How far a letter is. One that isn't here hasn't been started.
enum Letter {
    /// Its message is looked up.
    Looks,
    Sent {
        ticket: Ticket,
        at: Time,
    },
    /// It didn't get through.
    Waits {
        until: Time,
    },
}

/// Why the messages of a session are read.
#[derive(Clone, PartialEq, Eq)]
enum Why {
    /// To say what the letter of this record is about.
    Letter(Key),
    /// To say how the run that ended at this time went.
    Run(Time),
}

struct Look {
    asked: Time,
    /// How many times older messages were asked for.
    pages: u32,
    older: Option<Ticket>,
    whys: Vec<Why>,
}

/// A record at one revision.
type Key = (String, u64);

/// What may be worth telling once it has lasted for a moment.
#[derive(Clone, PartialEq, Eq)]
enum Maybe {
    Request(String),
    Run { session: String, idle: Time },
    Halted(String),
}

#[derive(Default)]
struct Window {
    focused: bool,
    shows: Vec<String>,
    talks: bool,
    /// When it had the focus the last time.
    focused_at: Time,
}

/// The file beside the memory with the rules that hold. The plugin reads it for each request of an agent.
pub const RULES: &str = "rules.json";

/// A rule that the user accepted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Rule {
    /// The folder of the project that it is for. `None`: all projects.
    project: Option<String>,
    text: String,
}

pub struct Service {
    outside: Outside,
    memory: Memory,
    settings: Settings,
    store: Store,
    records: Records,
    /// The file with the rules that hold, and what it says. `None`: that isn't known yet.
    rules: (PathBuf, Option<Vec<Rule>>),

    /// The harness is there.
    connected: bool,
    /// It told of all conversations at least once.
    listed: bool,
    letters: HashMap<Key, Letter>,
    /// How many times a letter was refused.
    tries: HashMap<Key, u32>,
    looks: HashMap<String, Look>,
    /// When each session's last run ended, as far as it is known.
    idle: HashMap<String, Time>,
    maybe: Vec<(Time, Maybe)>,
    /// When the user was told that a session failed.
    failed: HashMap<String, Time>,

    /// The notices that may still be on the screen.
    shown: HashMap<String, Notice>,
    windows: BTreeMap<Who, Window>,
    /// A click that waits for its window.
    opening: Option<(Opens, Time)>,

    /// The most pressing sound that waits, and when it is played.
    sound: Option<(Time, Sound)>,
    played: Option<Time>,
    quiet: bool,

    locked: bool,
    saves_power: bool,
    rests: bool,
    awake: bool,
    /// When an agent worked the last time.
    worked: Option<Time>,
    looked_for_limits: Option<Time>,
    looked_for_versions: Option<Time>,
    /// What the harness was asked for beside letters, to say what it refused.
    asked: HashMap<Ticket, &'static str>,
    /// Reminders whose record is being changed.
    marking: HashSet<String>,
    versions: Option<Versions>,

    problems: BTreeMap<&'static str, String>,
    /// What was said already and needn't be said again.
    logged: HashSet<String>,
}

impl Service {
    /// `file` is where it keeps what it has to know after it was killed.
    pub fn new(outside: Outside, file: PathBuf, settings: Settings, now: Time) -> Result<Service, String> {
        Ok(Service {
            rules: (file.with_file_name(RULES), None),
            outside,
            memory: Memory::read(file, now)?,
            settings,
            store: Store::default(),
            records: Records::default(),
            connected: false,
            listed: false,
            letters: HashMap::new(),
            tries: HashMap::new(),
            looks: HashMap::new(),
            idle: HashMap::new(),
            maybe: Vec::new(),
            failed: HashMap::new(),
            shown: HashMap::new(),
            windows: BTreeMap::new(),
            opening: None,
            sound: None,
            played: None,
            quiet: false,
            locked: false,
            saves_power: false,
            rests: false,
            awake: false,
            worked: None,
            looked_for_limits: None,
            looked_for_versions: None,
            asked: HashMap::new(),
            marking: HashSet::new(),
            versions: None,
            problems: BTreeMap::new(),
            logged: HashSet::new(),
        })
    }

    pub fn hear(&mut self, heard: Heard, now: Time) {
        match heard {
            Heard::Agents => {
                for update in self.outside.agents.poll() {
                    self.take(update, now);
                }
            }
            Heard::Tracker(news) => self.hear_tracker(news, now),
            Heard::Settings(Ok(settings)) => {
                let goes_on = settings.go_on != self.settings.go_on;
                self.settings = settings;
                self.problem("settings", None);
                if goes_on && self.connected {
                    self.say_go_on();
                }
            }
            // The last ones that could be read hold on.
            Heard::Settings(Err(why)) => self.problem("settings", Some(why)),
            Heard::Desktop(news) => self.hear_desktop(news, now),
            Heard::Windows(news) => self.hear_window(news, now),
            Heard::Problem(part, why) => {
                if part == TRACKER {
                    self.tell_tracker(why.as_deref(), now);
                }
                self.problem(part, why);
            }
        }
        self.tick(now);
    }

    /// Does what is due. To be called whenever [`Self::next`] says.
    pub fn tick(&mut self, now: Time) {
        self.see_what_lasted(now);
        self.give_up_looking(now);
        self.deliver(now);
        self.remind(now);
        self.watch_limits(now);
        self.stay_awake(now);
        self.rest();
        self.look_for_news(now);
        self.play(now);
        self.keep();
    }

    /// When something is due next.
    pub fn next(&self, now: Time) -> Option<Time> {
        let mut due: Vec<Time> = self.maybe.iter().map(|(at, _)| *at).collect();
        due.extend(self.looks.values().map(|look| look.asked + policy::LOOK));
        if self.connected {
            due.extend(self.letters.values().filter_map(|letter| match letter {
                Letter::Looks => None,
                Letter::Sent { at, .. } => Some(at + policy::TELL),
                Letter::Waits { until } => Some(*until),
            }));
            if !self.rests {
                due.extend(self.looked_for_limits.map(|at| at + policy::LIMITS_EVERY));
                let versions = self.looked_for_versions.filter(|_| self.settings.look_for_updates);
                due.extend(versions.map(|at| at + policy::VERSIONS_EVERY));
            }
        }
        due.extend(self.reminders().map(|(_, _, reminder)| reminder.at).filter(|at| *at > now));
        for (_, reset) in self.resets() {
            due.extend(
                policy::BEFORE_A_RESET_ENDS.map(|(before, _)| reset.until - before).iter().filter(|at| **at > now),
            );
        }
        if self.awake {
            due.extend(self.worked.map(|at| at + policy::AWAKE_AFTER).filter(|at| *at > now));
        }
        due.extend(self.sound.map(|(at, _)| at));
        due.into_iter().min()
    }

    fn keep(&mut self) {
        let kept = self.memory.keep();
        self.problem("memory", kept.err());
    }

    fn known(&mut self) -> &mut Known {
        &mut self.memory.now
    }

    /// Says what is wrong with `part` to whoever can show it, once.
    fn problem(&mut self, part: &'static str, why: Option<String>) {
        let known = self.problems.get(part);
        if known == why.as_ref() {
            return;
        }
        match why {
            Some(why) => {
                eprintln!("{why}");
                self.problems.insert(part, why);
            }
            None => {
                self.problems.remove(part);
            }
        }
        let problems = Told::Problems(self.problems.values().cloned().collect());
        self.tell_windows(&problems);
    }

    /// For what a person can't do anything about.
    fn log(&mut self, what: String) {
        if self.logged.insert(what.clone()) {
            eprintln!("{what}");
        }
    }

    // The tracker

    fn hear_tracker(&mut self, news: tracker::News, now: Time) {
        match news {
            tracker::News::All { revision, mut records } => {
                self.problem("tracker", None);
                self.records.apply(Written::All(records.clone()));
                if revision < self.memory.now.seen {
                    self.log(format!(
                        "The tracker is at change {revision}, but {} was seen. It was put back to an older state.",
                        self.memory.now.seen
                    ));
                    self.known().seen = revision;
                }
                records.sort_by_key(|record| record.revision);
                for record in records {
                    self.take_record(record, now);
                }
                self.known().seen = self.memory.now.seen.max(revision);
                // Those that were done elsewhere, or are gone.
                let open: HashSet<String> = self.reminders().map(|(id, _, _)| id.to_owned()).collect();
                self.known().reminders.retain(|id, _| open.contains(id));
                self.marking.clear();
                self.write_rules();
            }
            tracker::News::Changed { revision, id, record } => {
                self.marking.remove(&id);
                match record {
                    Some(record) => {
                        self.records.apply(Written::Record(record.clone()));
                        self.take_record(*record, now);
                    }
                    None => {
                        self.records.apply(Written::Removed(id.clone()));
                        self.forget(&id);
                        self.known().reminders.remove(&id);
                    }
                }
                self.known().seen = self.memory.now.seen.max(revision);
                self.write_rules();
            }
            tracker::News::Offline(why) => self.problem("tracker", Some(why)),
            tracker::News::Unreadable(why) => self.problem("record", Some(why)),
            // The change itself comes too.
            tracker::News::Saved(_) => {}
            // It is tried again when the tracker says something new of it, or after a break.
            tracker::News::NotSaved { id, why } => self.log(format!("{id} couldn't be changed: {why}")),
        }
    }

    /// Takes in a record that is new or changed, unless it was taken in before.
    fn take_record(&mut self, record: Record, now: Time) {
        if let Content::Reminder(reminder) = &record.content
            && (reminder.done || self.memory.now.reminders.get(&record.id).is_some_and(|at| *at != reminder.at))
        {
            self.known().reminders.remove(&record.id);
        }
        if record.revision <= self.memory.now.seen {
            return;
        }
        self.known().seen = record.revision;
        if letters::to(&record).is_some() {
            // What it said before needn't be told any more.
            self.forget(&record.id);
            self.known().waiting.push(record);
        } else if let Content::Event(event) = &record.content
            && now - event.at < policy::STALE
        {
            self.tell_event(&record.id, event, now);
        }
    }

    /// Writes the rules down when they changed, in the order that they were made. From then on every agent that they are for
    /// gets them with its next request.
    fn write_rules(&mut self) {
        let rules = self.records.iter().filter_map(|record| {
            let Content::Rule(rule) = &record.content else { return None };
            let project = match &rule.project {
                None => None,
                Some(project) => match &self.records.get(project)?.content {
                    Content::Project(project) => Some(project.directory.clone()),
                    _ => return None,
                },
            };
            (rule.state == RuleState::On).then(|| Rule { project, text: rule.text.clone() })
        });
        let rules: Vec<Rule> = rules.collect();
        let (file, written) = &mut self.rules;
        if written.as_ref() == Some(&rules) {
            return;
        }
        let done = files::write(file, &rules);
        *written = done.is_ok().then_some(rules);
        self.problem("rules", done.err());
    }

    fn tell_tracker(&mut self, why: Option<&str>, now: Time) {
        const KEY: &str = "tracker";
        let Some(why) = why else { return self.take_back(|notice| notice.key == KEY) };
        if self.shown.contains_key(KEY) {
            return;
        }
        let notice = Notice {
            key: KEY.into(),
            kind: Kind::Failure,
            title: "The tracker doesn't run".into(),
            text: why.to_owned(),
            opens: Opens::Home,
            session: None,
            home: None,
        };
        self.notify(notice, now);
    }

    /// Doesn't tell of the record any more, unless that is on its way.
    fn forget(&mut self, id: &str) {
        let sent: HashSet<Key> = self
            .letters
            .iter()
            .filter(|(_, letter)| matches!(letter, Letter::Sent { .. }))
            .map(|(key, _)| key.clone())
            .collect();
        self.known().waiting.retain(|record| record.id != id || sent.contains(&key(record)));
        self.letters.retain(|key, letter| key.0 != id || matches!(letter, Letter::Sent { .. }));
    }

    /// The reminders that the user hasn't had: id, revision and what it says.
    fn reminders(&self) -> impl Iterator<Item = (&str, u64, &Reminder)> {
        self.records.iter().filter_map(|record| match &record.content {
            Content::Reminder(reminder) if !reminder.done => Some((&*record.id, record.revision, reminder)),
            _ => None,
        })
    }

    // Telling agents

    /// Sends the letters that can go now. Those to one session go one after the other, in their order.
    fn deliver(&mut self, now: Time) {
        if !self.connected {
            return;
        }
        let mut busy = HashSet::new();
        for record in self.memory.now.waiting.clone() {
            let Some(to) = self.address(&record) else {
                let what = record.content.kind();
                self.log(format!("The {what} {} waits until its project has a coordinator.", record.id));
                continue;
            };
            if record.changed.by == types::tracker::Author::Agent(to.clone()) {
                // The coordinator wrote to its own channel.
                self.known().waiting.retain(|waiting| key(waiting) != key(&record));
                continue;
            }
            if !busy.insert(to.clone()) {
                continue;
            }
            let ready = match self.letters.get(&key(&record)) {
                None => true,
                Some(Letter::Looks) => false,
                Some(Letter::Sent { at, .. }) => now - at >= policy::TELL,
                Some(Letter::Waits { until }) => now >= *until,
            };
            if !ready {
                continue;
            }
            match letters::about(&record).cloned() {
                Some(on) if self.store.session(&on.session).is_some() => {
                    self.letters.insert(key(&record), Letter::Looks);
                    self.look(&on.session, Why::Letter(key(&record)), now);
                }
                _ => self.send(&record, to, None, now),
            }
        }
    }

    /// The session that gets it. `None` while a project has no main channel.
    fn address(&self, record: &Record) -> Option<String> {
        match letters::to(record).expect("only records for an agent wait") {
            To::Session(session) => Some(session.to_owned()),
            To::Project(project) => {
                let Content::Project(project) = &self.records.get(project)?.content else { return None };
                let conversations = self.store.conversations(&project.directory);
                let coordinates = |session: &&&Session| session.agent.as_deref() == Some(policy::COORDINATOR);
                conversations.iter().find(coordinates).map(|session| session.id.clone())
            }
        }
    }

    fn send(&mut self, record: &Record, to: String, quote: Option<&Quote>, now: Time) {
        let author = match &record.changed.by {
            types::tracker::Author::Agent(id) => {
                let title = self.store.session(id).map(|session| session.title.as_str()).unwrap_or("without a name");
                format!("The agent \"{title}\" ({id})")
            }
            _ => String::new(),
        };
        let letters::Letter { id, text, label, wake } = letters::write(record, quote, &author);
        let ticket = self.outside.agents.send(Command::Tell { session: to, id, text, label: Some(label), wake });
        self.letters.insert(key(record), Letter::Sent { ticket, at: now });
    }

    /// The letter arrived, or never will.
    fn done(&mut self, letter: &Key) {
        self.letters.remove(letter);
        self.tries.remove(letter);
        self.known().waiting.retain(|record| key(record) != *letter);
    }

    fn refused(&mut self, letter: Key, why: &Refusal, now: Time) {
        let tries = self.tries.entry(letter.clone()).or_default();
        *tries += 1;
        let tries = *tries;
        // Without an answer it may have arrived. Sending it again is safe, because its id is the same.
        let last = match why {
            Refusal::Unsure(_) => false,
            Refusal::NotSupported(_) => true,
            Refusal::Failed(_) | Refusal::Changed(_) => tries >= policy::TRIES,
        };
        if !last {
            let (first, most) = policy::AGAIN;
            let wait = (first << (tries - 1).min(16)).min(most);
            self.letters.insert(letter, Letter::Waits { until: now + wait });
            return;
        }
        let record = self.memory.now.waiting.iter().find(|record| key(record) == letter).cloned();
        self.done(&letter);
        let Some(record) = record else { return };
        let what = match record.content {
            Content::Reaction(_) => "A reaction",
            Content::Reply(_) => "What a reply belongs to",
            Content::Edit(_) => "A correction",
            Content::Forward(_) => "A forwarded message",
            _ => "A message between agents",
        };
        let session = self.address(&record);
        let opens = match (record.content.on(), &session) {
            (Some(on), _) => Opens::Message(on.clone()),
            (None, Some(session)) => Opens::Session(session.clone()),
            (None, None) => Opens::Home,
        };
        let notice = Notice {
            key: format!("letter {}", record.id),
            kind: Kind::Failure,
            title: format!("{what} didn't reach the agent"),
            text: shorten(why.words(), policy::BODY),
            opens,
            home: session.as_deref().and_then(|session| self.home(session)),
            session: None,
        };
        self.notify(notice, now);
    }

    // Looking up messages

    fn look(&mut self, session: &str, why: Why, now: Time) {
        if let Some(look) = self.looks.get_mut(session) {
            look.whys.push(why);
            return;
        }
        let directory = self.store.session(session).expect("it was asked before").directory.clone();
        self.looks.insert(session.to_owned(), Look { asked: now, pages: 0, older: None, whys: vec![why] });
        self.outside.agents.send(Command::Open { session: session.to_owned(), directory });
    }

    /// The messages of `session` arrived, or `failed` to. Whoever can go on with them does.
    fn found(&mut self, session: &str, failed: bool, now: Time) {
        let Some(mut look) = self.looks.remove(session) else { return };
        look.older = None;
        for why in std::mem::take(&mut look.whys) {
            match &why {
                Why::Letter(letter) => {
                    let Some(record) = self.memory.now.waiting.iter().find(|record| key(record) == *letter).cloned()
                    else {
                        continue;
                    };
                    let on = letters::about(&record).expect("looked up for that").message.clone();
                    let talk = self.store.talk(session);
                    let quote =
                        talk.and_then(|talk| talk.messages.iter().find(|message| message.id() == on)).and_then(quote);
                    let more = talk.is_some_and(|talk| talk.older) && look.pages < policy::PAGES;
                    if quote.is_none() && more && !failed {
                        look.whys.push(why);
                    } else if let Some(to) = self.address(&record) {
                        self.send(&record, to, quote.as_ref(), now);
                    } else {
                        self.letters.remove(letter);
                    }
                }
                Why::Run(idle) => self.tell_run(session, *idle, now),
            }
        }
        if look.whys.is_empty() {
            self.outside.agents.send(Command::Close { session: session.to_owned() });
        } else {
            look.pages += 1;
            look.asked = now;
            look.older = Some(self.outside.agents.send(Command::Older { session: session.to_owned() }));
            self.looks.insert(session.to_owned(), look);
        }
    }

    fn give_up_looking(&mut self, now: Time) {
        let late = self.looks.iter().filter(|(_, look)| now - look.asked >= policy::LOOK);
        let late: Vec<String> = late.map(|(session, _)| session.clone()).collect();
        late.iter().for_each(|session| self.found(session, true, now));
    }

    // The harness

    fn take(&mut self, update: Update, now: Time) {
        match &update {
            Update::Refused { ticket, why } => {
                let looks = self.looks.iter().find(|(_, look)| look.older == Some(*ticket));
                if let Some(letter) = self.letter(*ticket) {
                    self.refused(letter, why, now);
                } else if let Some(session) = looks.map(|(session, _)| session.clone()) {
                    self.found(&session, true, now);
                } else if let Some(what) = self.asked.remove(ticket) {
                    self.log(format!("{what}: {}", why.words()));
                }
                return;
            }
            Update::Done(ticket) => {
                self.asked.remove(ticket);
                if let Some(letter) = self.letter(*ticket) {
                    self.done(&letter);
                }
                return;
            }
            _ => {}
        }
        self.store.apply(update.clone());
        match update {
            Update::Connected => {
                self.connected = true;
                self.problem("harness", None);
                self.say_go_on();
            }
            Update::Offline(why) => {
                self.connected = false;
                self.problem("harness", Some(why));
            }
            Update::AllSessions => {
                self.listed = true;
                // Nobody waits for those that are gone.
                let halted: HashSet<String> =
                    self.store.sessions().filter(|session| halted(session)).map(|session| session.id.clone()).collect();
                self.known().halted.retain(|session| halted.contains(session));
            }
            Update::Session(session) => self.take_session(&session, now),
            Update::Gone(session) => {
                self.idle.remove(&session);
                self.take_back(|notice| notice.session.as_deref() == Some(&session));
            }
            Update::Asked(request) => {
                if !self.memory.now.requests.contains(&request.id) {
                    self.maybe(Maybe::Request(request.id), now + policy::ASKED);
                }
            }
            // It was dealt with, here or on the phone.
            Update::Answering { request, sent: true } => self.take_back(|notice| notice.key == request_key(&request)),
            Update::Answered(request) => {
                self.known().requests.remove(&request);
                self.take_back(|notice| notice.key == request_key(&request));
            }
            Update::Waits(Waits::Known) => {
                let waits: HashSet<String> = self.store.requests().iter().map(|request| request.id.clone()).collect();
                self.known().requests.retain(|request| waits.contains(request));
            }
            Update::Messages { session, .. } | Update::Older { session, .. } => self.found(&session, false, now),
            Update::MessagesFailed { session, .. } => self.found(&session, true, now),
            Update::Limits(plans) => self.tell_windows(&Told::Limits(plans)),
            Update::Versions(versions) => {
                self.versions = Some(versions.clone());
                self.tell_windows(&Told::Versions(versions));
            }
            _ => {}
        }
    }

    fn letter(&self, ticket: Ticket) -> Option<Key> {
        let of = |letter: &Letter| matches!(letter, Letter::Sent { ticket: sent, .. } if *sent == ticket);
        self.letters.iter().find(|(_, letter)| of(letter)).map(|(key, _)| key.clone())
    }

    fn say_go_on(&mut self) {
        let ticket = self.outside.agents.send(Command::GoOnAfterRestart(self.settings.go_on));
        self.asked.insert(ticket, "Whether threads go on after a restart couldn't be set");
    }

    fn take_session(&mut self, session: &Session, now: Time) {
        let id = &session.id;
        if halted(session) {
            if !self.memory.now.halted.contains(id) {
                self.maybe(Maybe::Halted(id.clone()), now + policy::SETTLE);
            }
        } else if self.memory.now.halted.remove(id) {
            self.take_back(|notice| notice.key == halted_key(id));
        }
        let Some(idle) = session.idle else { return };
        if self.idle.insert(id.clone(), idle) != Some(idle) && idle > self.memory.now.runs {
            self.maybe(Maybe::Run { session: id.clone(), idle }, now + policy::SETTLE);
        }
        if !session.unread() {
            self.take_back(|notice| notice.key == run_key(id));
        }
    }

    fn maybe(&mut self, maybe: Maybe, at: Time) {
        if !self.maybe.iter().any(|(_, known)| *known == maybe) {
            self.maybe.push((at, maybe));
        }
    }

    // Telling the user

    fn see_what_lasted(&mut self, now: Time) {
        let due: Vec<Maybe> = self.maybe.extract_if(.., |(at, _)| *at <= now).map(|(_, maybe)| maybe).collect();
        for maybe in due {
            match maybe {
                Maybe::Request(request) => self.tell_request(&request, now),
                Maybe::Run { session, idle } => self.run_ended(&session, idle, now),
                Maybe::Halted(session) => self.tell_halted(&session, now),
            }
        }
        // Up to here the user knows of all runs, so after a restart they aren't told again. One that is still looked at
        // keeps the line before it.
        let open = self.maybe.iter().filter_map(|(_, maybe)| match maybe {
            Maybe::Run { idle, .. } => Some(*idle),
            _ => None,
        });
        let looked_at = self.looks.values().flat_map(|look| &look.whys).filter_map(|why| match why {
            Why::Run(idle) => Some(*idle),
            Why::Letter(_) => None,
        });
        if self.listed {
            let first_open = open.chain(looked_at).min();
            let last = self.idle.values().copied().max().unwrap_or(0);
            let line = first_open.map_or(last, |first| last.min(first - 1));
            self.known().runs = self.memory.now.runs.max(line);
        }
    }

    fn home(&self, session: &str) -> Option<String> {
        self.store.home(session).map(str::to_owned)
    }

    /// " in" the project, by its name.
    fn place(&self, home: Option<&str>) -> String {
        home.map_or_else(String::new, |home| format!(" in {}", self.store.projects.name(home)))
    }

    fn tell_request(&mut self, id: &str, now: Time) {
        let Some(request) = self.store.request(id).filter(|_| !self.store.answering(id)) else { return };
        let home = self.store.home_of_request(request).map(str::to_owned);
        let title = request.session.as_deref().and_then(|session| self.store.session(session));
        let title = title.map_or_else(String::new, |session| format!("{}\n", session.title));
        let notice = Notice {
            key: request_key(id),
            kind: Kind::Question,
            title: format!("Waits for you{}", self.place(home.as_deref())),
            text: format!("{title}{}", shorten(&request.words(), policy::BODY)),
            opens: request.session.clone().map_or(Opens::Home, Opens::Session),
            session: request.session.clone(),
            home,
        };
        self.known().requests.insert(id.to_owned());
        self.notify(notice, now);
    }

    /// A run ended and nothing went on. Reads its last message when there is something to tell.
    fn run_ended(&mut self, id: &str, idle: Time, now: Time) {
        let Some(session) = self.store.session(id) else { return };
        let goes_on = self.store.works(id) || self.store.working().any(|other| self.store.family.descends(other, id));
        let halted = session.halted.is_some();
        let seen = session.viewed.is_some_and(|viewed| viewed >= idle);
        if session.idle != Some(idle) || goes_on || halted || seen {
            return;
        }
        let failed = match session.outcome {
            Some(Outcome::Failed) => true,
            // Its task says when it is finished.
            Some(Outcome::Succeeded) if self.task_of(id).is_none() => false,
            _ => return,
        };
        let kind = self.kind_of_run(id, failed);
        let notice = self.run_notice(id, kind, String::new());
        if notices::wanted(&notice, &self.settings) {
            self.look(id, Why::Run(idle), now);
        }
    }

    fn kind_of_run(&self, session: &str, failed: bool) -> Kind {
        match (failed, self.store.family.parent(session)) {
            (true, _) => Kind::Failure,
            (false, Some(_)) => Kind::Finished,
            (false, None) => Kind::Message,
        }
    }

    fn run_notice(&self, id: &str, kind: Kind, text: String) -> Notice {
        let title = self.store.session(id).map(|session| session.title.clone()).unwrap_or_default();
        let what = match kind {
            Kind::Failure => "failed",
            Kind::Finished => "finished",
            _ => "answered",
        };
        let home = self.home(id);
        Notice {
            key: run_key(id),
            kind,
            title: format!("{title} {what}{}", self.place(home.as_deref())),
            text: shorten(&text, policy::BODY),
            opens: Opens::Session(id.to_owned()),
            session: Some(id.to_owned()),
            home,
        }
    }

    fn tell_run(&mut self, id: &str, idle: Time, now: Time) {
        let Some(session) = self.store.session(id).filter(|session| session.idle == Some(idle)) else { return };
        let failed = session.outcome == Some(Outcome::Failed);
        let talk = self.store.talk(id).filter(|talk| talk.loaded);
        let last = talk.map(|talk| last_answer(&talk.messages));
        if !failed && last.as_ref().is_some_and(Option::is_none) {
            // It chose to say nothing.
            return;
        }
        let (message, text) = last.flatten().unzip();
        let failure = talk.and_then(|talk| talk.messages.iter().rev().find_map(failure)).filter(|_| failed);
        let mut notice = self.run_notice(id, self.kind_of_run(id, failed), failure.or(text).unwrap_or_default());
        if let Some(message) = message {
            notice.opens = Opens::Message(MessageRef { session: id.to_owned(), message });
        }
        if failed && self.failed_before(id, now) {
            return;
        }
        self.notify(notice, now);
    }

    /// Whether the user was just told that `session` failed. If not, they are now.
    fn failed_before(&mut self, session: &str, now: Time) -> bool {
        let before = self.failed.insert(session.to_owned(), now);
        before.is_some_and(|before| now - before < policy::SAME_FAILURE)
    }

    fn task_of(&self, session: &str) -> Option<&types::tracker::Task> {
        self.records.iter().find_map(|record| match &record.content {
            Content::Task(task) if task.session.as_deref() == Some(session) => Some(&**task),
            _ => None,
        })
    }

    fn tell_halted(&mut self, id: &str, now: Time) {
        let Some(session) = self.store.session(id).filter(|session| halted(session)) else { return };
        let why = session.halted.as_ref().expect("asked above").why.clone();
        let title = session.title.clone();
        self.known().halted.insert(id.to_owned());
        match why {
            Halt::Restart => {
                let home = self.home(id);
                let notice = Notice {
                    key: halted_key(id),
                    kind: Kind::Question,
                    title: format!("Stands still after a restart{}", self.place(home.as_deref())),
                    text: title,
                    opens: Opens::Session(id.to_owned()),
                    session: Some(id.to_owned()),
                    home,
                };
                self.notify(notice, now);
            }
            // The user is asked once for all that it stopped: `watch_limits`.
            Halt::UsedUp(_) => {}
        }
    }

    fn tell_event(&mut self, id: &str, event: &Event, now: Time) {
        let kind = match event.what {
            Happened::Merged => Kind::Merge,
            Happened::Finished => Kind::Finished,
            Happened::Failed => Kind::Failure,
            // Requests come from the harness, and the rest is for the timeline.
            _ => return,
        };
        let task = event.task.as_ref().and_then(|task| match &self.records.get(task)?.content {
            Content::Task(task) => Some(task),
            _ => None,
        });
        let session = task.and_then(|task| task.session.clone());
        let project = match self.records.get(&event.project).map(|record| &record.content) {
            Some(Content::Project(project)) => Some(project),
            _ => None,
        };
        let place = project.map_or_else(String::new, |project| format!(" in {}", project.name));
        let home = project.map(|project| project.directory.clone());
        let what = match kind {
            Kind::Merge => "Merged",
            Kind::Finished => "Finished",
            _ => "Failed",
        };
        let opens = match (&event.leads_to, &session) {
            (Some(LeadsTo::Message(message)), _) => Opens::Message(message.clone()),
            (Some(LeadsTo::Session(session)), _) | (_, Some(session)) => Opens::Session(session.clone()),
            _ => Opens::Home,
        };
        if kind == Kind::Failure && session.as_ref().is_some_and(|session| self.failed_before(session, now)) {
            return;
        }
        let (key, text) = (format!("event {id}"), shorten(&event.text, policy::BODY));
        self.notify(Notice { key, kind, title: format!("{what}{place}"), text, opens, session, home }, now);
    }

    /// Tells the user in the way that the settings and the windows ask for.
    fn notify(&mut self, notice: Notice, now: Time) {
        let focused = self.windows.values().filter(|window| window.focused);
        let shows: Vec<String> = focused.clone().flat_map(|window| window.shows.clone()).collect();
        let looking = Looking { at_window: focused.count() > 0, shows: &shows };
        if let Some(sound) = notices::sound(&notice, &self.settings, looking) {
            self.cue(sound, now);
        }
        match notices::way(&notice, &self.settings, looking) {
            Some(Way::System) => self.outside.desktop.show(&notice.key, &notice.title, &notice.text),
            Some(Way::Window) => {
                let focused = self.windows.iter().filter(|(_, window)| window.focused).map(|(who, _)| *who);
                for who in focused.collect::<Vec<_>>() {
                    self.outside.windows.tell(who, &Told::Note(notice.clone()));
                }
            }
            None => return,
        }
        self.shown.insert(notice.key.clone(), notice);
    }

    /// Takes the notices back that were dealt with.
    fn take_back(&mut self, which: impl Fn(&Notice) -> bool) {
        for (key, _) in self.shown.extract_if(|_, notice| which(notice)).collect::<Vec<_>>() {
            self.outside.desktop.close(&key);
            for who in self.windows.keys().copied().collect::<Vec<_>>() {
                self.outside.windows.tell(who, &Told::NoteGone(key.clone()));
            }
        }
    }

    // Reminders and limits

    fn remind(&mut self, now: Time) {
        let due = self.reminders().filter(|(_, _, reminder)| reminder.at <= now);
        let due: Vec<_> = due.map(|(id, revision, reminder)| (id.to_owned(), revision, reminder.clone())).collect();
        for (id, revision, reminder) in due {
            if !self.memory.now.reminders.contains_key(&id) {
                let home = self.home(&reminder.on.session);
                let title = self.store.session(&reminder.on.session).map(|session| session.title.clone());
                let text = Some(reminder.note.clone()).filter(|note| !note.trim().is_empty()).or(title);
                let notice = Notice {
                    key: format!("reminder {id}"),
                    kind: Kind::Reminder,
                    title: format!("Reminder{}", self.place(home.as_deref())),
                    text: shorten(&text.unwrap_or_default(), policy::BODY),
                    opens: Opens::Message(reminder.on.clone()),
                    session: Some(reminder.on.session.clone()),
                    home,
                };
                if !notices::wanted(&notice, &self.settings) {
                    // It stays open, because the user wasn't told.
                    continue;
                }
                self.notify(notice, now);
                self.known().reminders.insert(id.clone(), reminder.at);
            }
            // Also when it was told before this program was killed.
            if !self.problems.contains_key("tracker") && self.marking.insert(id.clone()) {
                self.outside.tracker.save(&id, revision, Content::Reminder(Reminder { done: true, ..reminder }));
            }
        }
    }

    /// Every banked reset: what the provider tells, or else what the user entered.
    fn resets(&self) -> Vec<(String, BankedReset)> {
        let plans = self.store.plans.as_deref().unwrap_or_default();
        let told = plans.iter().filter_map(|plan| Some((&plan.provider, plan.resets.as_ref()?)));
        let tells = |provider: &String| plans.iter().any(|plan| plan.provider == *provider && plan.resets.is_some());
        let entered = self.settings.resets.iter().filter(|(provider, _)| !tells(provider));
        told.chain(entered)
            .flat_map(|(provider, all)| all.iter().map(|reset| (provider.clone(), reset.clone())))
            .collect()
    }

    /// What a provider is called.
    fn plan_name(&self, provider: &str) -> String {
        let plans = self.store.plans.as_deref().unwrap_or_default();
        let plan = plans.iter().find(|plan| plan.provider == provider && !plan.name.is_empty());
        plan.map_or_else(|| provider.to_owned(), |plan| plan.name.clone())
    }

    fn usage(&mut self, key: String, kind: Kind, title: String, text: String, now: Time) {
        self.notify(Notice { key, kind, title, text, opens: Opens::Usage, session: None, home: None }, now);
    }

    fn watch_limits(&mut self, now: Time) {
        // One that is used up, once for all sessions that it stopped.
        let used_up: Vec<(UsedUp, usize)> =
            self.store.used_up().iter().map(|by| (by.used_up.clone(), by.sessions.len())).collect();
        let name = |used_up: &UsedUp| format!("{} {}", used_up.provider, used_up.limit.as_deref().unwrap_or(""));
        if self.listed {
            let still: HashSet<String> = used_up.iter().map(|(used_up, _)| name(used_up)).collect();
            self.known().used_up.retain(|known| still.contains(known));
            self.take_back(|notice| notice.key.strip_prefix("used up ").is_some_and(|key| !still.contains(key)));
        }
        for (limit, sessions) in used_up {
            let key = name(&limit);
            if !self.known().used_up.insert(key.clone()) {
                continue;
            }
            let waits = if sessions == 1 { "One thread waits".into() } else { format!("{sessions} threads wait") };
            let banked = self.resets().iter().any(|(provider, reset)| *provider == limit.provider && reset.until > now);
            let banked = if banked { " A banked reset could be used." } else { "" };
            let title = match &limit.limit {
                Some(name) => format!("{}: the limit \"{name}\" is used up", self.plan_name(&limit.provider)),
                None => format!("{}: a limit is used up", self.plan_name(&limit.provider)),
            };
            let text = format!("{waits} for you to say how to go on.{banked}");
            self.usage(format!("used up {key}"), Kind::Question, title, text, now);
        }

        // Those that nearly are. A limit that has room again can be nearly used up again.
        let plans = self.store.plans.clone().unwrap_or_default();
        for (plan, limit) in plans.iter().flat_map(|plan| plan.limits.iter().map(move |limit| (plan, limit))) {
            let key = format!("{} {}", plan.provider, limit.name);
            let Some(percent) = limit.percent else { continue };
            if percent < policy::NEARLY {
                self.known().nearly.remove(&key);
            } else if !limit.used_up && self.known().nearly.insert(key.clone()) {
                let title =
                    format!("{}: the limit \"{}\" is nearly used up", self.plan_name(&plan.provider), limit.name);
                self.usage(format!("nearly {key}"), Kind::Usage, title, format!("{percent:.0}% is used."), now);
            }
        }

        // Banked resets. Several that end at the same time are announced together.
        self.known().resets.retain(|_, until| *until > now);
        let mut ends: BTreeMap<(String, Time), usize> = BTreeMap::new();
        for (provider, reset) in self.resets() {
            *ends.entry((provider, reset.until)).or_default() += 1;
        }
        for ((provider, until), count) in ends {
            if until <= now {
                continue;
            }
            // Of two that are due only the shorter one is said, such as after a week with the computer off.
            let mut say = None;
            for (before, name) in policy::BEFORE_A_RESET_ENDS {
                let key = format!("{provider} {until} {name}");
                if now >= until - before && self.known().resets.insert(key, until).is_none() {
                    say = Some(name);
                }
            }
            if say.is_none() {
                continue;
            }
            let plan = self.plan_name(&provider);
            let what = if count == 1 { "a banked reset ends".into() } else { format!("{count} banked resets end") };
            let text = format!("{} left to use it. The app never uses one by itself.", left(until - now));
            self.usage(format!("reset {provider} {until}"), Kind::Usage, format!("{plan}: {what} soon"), text, now);
        }
    }

    // While agents work

    fn stay_awake(&mut self, now: Time) {
        let waits: HashSet<&str> =
            self.store.requests().iter().filter_map(|request| request.session.as_deref()).collect();
        // One that waits for the user, itself or through a thread that it started, doesn't work.
        let stuck = |session: &str| waits.iter().any(|asker| self.store.family.descends(asker, session));
        if self.connected && self.store.working().any(|session| !stuck(session)) {
            self.worked = Some(now);
        }
        let awake = self.settings.stay_awake && self.worked.is_some_and(|at| now - at < policy::AWAKE_AFTER);
        if awake != self.awake {
            self.awake = awake;
            self.outside.awake.stay(awake);
        }
    }

    fn rest(&mut self) {
        let rests = self.settings.rest_when_locked && (self.locked || self.saves_power);
        if rests != self.rests {
            self.rests = rests;
            self.tell_windows(&Told::Rests(rests));
        }
    }

    /// Looks for limits and new versions now and then, unless that has to wait.
    fn look_for_news(&mut self, now: Time) {
        if !self.connected || self.rests {
            return;
        }
        let due = |looked: Option<Time>, every: Time| looked.is_none_or(|at| now - at >= every);
        if due(self.looked_for_limits, policy::LIMITS_EVERY) {
            self.looked_for_limits = Some(now);
            let ticket = self.outside.agents.send(Command::Limits);
            self.asked.insert(ticket, "The limits couldn't be read");
        }
        if self.settings.look_for_updates && due(self.looked_for_versions, policy::VERSIONS_EVERY) {
            self.looked_for_versions = Some(now);
            let ticket = self.outside.agents.send(Command::Versions);
            self.asked.insert(ticket, "New versions couldn't be looked for");
        }
    }

    // Sounds

    fn cue(&mut self, sound: Sound, now: Time) {
        let rank = |sound: Sound| sounds::ALL.iter().position(|known| *known == sound);
        self.sound = Some(match self.sound {
            Some((at, waits)) => (at, if rank(sound) < rank(waits) { sound } else { waits }),
            None => {
                let free = self.played.map_or(now, |at| at + policy::BETWEEN_SOUNDS);
                (free.max(now + policy::GATHER), sound)
            }
        });
    }

    fn play(&mut self, now: Time) {
        let Some((_, sound)) = self.sound.take_if(|(at, _)| *at <= now) else { return };
        if self.quiet || self.windows.values().any(|window| window.talks) {
            return;
        }
        self.played = Some(now);
        self.outside.speaker.play(sound);
    }

    // The desktop and the windows

    fn hear_desktop(&mut self, news: desktop::News, now: Time) {
        match news {
            desktop::News::Quiet(quiet) => self.quiet = quiet,
            desktop::News::Locked(locked) => self.locked = locked,
            desktop::News::SavesPower(saves) => self.saves_power = saves,
            desktop::News::Problem(why) => self.problem("desktop", why),
            desktop::News::Clicked { key, token } => {
                let opens = self.shown.remove(&key).map_or(Opens::Home, |notice| notice.opens);
                let last = self.windows.iter().max_by_key(|(who, window)| (window.focused_at, **who));
                if let Some((who, _)) = last {
                    self.outside.windows.tell(*who, &Told::Open { opens, token });
                } else {
                    let started = self.outside.windows.start(token.as_deref());
                    self.problem("window", started.err());
                    self.opening = Some((opens, now));
                }
            }
        }
    }

    fn hear_window(&mut self, news: windows::News, now: Time) {
        match news {
            windows::News::Came(who) => {
                self.windows.insert(who, Window::default());
                self.outside.windows.tell(who, &Told::Rests(self.rests));
                let versions = self.versions.clone().map(Told::Versions);
                let limits = self.store.plans.clone().map(Told::Limits);
                let problems = Told::Problems(self.problems.values().cloned().collect());
                for told in versions.into_iter().chain(limits).chain([problems]) {
                    self.outside.windows.tell(who, &told);
                }
            }
            windows::News::Said(who, Said::Window { focused, shows }) => {
                let window = self.windows.entry(who).or_default();
                (window.focused, window.shows) = (focused, shows);
                if focused {
                    window.focused_at = now;
                }
                // The first word of a window, and not of the program for voice.
                if let Some((opens, at)) = self.opening.take()
                    && now - at < policy::OPENING
                {
                    self.outside.windows.tell(who, &Told::Open { opens, token: None });
                }
            }
            windows::News::Said(who, Said::Talks(talks)) => self.windows.entry(who).or_default().talks = talks,
            windows::News::Left(who) => {
                self.windows.remove(&who);
            }
        }
    }

    fn tell_windows(&mut self, what: &Told) {
        for who in self.windows.keys().copied().collect::<Vec<_>>() {
            self.outside.windows.tell(who, what);
        }
    }
}

fn key(record: &Record) -> Key {
    (record.id.clone(), record.revision)
}

fn request_key(request: &str) -> String {
    format!("request {request}")
}

fn run_key(session: &str) -> String {
    format!("run {session}")
}

fn halted_key(session: &str) -> String {
    format!("halted {session}")
}

/// Whether it stands still until the user says how to go on.
fn halted(session: &Session) -> bool {
    session.halted.as_ref().is_some_and(|halted| halted.until.is_none())
}

fn quote(message: &Message) -> Option<Quote> {
    match message {
        Message::User(message) => Some(Quote { users: true, text: message.text.clone() }),
        Message::Reply(reply) => Some(Quote { users: false, text: reply.text() }),
        Message::Notice(_) | Message::Compaction(_) => None,
    }
}

/// The last thing the agent said in the turn that is over: the message and its text. `None` when it said nothing.
fn last_answer(messages: &[Message]) -> Option<(String, String)> {
    let turn = messages.iter().rev().take_while(|message| match message {
        Message::Reply(_) | Message::Compaction(_) => true,
        Message::Notice(notice) => notice.ends_turn,
        Message::User(_) => false,
    });
    turn.filter_map(|message| match message {
        Message::Reply(reply) => Some((reply.id.clone(), reply.text())),
        _ => None,
    })
    .find(|(_, text)| !["", letters::QUIET].contains(&text.trim()))
}

fn failure(message: &Message) -> Option<String> {
    let failure = match message {
        Message::Reply(reply) => reply.failure.as_ref(),
        Message::Notice(notice) => notice.failure.as_ref(),
        _ => None,
    };
    failure.map(|failure| failure.message.clone())
}

/// A stretch of time in the largest unit that fits, rounded to the nearest.
fn left(time: Time) -> String {
    let (count, unit) = if time > 36 * policy::HOUR {
        ((time + policy::DAY / 2) / policy::DAY, "day")
    } else {
        (((time + policy::HOUR / 2) / policy::HOUR).max(1), "hour")
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}
