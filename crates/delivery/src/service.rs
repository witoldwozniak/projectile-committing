//! Everything that this program decides. It hears what the tracker, the harness, the desktop and the windows say, and
//! asks them for something. It waits for nothing and starts no threads, so a test can play all of them and the clock.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use serde::Serialize;
use types::Author as By;
use types::blind::Role;
use types::tracker::{
    Address, Author, Content, Event, Happened, LeadsTo, Mark, MessageRef, Post, Record, Records, Reminder, RuleState,
    TaskState, Update as Written,
};
use types::{
    Agents, BankedReset, Blind, Command, Ended, Halt, Message, Outcome, Part, Refusal, Session, Settings, Sound, Step,
    StepState, Store, Ticket, Time, Update, UsedUp, Versions, Waits,
};

use crate::awake::Awake;
use crate::desktop::{self, Desktop};
use crate::files;
use crate::letters::{self, Quote, To, line, shorten};
use crate::memory::{Dropped, Held, Known, Lost, Memory, Shown, Talk, Waiting};
use crate::notices::{self, Choice, Kind, Looking, Notice, Opens, Way};
use crate::phones::{self, Access, Pairing, Phones, Stage};
use crate::policy;
use crate::sounds::{self, Speaker};
use crate::tracker::{self, Tracker};
use crate::windows::{self, About, Looked, Problem, Said, Server, Told, Who, Windows};

/// What this program acts on.
pub struct Outside {
    pub agents: Box<dyn Agents>,
    pub tracker: Box<dyn Tracker>,
    pub desktop: Box<dyn Desktop>,
    pub windows: Box<dyn Windows>,
    pub speaker: Box<dyn Speaker>,
    pub awake: Box<dyn Awake>,
    pub phones: Box<dyn Phones>,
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
    /// What became of what the program for phones was asked.
    Phones(phones::Asked, phones::Done),
    /// What is wrong with one of the parts, by its name. `None` when it is well again.
    Problem(&'static str, Option<String>),
    /// Something that is over already and that the user can't do anything about.
    Log(String),
}

/// Two clocks, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// It only goes forward, also while the computer sleeps. All waiting is counted with it.
    pub steady: Time,
    /// The time of day. It can be set to anything at any moment.
    pub wall: Time,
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
    /// To know when the user wrote something there.
    User,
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

/// Whether the harness told of a conversation.
enum Found {
    Yes,
    /// It may still do it.
    Soon,
    No,
}

/// What may be worth telling once it has lasted for a moment.
#[derive(Clone, PartialEq, Eq)]
enum Maybe {
    Request(String),
    Run { session: String, idle: Time },
    Halted(String),
}

/// What the program for phones was asked about a pairing.
enum Try {
    /// It hasn't answered. What was known of the phone before, and why the last try didn't work.
    Asked(Access, Option<String>),
    /// It didn't work, for this reason, and is tried again then.
    Failed(String, Time),
}

#[derive(Default)]
struct Window {
    /// It said where the user is, so it is one. Other programs connect too.
    is_one: bool,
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

/// What was heard of the limits. The plans themselves are in the store. All times are by the steady clock.
#[derive(Default)]
struct Limits {
    /// When the harness was asked last, and with what.
    asked: Option<(Ticket, Time)>,
    /// Something came for that. A refusal after it is about the rest.
    answered: bool,
    /// Until when its answer may not be whole. `None`: nothing came yet.
    whole: Option<Time>,
    /// When they were read last.
    read: Option<Time>,
    /// Why some of them couldn't be read then.
    missing: Option<String>,
    /// Why none could be read since.
    refused: Option<String>,
    /// Who waits for the answer.
    wanted: HashSet<Who>,
}

/// A reminder that the desktop was asked to show.
struct Reminding {
    /// When it was due.
    due: Time,
    /// When to ask again, by the steady clock. `None`: the desktop hasn't answered.
    again: Option<Time>,
}

pub struct Service {
    outside: Outside,
    /// The time of day, as it was told last. All functions here get the steady clock as `now`.
    wall: Time,
    memory: Memory,
    settings: Settings,
    store: Store,
    records: Records,
    /// Hides whose the attempts of a duel are, before anything else hears of them.
    blind: Blind,
    /// The file with the rules that hold, and what it says. `None`: that isn't known yet.
    rules: (PathBuf, Option<Vec<Rule>>),
    /// When to write them again, because that didn't work.
    rules_again: Option<Time>,

    /// The tracker is there.
    tracked: bool,
    /// Until when the windows are told that OpenCode's server ended and runs again.
    server_said: Option<Time>,
    /// What asks the user whether to try again, while there is no server and the team has given up.
    given_up: Option<Notice>,
    /// Since when the tracker is out of reach and why, until the user is told.
    out_of_reach: Option<(Time, String)>,
    /// The harness is there.
    connected: bool,
    /// It told of all conversations at least once.
    listed: bool,
    /// When it was connected for the first time, by the steady clock. That list is waited for from then on.
    first: Option<Time>,
    /// It should be here by now.
    list_is_late: bool,
    /// When the windows got the last sign of life.
    alive: Option<Time>,
    /// When the harness was asked for a conversation that isn't on that list, such as an archived one.
    looked_up: HashMap<String, Time>,
    letters: HashMap<Key, Letter>,
    /// How many times a letter was sent in vain, and how many times of these it was refused.
    tries: HashMap<Key, (u32, u32)>,
    looks: HashMap<String, Look>,
    /// Sessions that are open because one that works may only wait for a thread that waits for the user, and whether their
    /// messages arrived.
    watched: HashMap<String, bool>,
    /// When a session was looked at for that. It goes when a run ends there.
    asked_for_user: HashMap<String, Time>,
    /// When the last run of each session that was heard of ended.
    idle: HashMap<String, Option<Time>>,
    maybe: Vec<(Time, Maybe)>,
    /// When the user was told that a session failed.
    failed: HashMap<String, Time>,

    /// Requests that the user has only seen in a window. When it closes, they are news.
    in_window: HashSet<String>,
    windows: BTreeMap<Who, Window>,
    /// What was asked about the phones that the user answered for.
    phones: HashMap<String, Try>,
    /// What the user was told of each phone the last time, and when. After a start they are told all of it again.
    phones_shown: Option<HashMap<String, (Notice, Time)>>,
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
    limits: Limits,
    looked_for_versions: Option<Time>,
    /// What the harness was asked for beside letters, to say what it refused.
    asked: HashMap<Ticket, &'static str>,
    /// The reminders that nothing showed yet, by the ids of their records.
    reminding: HashMap<String, Reminding>,
    /// Records that are being saved. With a time, that didn't work and is tried again then.
    saving: HashMap<String, Option<Time>>,
    versions: Option<Versions>,

    problems: BTreeMap<&'static str, String>,
    /// Records that can't be read, and why.
    unreadable: BTreeMap<String, String>,
    /// What the windows were told of all that is wrong.
    told_problems: Vec<Problem>,
    /// What was said already and needn't be said again.
    logged: HashSet<String>,
}

impl Service {
    /// `file` is where it keeps what it has to know after it was killed.
    pub fn new(outside: Outside, file: PathBuf, settings: Settings, now: Now) -> Result<Service, String> {
        Ok(Service {
            rules: (file.with_file_name(RULES), None),
            rules_again: None,
            outside,
            wall: now.wall,
            memory: Memory::read(file, now.wall)?,
            settings,
            store: Store::default(),
            records: Records::default(),
            blind: Blind::default(),
            tracked: false,
            server_said: None,
            given_up: None,
            out_of_reach: None,
            connected: false,
            listed: false,
            first: None,
            list_is_late: false,
            alive: None,
            looked_up: HashMap::new(),
            letters: HashMap::new(),
            tries: HashMap::new(),
            looks: HashMap::new(),
            watched: HashMap::new(),
            asked_for_user: HashMap::new(),
            idle: HashMap::new(),
            maybe: Vec::new(),
            failed: HashMap::new(),
            in_window: HashSet::new(),
            windows: BTreeMap::new(),
            phones: HashMap::new(),
            phones_shown: None,
            opening: None,
            sound: None,
            played: None,
            quiet: false,
            locked: false,
            saves_power: false,
            rests: false,
            awake: false,
            worked: None,
            limits: Limits::default(),
            looked_for_versions: None,
            asked: HashMap::new(),
            reminding: HashMap::new(),
            saving: HashMap::new(),
            versions: None,
            problems: BTreeMap::new(),
            unreadable: BTreeMap::new(),
            told_problems: Vec::new(),
            logged: HashSet::new(),
        })
    }

    pub fn hear(&mut self, heard: Heard, at: Now) {
        self.set_clock(at);
        let now = at.steady;
        match heard {
            Heard::Agents => {
                for update in self.outside.agents.poll() {
                    self.blind.hear(update).into_iter().for_each(|update| self.take(update, now));
                }
                self.ask_for_names();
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
            Heard::Phones(what, done) => self.hear_phones(what, done, now),
            Heard::Problem(part, why) => {
                if part == TRACKER {
                    self.tell_tracker(why.as_deref(), now);
                }
                self.problem(part, why);
            }
            Heard::Log(what) => self.log(what),
        }
        self.tick(at);
    }

    fn set_clock(&mut self, now: Now) {
        self.wall = now.wall;
        self.known().no_later_than(now.wall);
    }

    /// Does what is due. To be called whenever [`Self::next`] says.
    pub fn tick(&mut self, at: Now) {
        self.set_clock(at);
        let now = at.steady;
        self.see_what_lasted(now);
        if !self.windows.is_empty() && self.alive.is_none_or(|last| now - last >= policy::ALIVE) {
            self.alive = Some(now);
            self.outside.windows.alive();
        }
        self.give_up_looking(now);
        self.deliver(now);
        self.save_events(now);
        self.remind(now);
        self.look_after_phones(now);
        self.watch_limits(now);
        self.watch_working();
        self.stay_awake(now);
        if self.rules_again.is_some_and(|at| at <= now) {
            self.write_rules(now);
        }
        self.list_is_late = self.list_comes_until().is_some_and(|until| until <= now);
        if let Some((_, why)) = self.out_of_reach.take_if(|(since, _)| now - *since >= policy::OUT_OF_REACH) {
            self.problem("tracker", Some(why));
        }
        if self.server_said.take_if(|until| *until <= now).is_some() {
            self.problem(NEW_SERVER, None);
        }
        self.rest();
        self.look_for_news(now);
        self.say_limits(now);
        self.play(now);
        self.forget_old(now);
        self.keep();
        self.say_problems();
    }

    /// When something is due next.
    pub fn next(&self, at: Now) -> Option<Time> {
        let now = at.steady;
        // What is due at a time of day, by the steady clock.
        let steady = |time: Time| time - at.wall + at.steady;
        let mut due: Vec<Time> = self.maybe.iter().map(|(at, _)| *at).collect();
        due.extend(self.looks.values().map(|look| look.asked + policy::LOOK));
        if self.connected {
            due.extend(self.letters.values().filter_map(|letter| match letter {
                Letter::Looks => None,
                Letter::Sent { at, .. } => Some(at + policy::TELL),
                Letter::Waits { until } => Some(*until),
            }));
            if !self.rests {
                due.extend(self.limits.asked.map(|(_, at)| at + policy::LIMITS_EVERY));
                let versions = self.looked_for_versions.filter(|_| self.settings.look_for_updates);
                due.extend(versions.map(|at| at + policy::VERSIONS_EVERY));
            }
        }
        due.extend(self.limits.whole.filter(|_| !self.limits.wanted.is_empty()));
        due.extend(self.saving.values().flatten().filter(|at| **at > now));
        due.extend(self.rules_again);
        due.extend(self.server_said);
        due.extend(
            self.phones.values().filter_map(|tried| if let Try::Failed(_, at) = tried { Some(*at) } else { None }),
        );
        due.extend(self.memory.now.phones.values().filter_map(Pairing::until).map(steady));
        if !self.windows.is_empty() {
            due.push(self.alive.map_or(now, |last| last + policy::ALIVE));
        }
        due.extend(self.list_comes_until().filter(|until| *until > now));
        due.extend(self.looked_up.values().map(|at| at + policy::LOOK).filter(|until| *until > now));
        due.extend(self.out_of_reach.as_ref().map(|(since, _)| since + policy::OUT_OF_REACH));
        due.extend(self.unclear().map(|at| steady(at + policy::UNCLEAR)).filter(|at| *at > now));
        due.extend(self.reminders().map(|(_, reminder)| steady(reminder.at)).filter(|at| *at > now));
        due.extend(self.reminding.values().filter_map(|asked| asked.again).filter(|at| *at > now));
        for (_, reset) in self.resets() {
            due.extend(
                policy::BEFORE_A_RESET_ENDS
                    .map(|(before, _)| steady(reset.until - before))
                    .iter()
                    .filter(|at| **at > now),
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

    /// Remembers what is wrong with `part`. The windows are told at the end of each [`Self::tick`].
    fn problem(&mut self, part: &'static str, why: Option<String>) {
        if self.problems.get(part) == why.as_ref() {
            return;
        }
        match why {
            Some(why) => {
                eprintln!("{why}");
                self.problems.insert(part, why);
            }
            None => drop(self.problems.remove(part)),
        }
    }

    /// All that is wrong now, in words for the user.
    fn all_problems(&self) -> Vec<Problem> {
        let known = &self.memory.now;
        let asked = known.held.values().filter(|held| !held.stopped).map(|held| &held.notice.text);
        let lost = known.lost.iter().map(|lost| &lost.what);
        let unclear = self.unclear().filter(|at| self.wall - at >= policy::UNCLEAR).count();
        let unclear = (unclear > 0).then(|| {
            let letters = if unclear == 1 {
                "One message to an agent has".into()
            } else {
                format!("{unclear} messages to agents have")
            };
            format!(
                "{letters} had no clear answer for more than ten minutes, and may not have arrived. The app \
                 keeps trying."
            )
        });
        let unsent = self.memory.now.waiting.iter().filter(|waiting| waiting.sent.is_none()).count();
        let unlisted = (self.list_is_late && unsent > 0).then(|| {
            let letters = if unsent == 1 {
                "One message to an agent waits".into()
            } else {
                format!("{unsent} messages to agents wait")
            };
            format!("{letters}, because the app doesn't know yet which conversations there are.")
        });
        // What isn't there can't be reached either.
        let there = |part: &str| match part {
            "harness" => !self.problems.contains_key(NO_SERVER),
            "tracker" => !self.problems.contains_key(TRACKER),
            _ => true,
        };
        let parts =
            self.problems.iter().filter(|(part, _)| there(part)).map(|(part, words)| (about(part), words.clone()));
        let asked = asked.map(|words| (About::Held, words.clone()));
        let letters = lost.cloned().chain(unclear).chain(unlisted).map(|words| (About::Letters, words));
        parts.chain(asked).chain(letters).map(|(about, words)| Problem { about, words }).collect()
    }

    /// When each letter was sent the first time that nobody has confirmed yet.
    fn unclear(&self) -> impl Iterator<Item = Time> {
        self.memory.now.waiting.iter().filter_map(|waiting| waiting.sent)
    }

    fn say_problems(&mut self) {
        let problems = self.all_problems();
        if problems != self.told_problems {
            self.told_problems.clone_from(&problems);
            for what in in_both_ways(problems) {
                self.tell_windows(&what);
            }
        }
    }

    /// Lets go of what nobody needs any more.
    fn forget_old(&mut self, now: Time) {
        let wall = self.wall;
        // One that couldn't be found may be there another time.
        self.looked_up.retain(|_, at| now - *at < policy::UNCLEAR);
        let known = self.known();
        known.lost.retain(|lost| wall - lost.at < policy::LOST);
        known.talks.retain(|talk| wall - talk.at < policy::TALK_WITHIN);
        // Who was stopped may go on after anything newer than that.
        let stopped = known.held.values().map(|held| held.since).min().unwrap_or(wall);
        known.acted.retain(|_, at| wall - *at < policy::TALK_WITHIN || *at > stopped);
        known.shown.retain(|_, shown| wall - shown.at < policy::REMEMBER);
        known.settled_phones.retain(|_, at| wall - *at < policy::SETTLED);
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
            tracker::News::All { history, revision, mut records } => {
                self.problem("tracker", None);
                self.out_of_reach = None;
                self.tracked = true;
                self.problem("record", self.unreadable.values().next().cloned());
                self.take_in(Written::All(records.clone()), now);
                // What is gone was removed while nobody listened.
                let there: HashSet<&str> = records.iter().map(|record| &*record.id).collect();
                let waiting = self.memory.now.waiting.iter().map(|waiting| waiting.record.id.clone());
                let gone: Vec<String> = waiting.filter(|id| !there.contains(&**id)).collect();
                gone.iter().for_each(|id| self.forget(id));
                let known = self.memory.now.clone();
                let replaced = !known.history.is_empty() && known.history != history;
                if replaced || revision < known.seen {
                    self.log(format!(
                        "The tracker's records were replaced. They are at change {revision}, and {} was seen before.",
                        known.seen
                    ));
                    // Its records are old, so none of them is news.
                    self.known().seen = revision;
                }
                self.known().history = history;
                records.sort_by_key(|record| record.revision);
                for record in records {
                    self.take_record(record, now);
                }
                self.known().seen = self.memory.now.seen.max(revision);
                self.take_back_answered();
                self.tell_questions(now);
                self.saving.clear();
                self.write_rules(now);
            }
            tracker::News::Changed { revision, id, record } => {
                self.saving.remove(&id);
                self.known().unsaved.remove(&id);
                if self.unreadable.remove(&id).is_some() {
                    self.problem("record", self.unreadable.values().next().cloned());
                }
                match record {
                    Some(record) => {
                        self.take_in(Written::Record(record.clone()), now);
                        self.take_record(*record, now);
                    }
                    None => {
                        self.take_in(Written::Removed { id: id.clone(), revision }, now);
                        self.forget(&id);
                    }
                }
                self.known().seen = self.memory.now.seen.max(revision);
                self.take_back_answered();
                self.tell_questions(now);
                self.write_rules(now);
            }
            tracker::News::Offline(why) => {
                // The next list tells of them again.
                self.unreadable.clear();
                self.tracked = false;
                if self.problems.contains_key("tracker") {
                    self.problem("tracker", Some(why));
                } else {
                    let since = self.out_of_reach.as_ref().map_or(now, |(since, _)| *since);
                    self.out_of_reach = Some((since, why));
                }
            }
            tracker::News::Unreadable { id, why } => {
                self.problem("record", Some(why.clone()));
                self.unreadable.insert(id, why);
            }
            // The change itself comes too.
            tracker::News::Saved(id) => drop(self.known().unsaved.remove(&id)),
            tracker::News::NotSaved { id, why, again } => {
                self.log(format!("{id} couldn't be saved: {why}"));
                if again {
                    self.saving.insert(id, Some(now + policy::SAVE_AGAIN));
                } else {
                    // A reminder waits until the tracker says something new of it, or for the next list.
                    self.known().unsaved.remove(&id);
                }
            }
        }
    }

    /// Asks what the models in a duel are called, so that no notification says it. The rest of what the filter wants is for
    /// those who show conversations.
    fn ask_for_names(&mut self) {
        for command in self.blind.commands() {
            if matches!(command, Command::Catalog { .. }) {
                self.outside.agents.send(command);
            }
        }
    }

    /// Takes in what the tracker has, as far as it may be told.
    fn take_in(&mut self, update: Written, now: Time) {
        let (told, said) = self.blind.hear_tracker(update);
        told.into_iter().for_each(|update| self.records.apply(update));
        said.into_iter().for_each(|update| self.take(update, now));
        self.ask_for_names();
    }

    /// Takes in a record that is new or changed, unless it was taken in before.
    fn take_record(&mut self, record: Record, now: Time) {
        if record.revision <= self.memory.now.seen {
            return;
        }
        self.known().seen = record.revision;
        if let Some(to) = letters::to(&record) {
            // What it said before needn't be told any more.
            self.forget(&record.id);
            if let (To::Session(session), Author::User) = (to, &record.made.by) {
                self.acts(session, self.wall);
            }
            let history = self.memory.now.history.clone();
            match letters::wrong(&record) {
                None => self.known().waiting.push(Waiting { record, history, to: None, sent: None }),
                Some(why) if record.made.by == Author::User => self.lose(&record, None, why, now),
                Some(why) => self.log(format!("The {} {} isn't told: {why}.", record.content.kind(), record.id)),
            }
        } else if let Content::Event(event) = &record.content
            && self.wall - event.at < policy::STALE
            // The user knows what they did, and was told of this program's own already.
            && ![Author::User, Author::Program(NAME.into())].contains(&record.made.by)
        {
            self.tell_event(&record.id, event, false, now);
        }
    }

    /// Writes the rules down when they changed, in the order that they were made. From then on every agent that they are for
    /// gets them with its next request.
    fn write_rules(&mut self, now: Time) {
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
        self.rules_again = done.is_err().then_some(now + policy::SAVE_AGAIN);
        self.problem("rules", done.err());
    }

    fn tell_tracker(&mut self, why: Option<&str>, now: Time) {
        const KEY: &str = "tracker";
        let Some(why) = why else { return self.take_back(|notice| notice.key == KEY) };
        if self.memory.now.shown.contains_key(KEY) {
            return;
        }
        let notice = Notice {
            key: KEY.into(),
            kind: Kind::Failure,
            title: "Tasks, reactions and reminders don't work right now".into(),
            text: why.to_owned(),
            text_when_locked: String::new(),
            opens: Opens::Home,
            session: None,
            home: None,
            choices: Vec::new(),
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
        self.known().waiting.retain(|waiting| waiting.record.id != id || sent.contains(&key(&waiting.record)));
        self.letters.retain(|key, letter| key.0 != id || matches!(letter, Letter::Sent { .. }));
    }

    /// The reminders that the user hasn't ticked off, by the ids of their records.
    fn reminders(&self) -> impl Iterator<Item = (&str, &Reminder)> {
        self.records.iter().filter_map(|record| match &record.content {
            Content::Reminder(reminder) if !reminder.done => Some((&*record.id, reminder)),
            _ => None,
        })
    }

    // Telling agents

    /// Sends the letters that can go now. Those to one session go one after the other, in their order.
    fn deliver(&mut self, now: Time) {
        if !self.connected {
            return;
        }
        self.say_dropped();
        let mut busy = HashSet::new();
        for waiting in self.memory.now.waiting.clone() {
            let record = &waiting.record;
            let Some(to) = self.address(&waiting) else {
                // Until all conversations are known, the right one may be missing.
                if self.listed {
                    let what = record.content.kind();
                    self.log(format!("The {what} {} waits until its project has a coordinator.", record.id));
                }
                continue;
            };
            if record.made.by == Author::Agent(to.clone()) {
                // The coordinator wrote to its own channel.
                self.known().waiting.retain(|waiting| key(&waiting.record) != key(record));
                continue;
            }
            let state = self.letters.get(&key(record));
            // One that was sent counts already. Those that are held back don't hold up others.
            if state.is_none() && waiting.to.is_none() && !self.may_talk(record, &to, now) {
                self.keep_some(record, &to);
                continue;
            }
            if !busy.insert(to.clone()) {
                continue;
            }
            let ready = match self.letters.get(&key(record)) {
                None => true,
                Some(Letter::Looks) => false,
                Some(Letter::Sent { at, .. }) => now - at >= policy::TELL,
                Some(Letter::Waits { until }) => now >= *until,
            };
            if !ready {
                continue;
            }
            let untried = !self.letters.contains_key(&key(record));
            let on = letters::about(record).cloned();
            match on.map(|on| (self.is_there(&on.session, now), on)) {
                Some((Found::Yes, on)) => {
                    self.letters.insert(key(record), Letter::Looks);
                    self.look(&on.session, Why::Letter(key(record)), now);
                }
                // Without the conversation the message can't be looked up.
                Some((Found::Soon, _)) if untried => {}
                _ => self.send(&waiting, to, None, now),
            }
        }
    }

    /// Whether the harness told of `session`. One that isn't on its list is asked for once.
    fn is_there(&mut self, session: &str, now: Time) -> Found {
        if self.store.session(session).is_some() {
            return Found::Yes;
        }
        let until = match (self.list_comes_until(), self.looked_up.get(session)) {
            (Some(until), _) => until,
            _ if self.store.is_gone(session) => return Found::No,
            (None, Some(at)) => at + policy::LOOK,
            (None, None) => {
                self.outside.agents.send(Command::LookUp { session: session.to_owned() });
                self.looked_up.insert(session.to_owned(), now);
                now + policy::LOOK
            }
        };
        if now < until { Found::Soon } else { Found::No }
    }

    /// Until when the first list of conversations is waited for. `None` when it is here.
    fn list_comes_until(&self) -> Option<Time> {
        self.first.filter(|_| !self.listed).map(|first| first + policy::LOOK)
    }

    /// The session that gets it. `None` while a project has no main channel, or while that isn't known.
    fn address(&self, waiting: &Waiting) -> Option<String> {
        if waiting.to.is_some() {
            return waiting.to.clone();
        }
        match letters::to(&waiting.record).expect("only records for an agent wait") {
            To::Session(session) => Some(session.to_owned()),
            To::Project(project) => {
                let Content::Project(project) = &self.records.get(project)?.content else { return None };
                let coordinator = self.store.coordinator(&project.directory).filter(|_| self.listed);
                coordinator.map(|session| session.id.clone())
            }
        }
    }

    // Agents that write to each other

    /// Whether the agent that wrote `record` may start `to` with it now. When it wrote too much, the user is asked, and the
    /// letter waits.
    fn may_talk(&mut self, record: &Record, to: &str, now: Time) -> bool {
        let Author::Agent(from) = record.made.by.clone() else { return true };
        if matches!(record.content, Content::Reply(_)) {
            // It starts nobody.
            return true;
        }
        let mut two = [from.clone(), to.to_owned()];
        two.sort();
        let pair = (between(&from, to), policy::TALK_BETWEEN_TWO, two.to_vec());
        let one = (from_one(&from), policy::TALK_FROM_ONE, vec![from]);
        [pair, one].into_iter().all(|(name, most, sessions)| self.may_go_on(&name, most, &sessions, record, now))
    }

    fn may_go_on(&mut self, name: &str, most: usize, sessions: &[String], record: &Record, now: Time) -> bool {
        let held = self.memory.now.held.get(name).cloned();
        if held.is_none() && self.count(sessions) < most {
            return true;
        }
        if !self.listed {
            // What the user did there can't be known yet, so nothing is decided: not to ask, to drop it, nor to let it go.
            return false;
        }
        // The user may have written something there. That is known once the messages were read, after the last run ended
        // for one that is held already, and just now for one that would be.
        let mut unknown = false;
        for session in sessions {
            let looked = self.asked_for_user.get(session).is_some_and(|at| held.is_some() || now - at < policy::LOOKED);
            if looked {
                continue;
            }
            match self.is_there(session, now) {
                Found::No => continue,
                Found::Soon => {
                    unknown = true;
                    continue;
                }
                Found::Yes => unknown = true,
            }
            if !self.looks.get(session).is_some_and(|look| look.whys.contains(&Why::User)) {
                self.look(session, Why::User, now);
            }
        }
        if unknown {
            return false;
        }
        let acted = sessions.iter().filter_map(|session| self.memory.now.acted.get(session)).max().copied();
        match held {
            None if self.count(sessions) < most => true,
            None => {
                self.hold(name, most, sessions, now);
                false
            }
            Some(held) if acted.is_some_and(|at| at > held.since) => {
                self.let_go(name);
                true
            }
            Some(held) if held.stopped => {
                self.log(format!(
                    "The {} {} isn't told, because the user stopped these agents.",
                    record.content.kind(),
                    record.id
                ));
                let gone = key(record);
                self.known().waiting.retain(|waiting| key(&waiting.record) != gone);
                false
            }
            Some(_) => false,
        }
    }

    /// How many letters these agents started each other with, or the one agent any other, since the user did something there.
    fn count(&self, sessions: &[String]) -> usize {
        let since = sessions
            .iter()
            .filter_map(|session| self.memory.now.acted.get(session))
            .max()
            .copied()
            .unwrap_or(Time::MIN);
        let ours = |talk: &&Talk| match sessions {
            [from] => talk.from == *from,
            both => both.contains(&talk.from) && both.contains(&talk.to),
        };
        let recent = |talk: &&Talk| talk.at >= since && self.wall - talk.at < policy::TALK_WITHIN;
        self.memory.now.talks.iter().filter(ours).filter(recent).count()
    }

    /// The user did something in `session` at the time `at`.
    fn acts(&mut self, session: &str, at: Time) {
        let known = self.known().acted.entry(session.to_owned()).or_insert(at);
        *known = at.max(*known);
    }

    /// A letter that is held back is kept, unless there are many already. Then it is only counted.
    fn keep_some(&mut self, record: &Record, to: &str) {
        let Author::Agent(from) = record.made.by.clone() else { unreachable!("only agents are held back") };
        let ours = |waiting: &&Waiting| {
            waiting.record.made.by == record.made.by && self.address(waiting).as_deref() == Some(to)
        };
        let before = self.memory.now.waiting.iter().filter(ours);
        if before.take_while(|waiting| key(&waiting.record) != key(record)).count() < policy::HELD {
            return;
        }
        let gone = key(record);
        let known = self.known();
        known.waiting.retain(|waiting| key(&waiting.record) != gone);
        match known.dropped.iter_mut().find(|dropped| dropped.from == from && dropped.to == to) {
            Some(dropped) => dropped.count += 1,
            None => known.dropped.push(Dropped { from, to: to.to_owned(), count: 1 }),
        }
    }

    /// Those who may go on hear how many letters weren't kept. That is decided when the ones that were have arrived: as long
    /// as one of them waits, nobody has let these agents go on.
    fn say_dropped(&mut self) {
        let waits = |dropped: &Dropped| {
            self.memory.now.waiting.iter().any(|waiting| {
                waiting.record.made.by == Author::Agent(dropped.from.clone())
                    && self.address(waiting).as_deref() == Some(&dropped.to)
            })
        };
        let (still, free): (Vec<_>, Vec<_>) = self.memory.now.dropped.iter().cloned().partition(waits);
        if free.is_empty() {
            return;
        }
        self.known().dropped = still;
        for Dropped { from, to, count } in free {
            let these = if count == 1 { "One more message".into() } else { format!("{count} more messages") };
            let text = format!(
                "{these} from the agent {from} didn't reach you, because there were too many. What was written is in the \
                 tracker, as records of the kind \"post\", \"forward\" or \"reaction\"."
            );
            let content = Content::Post(Post { to: Address::Session(to), text });
            let by = Mark { by: Author::Program(NAME.into()), at: self.wall };
            // No record of the tracker, but told in the same way.
            let id = types::tracker::new_id(&content);
            let record = Record { id, revision: 0, changed_from: Some(0), made: by.clone(), changed: by, content };
            let history = self.memory.now.history.clone();
            self.known().waiting.push(Waiting { record, history, to: None, sent: None });
        }
    }

    fn hold(&mut self, name: &str, most: usize, sessions: &[String], now: Time) {
        let title = |session: &String| match self.store.session(session) {
            Some(session) if !session.title.is_empty() => format!("\"{}\"", title(session)),
            _ => session.clone(),
        };
        let text = match sessions {
            [from] => {
                format!(
                    "{} set other agents to work {most} times within an hour, without a word from you.",
                    title(from)
                )
            }
            both => {
                let both = both.iter().map(title).collect::<Vec<_>>().join(" and ");
                format!("{both} set each other to work {most} times within an hour, without a word from you.")
            }
        };
        let choice = |id: &str, label: &str| Choice { id: id.into(), label: label.into() };
        let notice = Notice {
            key: format!("talk {name}"),
            kind: Kind::Question,
            title: "Agents write to each other a lot".into(),
            text_when_locked: text.clone(),
            text,
            opens: Opens::Session(sessions[0].clone()),
            session: None,
            home: self.home(&sessions[0]),
            choices: vec![choice(GO_ON, "Let them continue"), choice(STOP, "Stop them")],
        };
        eprintln!("{} Their next letters wait for the user.", notice.text);
        let held = Held { since: self.wall, stopped: false, notice: notice.clone() };
        self.known().held.insert(name.to_owned(), held);
        self.ask(notice, now);
    }

    /// Whatever the settings say, every window has the question with its buttons, because the agents wait for the answer.
    fn ask(&mut self, notice: Notice, now: Time) {
        let way = self.notify(notice.clone(), now);
        let has_it = |window: &Window| way == Some(Way::Window) && window.focused;
        let others = self.windows.iter().filter(|(_, window)| !has_it(window)).map(|(who, _)| *who);
        for who in others.collect::<Vec<_>>() {
            self.outside.windows.tell(who, &Told::Note(notice.clone()));
        }
    }

    fn let_go(&mut self, name: &str) {
        let Some(held) = self.known().held.remove(name) else { return };
        self.asks_no_more(held.notice.key);
    }

    fn asks_no_more(&mut self, key: String) {
        // It is in the windows also when it wasn't shown as a notification.
        self.known().shown.remove(&key);
        self.outside.desktop.close(&key);
        self.tell_windows(&Told::NoteGone(key));
    }

    /// The team says what became of OpenCode's server. People don't know that name, nor that there is a server.
    fn hear_server(&mut self, server: Server, now: Time) {
        let none = match server {
            Server::Ended => Some(
                "Agents can't work right now, because the part of the app that runs them stopped. It is started again.",
            ),
            Server::Back => None,
            Server::GivenUp => {
                Some("Agents can't work, because the part of the app that runs them stopped several times.")
            }
            Server::Fails => {
                Some("Agents can't work, because the part of the app that runs them stopped and doesn't start again.")
            }
        };
        let new = (server == Server::Back).then_some(
            "What agents did a moment ago was cut off, because the part of the app that runs them stopped. It was \
             started again.",
        );
        self.server_said = new.map(|_| now + policy::SERVER_SAID);
        self.problem(NO_SERVER, none.map(Into::into));
        self.problem(NEW_SERVER, new.map(Into::into));
        if self.given_up.take().is_some() {
            self.asks_no_more(NO_SERVER.into());
        }
        if let (Server::GivenUp | Server::Fails, Some(words)) = (server, none) {
            let choice = |id: &str, label: &str| Choice { id: id.into(), label: label.into() };
            let notice = Notice {
                key: NO_SERVER.into(),
                kind: Kind::Failure,
                title: "The agents can't work".into(),
                text: words.into(),
                text_when_locked: words.into(),
                opens: Opens::Home,
                session: None,
                home: None,
                choices: vec![choice(AGAIN, "Try again"), choice(WHY, "More")],
            };
            self.given_up = Some(notice.clone());
            self.ask(notice, now);
        }
    }

    /// The user answered a notice that offered choices.
    fn chosen(&mut self, key: &str, choice: &str) {
        if let Some(id) = self.memory.now.phones.keys().find(|id| phones::key(id) == key).cloned() {
            return self.chosen_for_phone(&id, choice);
        }
        if key == NO_SERVER {
            // The note stays until the team says that it tries. Whoever has seen why can still choose that.
            let asked = self.outside.windows.server(choice == WHY);
            if let Some(notice) = self.given_up.clone().filter(|_| choice == WHY || asked.is_err()) {
                self.tell_windows(&Told::Note(notice));
            }
            return self.problem("window", asked.err());
        }
        let Some((name, held)) = self.memory.now.held.iter().find(|(_, held)| held.notice.key == key) else { return };
        let (name, mut held) = (name.clone(), held.clone());
        match choice {
            GO_ON => {
                // The answer is something from the user: from here on it is counted anew.
                let sessions: Vec<String> = name.split(' ').skip(1).map(str::to_owned).collect();
                for session in sessions {
                    self.acts(&session, self.wall);
                }
                self.let_go(&name);
            }
            STOP => {
                self.let_go(&name);
                (held.stopped, held.since) = (true, self.wall);
                self.known()
                    .dropped
                    .retain(|dropped| between(&dropped.from, &dropped.to) != name && from_one(&dropped.from) != name);
                self.known().held.insert(name, held);
            }
            other => self.log(format!("There is no choice {other} for {key}.")),
        }
    }

    // Phones

    /// A phone was paired. Whoever says it hears that it is kept only when it is, and says it again until then.
    fn paired(&mut self, who: Who, id: &str, phone: Pairing, now: Time) {
        let known = &self.memory.now;
        if !known.phones.contains_key(id) && !known.settled_phones.contains_key(id) {
            self.known().phones.insert(id.to_owned(), phone);
            self.tell_of_phone(id, now);
            // The settings decide about the sound, and about nothing else here.
            if let Some(sound) = notices::sound(&self.phone_notice(id), &self.settings, Looking::default()) {
                self.cue(sound, now);
            }
        }
        self.keep();
        if !self.problems.contains_key("memory") {
            self.outside.windows.tell(who, &Told::Paired(id.to_owned()));
        }
    }

    fn phone_notice(&self, id: &str) -> Notice {
        let trouble = match self.phones.get(id) {
            Some(Try::Failed(why, _) | Try::Asked(_, Some(why))) => Some(&**why),
            _ => None,
        };
        self.memory.now.phones[id].notice(id, trouble, self.problems.get("memory").map(String::as_str))
    }

    /// In every window and by the desktop, whatever the settings say: a command of an agent could have paired it.
    fn tell_of_phone(&mut self, id: &str, now: Time) {
        let notice = self.phone_notice(id);
        // The same again would come back to a user who closed it.
        if self.phones_shown.iter().flatten().any(|(shown, (last, _))| shown == id && *last == notice) {
            return;
        }
        self.show_phone(id, &notice, now);
        self.tell_windows(&Told::Note(notice));
    }

    fn show_phone(&mut self, id: &str, notice: &Notice, now: Time) {
        self.outside.desktop.show(&notice.key, &notice.title, &notice.text, &notice.choices);
        self.phones_shown.get_or_insert_default().insert(id.to_owned(), (notice.clone(), now));
    }

    fn chosen_for_phone(&mut self, id: &str, choice: &str) {
        let stage = match (self.memory.now.phones[id].stage, choice) {
            // "Remove it" may come from an older note. It is passed on then too, because it does no harm.
            (Stage::Ended | Stage::Over, phones::KEEP | phones::SEEN) => return self.forget_phone(id),
            // What was removed isn't let in by an older note.
            (Stage::Asks | Stage::Keeps, phones::KEEP) => Stage::Keeps,
            (_, phones::REMOVE) => Stage::Removes,
            (_, other) => return self.log(format!("There is no choice {other} for a phone now.")),
        };
        self.known().phones.get_mut(id).expect("it was just there").stage = stage;
        // What is asked already is waited for. The next tick asks what is wanted by then.
        if let Some(Try::Failed(..)) = self.phones.get(id) {
            self.phones.remove(id);
        }
        // It is answered. When that doesn't get through, the user is told in all places again.
        self.phones_shown.get_or_insert_default().remove(id);
        self.outside.desktop.close(&phones::key(id));
    }

    fn hear_phones(&mut self, what: phones::Asked, done: phones::Done, now: Time) {
        let (phones::Asked::Keep(id) | phones::Asked::Remove(id)) = &what;
        let Some(Try::Asked(before, _)) = self.phones.remove(id) else { return };
        let Some(phone) = self.known().phones.get_mut(id) else { return };
        // Also when the user changed their mind meanwhile: then the next tick asks for that, and what it says has to be true.
        match (&what, &done) {
            (phones::Asked::Keep(_), Ok(true)) => phone.access = Access::Yes,
            (phones::Asked::Keep(_), Ok(false)) => phone.access = Access::No,
            (_, Err(failed)) if failed.unheard => phone.access = before,
            _ => {}
        }
        match (&what, phone.stage, done) {
            (phones::Asked::Keep(_), Stage::Keeps, Ok(true)) | (phones::Asked::Remove(_), Stage::Removes, Ok(_)) => {
                self.forget_phone(id);
            }
            (phones::Asked::Keep(_), Stage::Keeps, Ok(false)) => {
                phone.stage = Stage::Over;
                self.tell_of_phone(id, now);
            }
            (phones::Asked::Keep(_), Stage::Keeps, Err(failed))
            | (phones::Asked::Remove(_), Stage::Removes, Err(failed)) => self.phone_failed(id, failed.why, now),
            _ => {}
        }
    }

    fn phone_failed(&mut self, id: &str, why: String, now: Time) {
        self.log(format!("What you said about a phone didn't get through: {why}"));
        self.phones.insert(id.to_owned(), Try::Failed(why, now + policy::SAVE_AGAIN));
        self.tell_of_phone(id, now);
    }

    /// Before a phone is let in, that it may be is written down: killed after this, the user must not be told that it
    /// isn't. Without that nobody is asked to let it in.
    fn may_come_in(&mut self, id: &str) -> Result<(), String> {
        let phone = self.known().phones.get_mut(id).expect("it was just there");
        let before = phone.access;
        if before == Access::No {
            phone.access = Access::Maybe;
        }
        self.keep();
        let Some(why) = self.problems.get("memory").cloned() else { return Ok(()) };
        self.known().phones.get_mut(id).expect("it was just there").access = before;
        Err(format!("Your answer can't be written down, so it isn't passed on. {why}"))
    }

    fn forget_phone(&mut self, id: &str) {
        let wall = self.wall;
        self.known().phones.remove(id);
        self.known().settled_phones.insert(id.to_owned(), wall);
        self.phones.remove(id);
        self.phones_shown.get_or_insert_default().remove(id);
        let key = phones::key(id);
        self.outside.desktop.close(&key);
        self.tell_windows(&Told::NoteGone(key));
    }

    fn look_after_phones(&mut self, now: Time) {
        let ids: Vec<String> = self.memory.now.phones.keys().cloned().collect();
        let started = self.phones_shown.is_none();
        for id in ids {
            let wall = self.wall;
            let phone = self.known().phones.get_mut(&id).expect("only this function goes on here");
            let ended = phone.end(wall);
            let stage = phone.stage;
            let before = phone.access;
            if ended || started && !matches!(stage, Stage::Ended | Stage::Over) {
                self.tell_of_phone(&id, now);
            }
            let waits = match self.phones.get(&id) {
                Some(Try::Asked(..)) => true,
                Some(Try::Failed(_, at)) => *at > now,
                None => false,
            };
            let ask = match stage {
                Stage::Keeps => phones::Asked::Keep(id.clone()),
                Stage::Removes => phones::Asked::Remove(id.clone()),
                Stage::Asks | Stage::Ended | Stage::Over => continue,
            };
            if waits {
                continue;
            }
            if stage == Stage::Keeps
                && let Err(why) = self.may_come_in(&id)
            {
                self.phone_failed(&id, why, now);
                continue;
            }
            // Killed after this, a phone that the user said no to must not be let in by the yes before. It is sent also when
            // that can't be written down.
            self.keep();
            let last = match self.phones.remove(&id) {
                Some(Try::Failed(why, _)) => Some(why),
                _ => None,
            };
            let first = last.is_none();
            self.phones.insert(id.clone(), Try::Asked(before, last));
            if first {
                // What the windows said until now may not be true any more.
                self.tell_windows(&Told::Note(self.phone_notice(&id)));
            }
            self.outside.phones.ask(ask);
        }
        self.phones_shown.get_or_insert_default();
    }

    // Sending

    fn send(&mut self, waiting: &Waiting, to: String, quote: Option<&Quote>, now: Time) {
        let record = &waiting.record;
        let title = match &record.made.by {
            Author::Agent(id) => self.store.session(id).map(|session| session.title.clone()),
            _ => None,
        };
        let letters::Letter { id, text, label, wake } =
            letters::write(record, &waiting.history, quote, title.as_deref());
        let wall = self.wall;
        for known in self.known().waiting.iter_mut().filter(|known| key(&known.record) == key(record)) {
            known.to = Some(to.clone());
            known.sent.get_or_insert(wall);
        }
        if let Author::Agent(from) = &record.made.by
            && wake
            && !self.memory.now.talks.iter().any(|talk| talk.letter == id)
        {
            let talk = Talk { letter: id.clone(), from: from.clone(), to: to.clone(), at: self.wall };
            self.known().talks.push(talk);
        }
        if waiting.to.is_none() && matches!(letters::to(record), Some(To::Project(_))) {
            // Killed after this, the next try has to go to the same conversation, also when another one is the latest then.
            self.keep();
        }
        let ticket = self.outside.agents.send(Command::Tell { session: to, id, text, label: Some(label), wake });
        self.letters.insert(key(record), Letter::Sent { ticket, at: now });
    }

    /// The letter arrived, or never will.
    fn done(&mut self, letter: &Key) {
        self.letters.remove(letter);
        self.tries.remove(letter);
        self.known().waiting.retain(|waiting| key(&waiting.record) != *letter);
    }

    fn refused(&mut self, letter: Key, why: &Refusal, now: Time) {
        let (tries, refusals) = self.tries.entry(letter.clone()).or_default();
        *tries += 1;
        // Without an answer it may have arrived. Sending it again is safe, because its id is the same.
        let last = match why {
            Refusal::Unsure(_) => false,
            Refusal::NotSupported(_) => true,
            // Only a rewind can overwrite files, only an approval be outdated, and a letter names no file or repository.
            Refusal::Failed(_)
            | Refusal::NoFile { .. }
            | Refusal::NoRepository(_)
            | Refusal::Changed(_)
            | Refusal::Overwrites { .. }
            | Refusal::Outdated { .. } => {
                *refusals += 1;
                *refusals >= policy::TRIES
            }
        };
        if !last {
            let (first, most) = policy::AGAIN;
            let wait = (first << (*tries - 1).min(16)).min(most);
            self.letters.insert(letter, Letter::Waits { until: now + wait });
            return;
        }
        let waiting = self.memory.now.waiting.iter().find(|waiting| key(&waiting.record) == letter).cloned();
        self.done(&letter);
        if let Some(waiting) = waiting {
            let to = self.address(&waiting);
            self.lose(&waiting.record, to, why.words(), now);
        }
    }

    /// Gives up a letter. That is always said, whatever the settings are: to every window, in the timeline and in the log.
    fn lose(&mut self, record: &Record, to: Option<String>, why: &str, now: Time) {
        let what = match record.content {
            Content::Reaction(_) => "A reaction",
            Content::Reply(_) => "What a reply belongs to",
            Content::Edit(_) => "A correction",
            Content::Forward(_) => "A forwarded message",
            _ => "A message between agents",
        };
        let session = to.or_else(|| match letters::to(record) {
            Some(To::Session(session)) => Some(session.to_owned()),
            _ => None,
        });
        let title_of = session.as_deref().and_then(|session| self.store.session(session)).map(title);
        let place = title_of.map_or_else(String::new, |title| format!(" of \"{title}\""));
        let (title, why) = (format!("{what} didn't reach the agent"), shorten(&line(why), policy::BODY));
        let said = format!("{what} didn't reach the agent{place}: {why}");
        eprintln!("{said} ({})", record.id);
        let home = session.as_deref().and_then(|session| self.home(session));
        let project = match letters::to(record) {
            Some(To::Project(project)) => self.records.get(project),
            _ => home.as_deref().and_then(|home| self.records.project_at(home)),
        };
        let opens = match (record.content.on(), &session) {
            (Some(on), _) => Opens::Message(on.clone()),
            (None, Some(session)) => Opens::Session(session.clone()),
            (None, None) => Opens::Home,
        };
        if let Some(project) = project.map(|project| project.id.clone()) {
            let leads_to = match &opens {
                Opens::Message(message) => Some(LeadsTo::Message(message.clone())),
                Opens::Session(session) => Some(LeadsTo::Session(session.clone())),
                Opens::Home | Opens::Usage => None,
            };
            let (who, what, at) = (Author::Program(NAME.into()), Happened::Failed, self.wall);
            let event =
                Event { project, task: None, who, what, text: said.clone(), why: None, asks: None, leads_to, at };
            // The same after a kill.
            let id: String = letters::id(record, "").chars().filter(char::is_ascii_alphanumeric).collect();
            self.known().unsaved.insert(format!("event_{id}"), Content::Event(event));
        }
        let at = self.wall;
        self.known().lost.push(Lost { what: said, at });
        let notice = Notice {
            key: format!("letter {}", record.id),
            kind: Kind::Failure,
            title,
            text: why,
            text_when_locked: String::new(),
            opens,
            home,
            session: None,
            choices: Vec::new(),
        };
        self.notify(notice, now);
    }

    fn save_events(&mut self, now: Time) {
        for (id, event) in self.memory.now.unsaved.clone() {
            self.save(&id, 0, event, now);
        }
    }

    /// Saves it, unless it is on its way or has to wait.
    fn save(&mut self, id: &str, revision: u64, content: Content, now: Time) {
        let waits = self.saving.get(id).is_some_and(|again| again.is_none_or(|at| at > now));
        if !waits && self.tracked {
            self.saving.insert(id.to_owned(), None);
            self.outside.tracker.save(id, revision, content);
        }
    }

    // Looking up messages

    fn look(&mut self, session: &str, why: Why, now: Time) {
        if let Some(look) = self.looks.get_mut(session) {
            look.whys.push(why);
            return;
        }
        let directory = self.store.session(session).expect("it was asked before").directory.clone();
        self.looks.insert(session.to_owned(), Look { asked: now, pages: 0, older: None, whys: vec![why] });
        match self.watched.get(session) {
            None => drop(self.outside.agents.send(Command::Open { session: session.to_owned(), directory })),
            // Its messages are here and current.
            Some(true) => self.found(session, false, now),
            Some(false) => {}
        }
    }

    /// The messages of `session` arrived, or `failed` to. Whoever can go on with them does.
    fn found(&mut self, session: &str, failed: bool, now: Time) {
        let Some(mut look) = self.looks.remove(session) else { return };
        look.older = None;
        for why in std::mem::take(&mut look.whys) {
            match &why {
                Why::Letter(letter) => {
                    let waiting = self.memory.now.waiting.iter().find(|waiting| key(&waiting.record) == *letter);
                    let Some(waiting) = waiting.cloned() else { continue };
                    let on = letters::about(&waiting.record).expect("looked up for that").message.clone();
                    let talk = self.store.talk(session);
                    let quote =
                        talk.and_then(|talk| talk.messages.iter().find(|message| message.id() == on)).and_then(quote);
                    let more = talk.is_some_and(|talk| talk.older) && look.pages < policy::PAGES;
                    let others = matches!(waiting.record.content, Content::Edit(_))
                        && quote.as_ref().is_some_and(|quote| !quote.users);
                    if quote.is_none() && more && !failed {
                        look.whys.push(why);
                    } else if others {
                        self.done(letter);
                        self.lose(&waiting.record, None, "only the author of a message can correct or delete it", now);
                    } else if let Some(to) = self.address(&waiting) {
                        self.send(&waiting, to, quote.as_ref(), now);
                    } else {
                        self.letters.remove(letter);
                    }
                }
                Why::Run(idle) => self.tell_run(session, *idle, now),
                Why::User => {
                    let messages = self.store.talk(session).map_or(&[][..], |talk| &talk.messages);
                    // Without a name it may be the user in another app. In a thread it can also be the agent that started it.
                    let thread = self.store.family.parent(session).is_some();
                    let users = |by: &By| *by == By::User || (*by == By::Unknown && !thread);
                    let written = messages.iter().rev().find_map(|message| match message {
                        Message::User(message) if users(&message.by) => message.created,
                        _ => None,
                    });
                    if let Some(at) = written {
                        self.acts(session, at.min(self.wall));
                    }
                    self.asked_for_user.insert(session.to_owned(), now);
                }
            }
        }
        if look.whys.is_empty() {
            if !self.watched.contains_key(session) {
                self.outside.agents.send(Command::Close { session: session.to_owned() });
            }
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
                if self.limits.asked.is_some_and(|(asked, _)| asked == *ticket) {
                    let why_not =
                        if self.limits.answered { &mut self.limits.missing } else { &mut self.limits.refused };
                    *why_not = Some(why.words().to_owned());
                    self.limits.whole = Some(now);
                }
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
            // An answer is something from the user. A request that only went away isn't.
            Update::Ended { request, how: Ended::Here | Ended::Elsewhere } => {
                let session = self.store.request(request).and_then(|request| request.session.clone());
                if let Some(session) = session {
                    self.acts(&session, self.wall);
                }
            }
            _ => {}
        }
        self.store.apply(update.clone());
        match update {
            Update::Connected => {
                self.connected = true;
                self.first.get_or_insert(now);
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
                self.in_window.remove(&request);
                self.take_back(|notice| notice.key == request_key(&request));
            }
            Update::Waits(Waits::Known) => {
                let waits: HashSet<String> = self.store.requests().iter().map(|request| request.id.clone()).collect();
                self.known().requests.retain(|request| waits.contains(request));
                self.take_back(|notice| {
                    notice.key.strip_prefix("request ").is_some_and(|request| !waits.contains(request))
                });
            }
            Update::Messages { session, .. } => {
                if let Some(arrived) = self.watched.get_mut(&session) {
                    *arrived = true;
                }
                self.found(&session, false, now);
            }
            Update::Older { session, .. } => self.found(&session, false, now),
            Update::MessagesFailed { session, .. } => self.found(&session, true, now),
            Update::Limits(plans) => {
                let limits = &mut self.limits;
                (limits.answered, limits.whole, limits.read) = (true, Some(now + policy::LIMITS_WHY), Some(now));
                (limits.missing, limits.refused) = (None, None);
                self.tell_windows(&Told::Limits(plans));
            }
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
        let known = self.idle.insert(id.clone(), session.idle);
        let Some(idle) = session.idle else { return };
        // Of one that is new here, only its time says whether the user knows. One that was here without it just ended,
        // whatever the clock says.
        let news = known.map_or(idle > self.memory.now.runs, |known| known != Some(idle));
        if news {
            self.asked_for_user.remove(id);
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
            Why::Letter(_) | Why::User => None,
        });
        if self.listed {
            let first_open = open.chain(looked_at).min();
            let last = self.idle.values().copied().flatten().max().unwrap_or(0);
            let line = first_open.map_or(last, |first| last.min(first - 1)).min(self.wall);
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
        let of = request.session.as_deref().and_then(|session| self.store.session(session)).map(title);
        let of = of.unwrap_or_default();
        let notice = Notice {
            key: request_key(id),
            kind: Kind::Question,
            title: format!("Needs you{}", self.place(home.as_deref())),
            text: format!("{of}\n{}", shorten(&line(&request.words()), policy::BODY)).trim().to_owned(),
            text_when_locked: of,
            opens: request.session.clone().map_or(Opens::Home, Opens::Session),
            session: request.session.clone(),
            home,
            choices: Vec::new(),
        };
        let wanted = notices::wanted(&notice, &self.settings);
        if self.notify(notice, now) == Some(Way::System) {
            self.known().requests.insert(id.to_owned());
        } else if wanted {
            self.in_window.insert(id.to_owned());
        }
    }

    /// A run ended and nothing went on. Reads its last message when there is something to tell.
    fn run_ended(&mut self, id: &str, idle: Time, now: Time) {
        let Some(session) = self.store.session(id) else { return };
        let goes_on = self.store.works(id) || self.store.working().any(|other| self.store.family.descends(other, id));
        let halted = session.halted.is_some();
        let seen = session.viewed.is_some_and(|viewed| viewed >= idle);
        // An attempt in a duel that the user has compared with the others and decided since.
        let seen = seen || types::blind::is_compared(&self.records, session);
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
        let title = self.store.session(id).map(title).unwrap_or_default();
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
            text: shorten(&line(&text), policy::BODY),
            text_when_locked: String::new(),
            opens: Opens::Session(id.to_owned()),
            session: Some(id.to_owned()),
            home,
            choices: Vec::new(),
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
        let title = title(session);
        self.known().halted.insert(id.to_owned());
        match why {
            Halt::Restart => {
                let home = self.home(id);
                let notice = Notice {
                    key: halted_key(id),
                    kind: Kind::Question,
                    title: format!("Stopped by a restart{}", self.place(home.as_deref())),
                    text_when_locked: title.clone(),
                    text: title,
                    opens: Opens::Session(id.to_owned()),
                    session: Some(id.to_owned()),
                    home,
                    choices: Vec::new(),
                };
                self.notify(notice, now);
            }
            // The user is asked once for all that it stopped: `watch_limits`.
            Halt::UsedUp(_) => {}
        }
    }

    /// Tells what is asked about tasks. The question can be there before the task says that it waits, so it isn't told as news.
    fn tell_questions(&mut self, now: Time) {
        let asked = self.records.questions().into_iter();
        let asked: BTreeMap<String, Event> =
            asked.map(|(record, event, _)| (record.id.clone(), event.clone())).collect();
        self.known().questions.retain(|id| asked.contains_key(id));
        for (id, event) in asked {
            if self.wall - event.at < policy::STALE && self.known().questions.insert(id.clone()) {
                self.tell_event(&id, &event, true, now);
            }
        }
    }

    /// `asks`: it waits for a word of the user about its task.
    fn tell_event(&mut self, id: &str, event: &Event, asks: bool, now: Time) {
        let role = event.task.as_ref().and_then(|task| self.blind.role(task));
        let task = event.task.as_ref().and_then(|task| self.task(task));
        let kind = match event.what {
            // A duel that is suggested or waits for the choice, and a question of an attempt.
            Happened::Asked if role.is_some() => Kind::Question,
            Happened::Asked if asks => Kind::Question,
            // They come all at once, and the duel says it for them.
            Happened::Finished | Happened::Failed if role == Some(Role::Attempt) => return,
            Happened::Merged => Kind::Merge,
            Happened::Finished => Kind::Finished,
            Happened::Failed => Kind::Failure,
            // Requests come from the harness, and the rest is for the timeline.
            _ => return,
        };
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
            Kind::Question => "Needs you",
            _ => "Failed",
        };
        let opens = match (&event.leads_to, &session) {
            (Some(LeadsTo::Message(message)), _) => Opens::Message(message.clone()),
            (Some(LeadsTo::Session(session)), _) | (_, Some(session)) => Opens::Session(session.clone()),
            _ => Opens::Home,
        };
        // The duel stands there, and an attempt's own conversation shows nothing yet.
        let (opens, session) = if role.is_some() { (Opens::Home, None) } else { (opens, session) };
        if kind == Kind::Failure && session.as_ref().is_some_and(|session| self.failed_before(session, now)) {
            return;
        }
        let notice = Notice {
            key: format!("{}{id}", if kind == Kind::Question && role.is_none() { QUESTION } else { EVENT }),
            kind,
            title: format!("{what}{place}"),
            text: shorten(&line(&event.text), policy::BODY),
            text_when_locked: String::new(),
            opens,
            session,
            home,
            choices: Vec::new(),
        };
        self.notify(notice, now);
    }

    /// Tells the user in the way that the settings and the windows ask for, and returns which one that was.
    fn notify(&mut self, notice: Notice, now: Time) -> Option<Way> {
        let at_window = self.at_window();
        let focused = self.windows.values().filter(|window| at_window && window.focused);
        let shows: Vec<String> = focused.flat_map(|window| window.shows.clone()).collect();
        let looking = Looking { at_window, shows: &shows };
        if let Some(sound) = notices::sound(&notice, &self.settings, looking) {
            self.cue(sound, now);
        }
        let way = notices::way(&notice, &self.settings, looking)?;
        match way {
            Way::System => {
                let hides = self.locked && !self.settings.words_when_locked;
                let text = if hides { &notice.text_when_locked } else { &notice.text };
                self.outside.desktop.show(&notice.key, &notice.title, text, &notice.choices);
            }
            Way::Window => {
                let focused = self.windows.iter().filter(|(_, window)| window.focused).map(|(who, _)| *who);
                for who in focused.collect::<Vec<_>>() {
                    self.outside.windows.tell(who, &Told::Note(notice.clone()));
                }
            }
        }
        let at = self.wall;
        self.known().shown.insert(notice.key.clone(), Shown { notice, at });
        Some(way)
    }

    /// Whether the user looks at a window. Behind a locked screen nobody does, whatever the window says.
    fn at_window(&self) -> bool {
        !self.locked && self.windows.values().any(|window| window.focused)
    }

    /// Takes the notices back that were dealt with.
    fn take_back(&mut self, which: impl Fn(&Notice) -> bool) {
        let shown = self.memory.now.shown.iter().filter(|(_, shown)| which(&shown.notice));
        for key in shown.map(|(key, _)| key.clone()).collect::<Vec<_>>() {
            self.known().shown.remove(&key);
            self.outside.desktop.close(&key);
            for who in self.windows.keys().copied().collect::<Vec<_>>() {
                self.outside.windows.tell(who, &Told::NoteGone(key.clone()));
            }
        }
    }

    fn task(&self, id: &str) -> Option<&types::tracker::Task> {
        match &self.records.get(id)?.content {
            Content::Task(task) => Some(task),
            _ => None,
        }
    }

    /// Takes back what was told of duels and of questions about tasks, once nobody waits for the user there any more.
    fn take_back_answered(&mut self) {
        let shown = self.memory.now.shown.values().map(|shown| &shown.notice);
        let over = shown.filter(|notice| notice.kind == Kind::Question).filter_map(|notice| {
            let (event, of_duel) = asked_by(&notice.key)?;
            (!self.still_waits(event, of_duel)).then(|| notice.key.clone())
        });
        let over: HashSet<String> = over.collect();
        if !over.is_empty() {
            self.take_back(|notice| over.contains(&notice.key));
        }
    }

    /// Whether the user still has to do what the event `id` of a duel or a task asked for.
    fn still_waits(&self, id: &str, of_duel: bool) -> bool {
        let asks = |id: &str| {
            let record = self.records.get(id)?;
            match &record.content {
                Content::Event(event) if event.what == Happened::Asked => Some((event.task.as_ref()?, record.revision)),
                _ => None,
            }
        };
        let Some((task, since)) = asks(id) else { return false };
        // Only what the user was told can take its place: every agent can write an event about any task.
        let shown = self.memory.now.shown.keys().filter_map(|key| asks(asked_by(key)?.0));
        if shown.into_iter().any(|(other, at)| other == task && at > since) {
            return false;
        }
        let Some(now) = self.task(task) else { return false };
        let role = self.blind.role(task);
        if role.is_some() != of_duel {
            // The duel was taken back, or the task went into one.
            return false;
        }
        match role {
            // A choice or a suggestion, until the duel is decided or gone.
            Some(Role::Given) => true,
            Some(Role::Attempt) => now.state == TaskState::NeedsUser,
            Some(Role::Lost) => false,
            None => self.records.questions().iter().any(|(record, ..)| record.id == id),
        }
    }

    // Reminders and limits

    /// Tells of the reminders that are due. One counts as told when something showed it, and is over when the user says so.
    fn remind(&mut self, now: Time) {
        self.take_back_reminders();
        let due = self.reminders().filter(|(id, reminder)| {
            reminder.at <= self.wall && self.memory.now.reminders.get(*id) != Some(&reminder.at)
        });
        let due: Vec<_> = due.map(|(id, reminder)| (id.to_owned(), reminder.clone())).collect();
        for (id, reminder) in due {
            let asked = self.reminding.get(&id);
            // A window can show it also while the desktop doesn't answer.
            if asked.is_some_and(|asked| asked.again.is_none_or(|at| at > now)) && !self.at_window() {
                continue;
            }
            let asked = asked.is_some();
            let home = self.home(&reminder.on.session);
            let title = self.store.session(&reminder.on.session).map(title);
            let text = Some(reminder.note).filter(|note| !note.trim().is_empty()).or(title);
            let key = reminder_key(&id);
            let notice = Notice {
                key: key.clone(),
                kind: Kind::Reminder,
                title: format!("Reminder{}", self.place(home.as_deref())),
                text: shorten(&line(&text.unwrap_or_default()), policy::BODY),
                text_when_locked: String::new(),
                session: Some(reminder.on.session.clone()),
                opens: Opens::Message(reminder.on),
                home,
                choices: Vec::new(),
            };
            match self.notify(notice, now) {
                // Notifications are off, or those in the window. It comes when that changes, or when the user looks away.
                None => {}
                Some(Way::System) => {
                    self.reminding.insert(id, Reminding { due: reminder.at, again: None });
                }
                Some(Way::Window) => {
                    if asked {
                        self.outside.desktop.close(&key);
                    }
                    self.reminding.remove(&id);
                    self.known().reminders.insert(id, reminder.at);
                }
            }
        }
    }

    /// Takes back those that the user ticked off, removed or put off.
    fn take_back_reminders(&mut self) {
        // Until the tracker told of all, they only seem to be gone.
        if !self.tracked {
            return;
        }
        let open: HashMap<&str, Time> = self.reminders().map(|(id, reminder)| (id, reminder.at)).collect();
        let known = &self.memory.now;
        let told = known.reminders.iter().map(|(id, due)| (&**id, *due));
        let asked = self.reminding.iter().map(|(id, asked)| (&**id, asked.due));
        let moved = told.chain(asked).filter(|(id, due)| open.get(id) != Some(due)).map(|(id, _)| id);
        let shown = known.shown.keys().filter_map(|key| key.strip_prefix(REMINDER));
        let gone = shown.filter(|id| !open.contains_key(id));
        let over: HashSet<String> = moved.chain(gone).map(ToOwned::to_owned).collect();
        for id in over {
            self.known().reminders.remove(&id);
            self.reminding.remove(&id);
            let key = reminder_key(&id);
            self.take_back(|notice| notice.key == key);
        }
    }

    /// Every banked reset that a provider tells.
    fn resets(&self) -> Vec<(String, BankedReset)> {
        let plans = self.store.plans.as_deref().unwrap_or_default();
        let told = plans.iter().filter_map(|plan| Some((&plan.provider, plan.resets.as_ref()?)));
        told.flat_map(|(provider, all)| all.iter().map(|reset| (provider.clone(), reset.clone()))).collect()
    }

    /// What a provider is called.
    fn plan_name(&self, provider: &str) -> String {
        let plans = self.store.plans.as_deref().unwrap_or_default();
        let plan = plans.iter().find(|plan| plan.provider == provider && !plan.name.is_empty());
        plan.map_or_else(|| provider.to_owned(), |plan| plan.name.clone())
    }

    fn usage(&mut self, key: String, kind: Kind, title: String, text: String, now: Time) {
        let (text_when_locked, opens, choices) = (text.clone(), Opens::Usage, Vec::new());
        self.notify(
            Notice { key, kind, title, text, text_when_locked, opens, session: None, home: None, choices },
            now,
        );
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
            let waits = if sessions == 1 { "One thread stopped".into() } else { format!("{sessions} threads stopped") };
            let banked =
                self.resets().iter().any(|(provider, reset)| *provider == limit.provider && reset.until > self.wall);
            let banked = if banked { " You have a saved reset for it." } else { "" };
            let title = match &limit.limit {
                Some(name) => format!("{}: the limit \"{name}\" is used up", self.plan_name(&limit.provider)),
                None => format!("{}: a limit is used up", self.plan_name(&limit.provider)),
            };
            let text = format!("{waits}. Say how to continue.{banked}");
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

        let wall = self.wall;
        // Banked resets. Several that end at the same time are announced together.
        self.known().resets.retain(|_, until| *until > wall);
        let mut ends: BTreeMap<(String, Time), usize> = BTreeMap::new();
        for (provider, reset) in self.resets() {
            *ends.entry((provider, reset.until)).or_default() += 1;
        }
        for ((provider, until), count) in ends {
            if until <= wall {
                continue;
            }
            // Of two that are due only the shorter one is said, such as after a week with the computer off.
            let mut say = None;
            for (before, name) in policy::BEFORE_A_RESET_ENDS {
                let key = format!("{provider} {until} {name}");
                if wall >= until - before && self.known().resets.insert(key, until).is_none() {
                    say = Some(name);
                }
            }
            if say.is_none() {
                continue;
            }
            let plan = self.plan_name(&provider);
            let what = if count == 1 { "a saved reset ends".into() } else { format!("{count} saved resets end") };
            let text = format!("{} left to use it. The app never uses one by itself.", left(until - wall));
            self.usage(format!("reset {provider} {until}"), Kind::Usage, format!("{plan}: {what} soon"), text, now);
        }
    }

    // While agents work

    /// The sessions that wait for the user, themselves or through a thread that they started.
    fn waiting_ones(&self) -> HashSet<String> {
        let askers = self.store.requests().iter().filter_map(|request| request.session.clone());
        let mut waits: HashSet<String> = askers.collect();
        let mut above: Vec<String> = waits.iter().cloned().collect();
        while let Some(session) = above.pop() {
            let Some(parent) = self.store.family.parent(&session).map(str::to_owned) else { continue };
            if !waits.contains(&parent) && self.only_waits(&parent, &waits) {
                waits.insert(parent.clone());
                above.push(parent);
            }
        }
        waits
    }

    /// Whether all that `session` does now is waiting for threads that wait themselves. It can also go on beside a thread.
    fn only_waits(&self, session: &str, waits: &HashSet<String>) -> bool {
        match self.watched.get(session) {
            // Until its messages are here it counts as one that works.
            Some(false) => return false,
            // It isn't known here, so it can't be looked at.
            None if self.store.session(session).is_none() => return true,
            None => return false,
            Some(true) => {}
        }
        let messages = self.store.talk(session).map_or(&[][..], |talk| &talk.messages);
        let Some(Message::Reply(last)) = messages.last() else { return false };
        let mut running = last.parts.iter().filter_map(|part| match part {
            Part::Step(step) if matches!(step.state, StepState::Waiting | StepState::Running) => Some(step),
            _ => None,
        });
        let waits_for = |step: &Step| step.thread.as_ref().is_some_and(|thread| waits.contains(thread));
        running.next().is_some_and(|step| waits_for(step)) && running.all(|step| waits_for(step))
    }

    /// Opens the sessions that work while a thread of theirs waits for the user, to see whether they do more than wait.
    fn watch_working(&mut self) {
        let asks = |session: &str| {
            let askers = self.store.requests().iter().filter_map(|request| request.session.as_deref());
            askers.filter(|asker| *asker != session).any(|asker| self.store.family.descends(asker, session))
        };
        let wanted = self.store.working().filter(|session| self.connected && asks(session));
        let wanted: HashSet<String> =
            wanted.filter(|session| self.store.session(session).is_some()).map(str::to_owned).collect();
        for (session, _) in self.watched.extract_if(|session, _| !wanted.contains(session)).collect::<Vec<_>>() {
            if !self.looks.contains_key(&session) {
                self.outside.agents.send(Command::Close { session });
            }
        }
        for session in wanted {
            if self.watched.contains_key(&session) {
                continue;
            }
            if !self.looks.contains_key(&session) {
                let directory = self.store.session(&session).expect("asked above").directory.clone();
                self.outside.agents.send(Command::Open { session: session.clone(), directory });
            }
            self.watched.insert(session, false);
        }
    }

    fn stay_awake(&mut self, now: Time) {
        let waits = self.waiting_ones();
        if self.connected && self.store.working().any(|session| !waits.contains(session)) {
            self.worked = Some(now);
        }
        if !self.settings.stay_awake {
            self.problem("awake", None);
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
        if due(self.limits.asked.map(|(_, at)| at), policy::LIMITS_EVERY) {
            self.look_for_limits(now);
        }
        if self.settings.look_for_updates && due(self.looked_for_versions, policy::VERSIONS_EVERY) {
            self.looked_for_versions = Some(now);
            let ticket = self.outside.agents.send(Command::Versions);
            self.asked.insert(ticket, "New versions couldn't be looked for");
        }
    }

    fn look_for_limits(&mut self, now: Time) {
        let ticket = self.outside.agents.send(Command::Limits);
        self.asked.insert(ticket, "The limits couldn't be read");
        // What was refused before stays true until an answer comes.
        (self.limits.asked, self.limits.answered, self.limits.whole) = (Some((ticket, now)), false, None);
    }

    /// Somebody wants to know them now. They are read again only when the last time was a while ago, also when that failed,
    /// and all who ask meanwhile wait for the same answer.
    fn want_limits(&mut self, who: Who, now: Time) {
        self.limits.wanted.insert(who);
        let keeps = if self.limits.whole.is_some() { policy::LIMITS_KEPT } else { policy::LIMITS_TAKE };
        if self.limits.asked.is_none_or(|(_, at)| now - at >= keeps) {
            self.look_for_limits(now);
        }
    }

    /// Tells those who want to know, once the answer is whole.
    fn say_limits(&mut self, now: Time) {
        if self.limits.whole.is_none_or(|at| at > now) || self.limits.wanted.is_empty() {
            return;
        }
        let Limits { read, missing, refused, .. } = &self.limits;
        let plans = self.store.plans.clone().filter(|_| read.is_some());
        let age = read.map(|at| now - at);
        let looked = Told::Looked(Looked { plans, age, missing: missing.clone(), refused: refused.clone() });
        for who in std::mem::take(&mut self.limits.wanted) {
            self.outside.windows.tell(who, &looked);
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
            desktop::News::Chose { key, choice } => {
                let mut shown = self.phones_shown.iter().flatten();
                let soon = shown.find(|(id, (_, at))| phones::key(id) == key && now - at < policy::TOO_SOON);
                match soon.map(|(id, _)| id.clone()) {
                    // The desktop took it away with the click.
                    Some(id) => self.show_phone(&id, &self.phone_notice(&id), now),
                    None => self.chosen(&key, &choice),
                }
            }
            desktop::News::Shown(key) => {
                if let Some(id) = key.strip_prefix(REMINDER)
                    && let Some(asked) = self.reminding.remove(id)
                {
                    self.known().reminders.insert(id.to_owned(), asked.due);
                }
            }
            desktop::News::NotShown(key) => {
                if let Some(asked) = key.strip_prefix(REMINDER).and_then(|id| self.reminding.get_mut(id)) {
                    asked.again = Some(now + policy::REMIND_AGAIN);
                }
            }
            desktop::News::Gone(key) => drop(self.known().shown.remove(&key)),
            desktop::News::Clicked { key, token } => {
                let opens = self.known().shown.remove(&key).map_or(Opens::Home, |shown| shown.notice.opens);
                let windows = self.windows.iter().filter(|(_, window)| window.is_one);
                let last = windows.max_by_key(|(who, window)| (window.focused_at, **who));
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
                self.problem("window", None);
                self.outside.windows.tell(who, &Told::Rests(self.rests));
                let versions = self.versions.clone().map(Told::Versions);
                let limits = self.store.plans.clone().map(Told::Limits);
                let problems = in_both_ways(self.all_problems());
                // Also when notifications are off, this is where the user can answer.
                let held = self.memory.now.held.values().filter(|held| !held.stopped);
                let asked: Vec<Told> = held.map(|held| Told::Note(held.notice.clone())).collect();
                let phones = self.memory.now.phones.keys().map(|id| Told::Note(self.phone_notice(id)));
                let server = self.given_up.iter().map(|notice| Told::Note(notice.clone()));
                let asked: Vec<Told> = asked.into_iter().chain(phones).chain(server).collect();
                for told in versions.into_iter().chain(limits).chain(problems).chain(asked) {
                    self.outside.windows.tell(who, &told);
                }
            }
            windows::News::Said(who, Said::Window { focused, shows }) => {
                let window = self.windows.entry(who).or_default();
                (window.is_one, window.focused, window.shows) = (true, focused, shows);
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
            windows::News::Said(who, Said::Limits) => self.want_limits(who, now),
            windows::News::Said(_, Said::Chose { key, choice }) => self.chosen(&key, &choice),
            windows::News::Said(_, Said::Server(server)) => self.hear_server(server, now),
            windows::News::Said(who, Said::Paired { id, name, at }) => {
                self.paired(who, &id, Pairing::new(&name, at, self.wall), now);
            }
            windows::News::Left(who) => {
                self.limits.wanted.remove(&who);
                let left = self.windows.remove(&who);
                // What still waits there was seen, but now nothing shows it any more.
                if left.is_some_and(|window| !window.shows.is_empty() || window.focused) {
                    for request in std::mem::take(&mut self.in_window) {
                        self.maybe(Maybe::Request(request), now + policy::ASKED);
                    }
                }
            }
        }
    }

    fn tell_windows(&mut self, what: &Told) {
        for who in self.windows.keys().copied().collect::<Vec<_>>() {
            self.outside.windows.tell(who, what);
        }
    }
}

/// For windows that know only the words, and for those that know what each is about.
fn in_both_ways(problems: Vec<Problem>) -> [Told; 2] {
    [Told::Problems(problems.iter().map(|problem| problem.words.clone()).collect()), Told::Wrong(problems)]
}

/// What a part of this program is for.
fn about(part: &str) -> About {
    match part {
        "harness" => About::Agents,
        NO_SERVER => About::NoServer,
        NEW_SERVER => About::NewServer,
        TRACKER => About::NoTracker,
        "tracker" => About::Tracker,
        "desktop" => About::Notifications,
        "sounds" => About::Sounds,
        "awake" => About::Sleep,
        _ => About::Other,
    }
}

/// OpenCode's server ended by itself: while there is none, and once the next one runs.
const NO_SERVER: &str = "no server";
const NEW_SERVER: &str = "new server";
/// The name under which the tracker knows this program.
const NAME: &str = "delivery";
/// What the key of a notice begins with that tells of an event, before the id of that.
pub const EVENT: &str = "event ";
/// The same for a reminder.
const REMINDER: &str = "reminder ";
/// And for a question about a task that is in no duel.
const QUESTION: &str = "question ";
/// The choices when the team has stopped starting the server.
const AGAIN: &str = "again";
const WHY: &str = "why";
/// The choices about agents that write to each other.
const GO_ON: &str = "go_on";
const STOP: &str = "stop";

fn reminder_key(id: &str) -> String {
    format!("{REMINDER}{id}")
}

/// A session's title as it can stand in a sentence. An agent may have chosen it.
fn title(session: &Session) -> String {
    shorten(&line(&session.title), policy::TITLE)
}

/// The names of the limits. The sessions stand behind the first word.
fn between(one: &str, other: &str) -> String {
    let mut two = [one, other];
    two.sort_unstable();
    format!("between {} {}", two[0], two[1])
}

fn from_one(session: &str) -> String {
    format!("from {session}")
}

fn key(record: &Record) -> Key {
    (record.id.clone(), record.revision)
}

/// The event that a note told of, and whether that was of a duel.
fn asked_by(key: &str) -> Option<(&str, bool)> {
    let of = |prefix, of_duel| Some((key.strip_prefix(prefix)?, of_duel));
    of(EVENT, true).or_else(|| of(QUESTION, false))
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
