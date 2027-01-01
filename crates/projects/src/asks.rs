//! What Home asks of agents: a new report of a project, and the start of a task.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use look::{Look, corner, size, space, text};
use rune::{El, Tx, col, row};
use types::agents::{PermissionMode, Place};
use types::tracker::{
    self, Author, Change, Content, Event, Happened, LeadsTo, Record, Task, TaskState, Update as Tracked,
};
use types::{Command, Refusal, ShortcutKind, Ticket, Time, Update};

use crate::{ProjectsHost, bits, home, keep, settled, steady, task, waits, whence, wrong};

/// How long a report is waited for. An agent has to write it, after what it does now.
const WAITS: Time = 10 * bits::MINUTE;

/// How high a question above the text box may be. A longer one scrolls.
const QUESTION: f32 = 160.0;
/// How much of the window's height the card of a waiting task may take above the text box.
const CARD: f32 = 0.5;
/// What of that its buttons, its edges and the line under what scrolls take.
const AROUND: f32 = 88.0;

/// How much sooner the card of a Worker gets lower than the approval below it.
const GIVES_WAY: f32 = 1000.0;

/// The room for the line that says that there is more below.
const MORE: f32 = 26.0;

/// How long it may take from the user's word that they start a task until the task says so. The window saves both at once.
const AT_ONCE: Time = bits::MINUTE / 12;

/// How long the plugin may take until a task that was started has a session. It looks every two seconds.
const TAKES: Time = bits::MINUTE;

/// How long Home offers to go on with a task that ended.
const AGAIN: Time = bits::DAY;

/// The command that the team's plugin for tasks brings along. A server that has it starts tasks too.
pub const REPORT: &str = "report";

#[derive(Default)]
pub struct Asks {
    /// The reports that were asked for, by the folder of the project.
    reports: HashMap<String, Asked>,
    wanted: Vec<Wanted>,
    /// The tasks that the user started, until the tracker answers.
    starting: HashMap<Ticket, Starting>,
    /// The tasks that the user stopped, until the tracker has that.
    stopping: Vec<Stopping>,
    /// Who changed each part of what a task gives after the user had agreed to it, and when, as far as the window saw it.
    changed: HashMap<String, BTreeMap<String, (Author, Time)>>,
    /// What each task gave when it was last heard of.
    seen: HashMap<String, BTreeMap<String, String>>,
    /// The tracker told of all its records at least once.
    heard: bool,
    /// When each session that works began to, as far as the window saw it.
    began: HashMap<String, Time>,
    /// All conversations were heard, so whatever begins to work from now on does it now.
    listed: bool,
    /// The user's words about tasks that came to nothing, by the ids of their events. They are taken back.
    untrue: Vec<String>,
    /// The list of the tasks shows all of them, and not only the first.
    pub all: bool,
    /// Whether the end of what scrolls in a thread is in sight, for each that didn't fit.
    ends: HashMap<String, bool>,
    /// Those whose end was in sight at least once.
    ended: HashSet<String>,
    /// The tasks on whose card all is shown that an agent says about it, and the heads of threads that show all.
    unfolded: HashSet<String>,
    /// The conversations that waiting tasks name and the window didn't know, which the server was asked for.
    looked_up: HashSet<String>,
    /// The conversations in which a Worker waits for the user's answer. The channels ask for each of theirs, so it is looked
    /// up once a frame.
    asking: HashSet<String>,
    /// The folders whose catalogs came since the server was away. `None`: it never was.
    read_again: Option<HashSet<String>>,
    /// When something will have been waited for long enough.
    next: Option<Time>,
    /// The folders of the projects whose record can't be made, because somebody removed it.
    removed: BTreeSet<String>,
}

struct Starting {
    task: String,
    /// The event that says so in the user's name.
    word: String,
}

struct Stopping {
    task: String,
    /// The event that says so in the user's name.
    word: String,
    /// `None`: somebody else changed the task just then, so it is stopped again as it is now.
    ticket: Option<Ticket>,
    /// The revision that it was stopped from.
    from: u64,
}

struct Asked {
    at: Time,
    /// The message that asks, once it was sent.
    message: Option<String>,
    problem: Option<String>,
}

/// A report that the user wants: `session` is the conversation of the project's Coordinator. The window runs
/// [`REPORT`] there and says with [`sent`] as which message.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub home: String,
    pub session: String,
}

impl Asks {
    /// Whether all of `what` is shown, a task or the head of its thread.
    pub fn is_unfolded(&self, what: &str) -> bool {
        self.unfolded.contains(what)
    }

    /// Whether all of what scrolls as `key` was in sight, down to its end. What fits is that from the start.
    pub fn is_read(&self, key: &str) -> bool {
        !self.ends.contains_key(key) || self.ended.contains(key)
    }

    pub fn turn(&mut self, what: &str) {
        if !self.unfolded.remove(what) {
            self.unfolded.insert(what.to_owned());
        }
    }
}

pub fn wanted<H: ProjectsHost>(s: &mut H) -> Vec<Wanted> {
    std::mem::take(&mut s.projects_mut().asks.wanted)
}

pub fn sent<H: ProjectsHost>(s: &mut H, home: &str, message: String) {
    if let Some(asked) = s.projects_mut().asks.reports.get_mut(home) {
        asked.message = Some(message);
    }
}

/// Whether `update` is about a message of this part, which nobody wrote into a text box.
pub fn ours<H: ProjectsHost>(s: &H, update: &Update) -> bool {
    let Update::NotSent { message, .. } = update else { return false };
    s.projects().asks.reports.values().any(|asked| asked.message.as_ref() == Some(message))
}

pub fn hear<H: ProjectsHost>(s: &mut H, update: &Update) {
    let (message, why) = match update {
        Update::Offline(_) => {
            let asks = &mut s.projects_mut().asks;
            asks.read_again = Some(HashSet::new());
            asks.began.clear();
            asks.looked_up.clear();
            return asks.listed = false;
        }
        Update::AllSessions => return s.projects_mut().asks.listed = true,
        Update::Works { session, works } => {
            let now = s.now();
            let asks = &mut s.projects_mut().asks;
            if !works {
                asks.began.remove(session);
            } else if asks.listed {
                asks.began.entry(session.clone()).or_insert(now);
            }
            return;
        }
        Update::Catalog { directory, .. } => {
            let read = s.projects_mut().asks.read_again.as_mut();
            return read.into_iter().for_each(|read| _ = read.insert(directory.clone()));
        }
        Update::NotSent { message, why, .. } => (message, why),
        _ => return,
    };
    let reports = s.projects_mut().asks.reports.values_mut();
    for asked in reports.filter(|asked| asked.message.as_ref() == Some(message)) {
        asked.problem = Some(why.words().to_owned());
    }
}

pub fn hear_tracker<H: ProjectsHost>(s: &mut H, update: &Tracked) {
    let asks = &mut s.projects_mut().asks;
    match update {
        // The window says why it was refused.
        Tracked::Done(ticket) | Tracked::Refused { ticket, .. } => {
            let start = asks.starting.remove(ticket);
            // Without a clear answer it may have been saved.
            let refused = matches!(update, Tracked::Refused { why, .. } if !matches!(why, Refusal::Unsure(_)));
            asks.untrue.extend(start.filter(|_| refused).map(|start| start.word));
            let again = matches!(update, Tracked::Refused { why: Refusal::Changed(_), .. });
            if again && let Some(stop) = asks.stopping.iter_mut().find(|stop| stop.ticket == Some(*ticket)) {
                stop.ticket = None;
            }
            asks.stopping.retain(|stop| stop.ticket != Some(*ticket));
        }
        Tracked::Record(record) => {
            came(s, record);
            agrees(s, std::slice::from_ref(record));
        }
        // After the tracker was away, one that came meanwhile is among all.
        Tracked::All(records) => {
            asks.heard = true;
            records.iter().for_each(|record| came(s, record));
            agrees(s, records);
            // Nobody asks about a task that is gone.
            let there: HashSet<&String> = records.iter().map(|record| &record.id).collect();
            let kept = s.projects().kept();
            if kept.agreed.keys().chain(&kept.untaken).any(|id| !there.contains(id)) {
                keep(s, |kept| {
                    kept.agreed.retain(|id, _| there.contains(id));
                    kept.untaken.retain(|id| there.contains(id));
                });
            }
            let left = left_untrue(s);
            s.projects_mut().asks.untrue.extend(left);
        }
        _ => {}
    }
}

/// Whether `update` refuses to stop a task because somebody changed it just then. It is stopped again, so that is no news.
pub fn stops_again<H: ProjectsHost>(s: &H, update: &Tracked) -> bool {
    let Tracked::Refused { ticket, why: Refusal::Changed(_) } = update else { return false };
    s.projects().asks.stopping.iter().any(|stop| stop.ticket == Some(*ticket))
}

/// The user's stops that came after their task was done, by the ids of their events. A window that ended just then couldn't
/// take them back, and until that agents may not go on with the task.
fn left_untrue<H: ProjectsHost>(s: &H) -> Vec<String> {
    let records = &s.store().records;
    let mut newest: HashMap<&str, &Record> = HashMap::new();
    for record in records.iter().filter(|record| record.made.by == Author::User) {
        if let Content::Event(event) = &record.content
            && let Some(task) = &event.task
            && matches!(event.what, Happened::Started | Happened::Failed | Happened::Finished)
        {
            newest.insert(task, record);
        }
    }
    let untrue = newest.into_iter().filter(|(task, word)| {
        let stops = matches!(&word.content, Content::Event(event) if event.what == Happened::Failed);
        // The tracker's order counts, and no clock.
        let done = records.get(task).filter(|record| record.revision < word.revision);
        stops
            && done
                .is_some_and(|record| matches!(&record.content, Content::Task(task) if task.state == TaskState::Done))
    });
    untrue.map(|(_, word)| word.id.clone()).collect()
}

/// Takes back what the user didn't do after all. Otherwise the timeline would tell it, and the plugin for tasks go by it.
fn take_back<H: ProjectsHost>(s: &mut H) {
    for word in std::mem::take(&mut s.projects_mut().asks.untrue) {
        match s.store().records.get(&word).map(|record| record.revision) {
            Some(revision) => _ = s.save(Change::Remove { id: word, revision }),
            // The tracker has it, and the window hears of it in a moment.
            None => s.projects_mut().asks.untrue.push(word),
        }
    }
}

/// Stops what somebody changed while it was stopped, once the window has it as it is now.
fn stop_again<H: ProjectsHost>(s: &mut H) {
    let refused = |stop: &Stopping| stop.ticket.is_none();
    for stop in s.projects_mut().asks.stopping.extract_if(.., |stop| refused(stop)).collect::<Vec<_>>() {
        let Some(record) = s.store().records.get(&stop.task).cloned() else { continue };
        let Content::Task(task) = &record.content else { continue };
        if record.revision <= stop.from {
            s.projects_mut().asks.stopping.push(stop);
        } else if runs(task) {
            save_stopped(s, &record, task, stop.word);
        } else if task.state != TaskState::Failed {
            // It was done just before, so nothing was stopped.
            s.projects_mut().asks.untrue.push(stop.word);
        }
    }
}

/// A report that was asked for isn't waited for any more once it is here.
fn came<H: ProjectsHost>(s: &mut H, record: &Record) {
    if s.projects().asks.reports.is_empty() || !matches!(record.content, Content::Report(_)) {
        return;
    }
    let home = home_of(s, record).map(str::to_owned);
    let reports = &mut s.projects_mut().asks.reports;
    if let Some(home) = home.filter(|home| reports.get(home).is_some_and(|asked| record.made.at >= asked.at)) {
        reports.remove(&home);
    }
}

/// Redraws when a report or the start of a task was waited for long enough.
/// Returns whether that was now.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    stop_again(s);
    take_back(s);
    look_up(s);
    let asking = waits::tasks(s).into_iter().filter_map(|waiting| match waiting {
        waits::Waiting::Talk(_, _, session) => Some(session.to_owned()),
        waits::Waiting::Word(record, task) if goes_on(s, record, task) => task.session.clone(),
        _ => None,
    });
    let asking = asking.collect();
    let came = std::mem::replace(&mut s.projects_mut().asks.asking, asking) != s.projects().asks.asking;
    let waits = s.projects().asks.reports.values().filter(|asked| asked.problem.is_none());
    let reports = waits.map(|asked| asked.at + WAITS);
    let tasks = s.store().records.iter().filter_map(|record| match &record.content {
        // It was started or stopped, and somebody has to do it.
        Content::Task(task)
            if task.state == TaskState::Working && task.session.is_none() || stopping(s, record, task) =>
        {
            Some(record.changed.at + TAKES)
        }
        _ => None,
    });
    let now = s.now();
    let next = reports.chain(tasks).filter(|until| *until > now).min();
    if let Some(next) = next {
        tx.wake_after(std::time::Duration::from_millis((next - now) as u64 + 1));
    }
    let before = std::mem::replace(&mut s.projects_mut().asks.next, next);
    came || before.is_some_and(|before| before <= now)
}

/// Why Home can't be sure that no task waits.
pub fn unsure<H: ProjectsHost>(s: &H) -> Option<String> {
    let records = &s.store().records;
    // Why stands above the page, once it lasts.
    if records.offline.is_some() {
        return Some("A task may need you, but the tasks can't be read right now.".to_owned());
    }
    let heard = s.projects().asks.heard || records.iter().next().is_some();
    (!heard).then(|| "Looking for tasks that need you.".to_owned())
}

/// The conversations in which a Worker waits for the user's answer.
pub fn asking<H: ProjectsHost>(s: &H) -> &HashSet<String> {
    &s.projects().asks.asking
}

/// Asks the server for the conversations of waiting tasks that it didn't list. An archived one it knows, and one that was
/// deleted while no window was open is gone.
fn look_up<H: ProjectsHost>(s: &mut H) {
    if !s.projects().asks.listed {
        return;
    }
    let (store, asks) = (s.store(), &s.projects().asks);
    let unknown = |id: &&str| store.session(id).is_none() && !store.is_gone(id) && !asks.looked_up.contains(*id);
    let waiting = waiting(s).into_iter().filter(|(.., waits)| *waits == Waits::Talk);
    let sessions: Vec<String> =
        waiting.filter_map(|(_, task, _)| task.session.as_deref()).filter(unknown).map(str::to_owned).collect();
    for session in sessions {
        s.projects_mut().asks.looked_up.insert(session.clone());
        s.send(Command::LookUp { session });
    }
}

/// The record of the project in the folder `home` was removed, so the window can't make it.
pub fn removed<H: ProjectsHost>(s: &mut H, home: String) {
    s.projects_mut().asks.removed.insert(home);
}

/// Says which projects have no record, for as long as they have none.
pub fn without_record<H: ProjectsHost>(s: &H) -> Option<String> {
    let store = s.store();
    let removed = s.projects().asks.removed.iter().filter(|home| store.records.project_at(home).is_none());
    let names: Vec<&str> = removed.map(|home| store.projects.name(home)).collect();
    let names = names.join(", ");
    (!names.is_empty()).then(|| format!("No tasks or reports for: {names}."))
}

/// The folder of the project that a record belongs to.
pub fn home_of<'a, H: ProjectsHost>(s: &'a H, record: &Record) -> Option<&'a str> {
    let project = s.store().records.get(record.content.project()?)?;
    match &project.content {
        Content::Project(project) => Some(&project.directory),
        _ => None,
    }
}

/// The conversation of the project with its Coordinator.
pub fn coordinator<'a, H: ProjectsHost>(s: &'a H, home: &str) -> Option<&'a str> {
    s.store().coordinator(home).map(|info| &*info.id)
}

/// The projects that can be asked for a report, by their folders. The tracker has to know them, to keep one.
pub fn can_report<H: ProjectsHost>(s: &H) -> Vec<&str> {
    let store = s.store();
    let known: HashSet<&str> = store
        .records
        .iter()
        .filter_map(|record| match &record.content {
            Content::Project(project) => Some(project.directory.as_str()),
            _ => None,
        })
        .collect();
    let homes = store.projects.order().iter().map(String::as_str);
    homes.filter(|home| known.contains(home) && coordinator(s, home).is_some()).collect()
}

fn ask<H: ProjectsHost>(s: &mut H, home: &str) {
    if let Some(why) = nobody_would(s, home, "ask for reports") {
        return s.say(why);
    }
    let Some(session) = coordinator(s, home).map(str::to_owned) else {
        return s.say("This project has no channel with a Coordinator any more.".into());
    };
    let asked = Asked { at: s.now(), message: None, problem: None };
    let asks = &mut s.projects_mut().asks;
    asks.reports.insert(home.to_owned(), asked);
    asks.wanted.push(Wanted { home: home.to_owned(), session });
}

/// "Ask for a report" for the project in the folder `home`, or how it stands with the report that was asked for.
pub fn ask_for_a_report<H: ProjectsHost>(s: &H, home: &str) -> El {
    let look = s.look();
    let asked = s.projects().asks.reports.get(home);
    let words = match asked {
        Some(Asked { problem: Some(why), .. }) => Some(format!("It couldn't be asked: {why}")),
        Some(Asked { at, .. }) if s.now() - at >= WAITS => Some("No report came.".to_owned()),
        Some(_) => return bits::note(look, "Asked for a report"),
        None => None,
    };
    let home = home.to_owned();
    let button = small(look, &format!("update-{home}"), "Ask for a report")
        .help("Asks the project's coordinator for a report")
        .on_press(move |s: &mut H, _: &mut Tx| ask(s, &home));
    // Beside the reason why it has to be pressed again it stays in sight.
    let button = if words.is_none() { bits::quiet(look, button) } else { button };
    row()
        .items_center()
        .gap(space::S)
        .min_w(0.0)
        .shrink()
        .children(words.map(|words| bits::note(look, words).wrap_anywhere().shrink().min_w(0.0)))
        .child(button)
}

pub fn small(look: &Look, key: &str, words: &str) -> El {
    let button = look::button(look, key, words).h(bits::low(look, size::LOW)).fill(look.selected).shrink_by(0.0);
    // A click that came too soon does nothing, and the next space mustn't press it either.
    button.preserve_focus_on_press(true)
}

/// Whether the user started the task `record` and the tracker hasn't answered yet.
pub fn starting<H: ProjectsHost>(s: &H, record: &Record) -> bool {
    s.projects().asks.starting.values().any(|start| start.task == record.id)
}

/// The folders of the projects that something can be asked of here. The window reads their catalogs, because only they tell
/// whether the server has the plugin that does it. The page "Usage" needs one too, for the names of the models.
pub fn need_catalogs<H: ProjectsHost>(s: &H) -> BTreeSet<String> {
    let starts = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Task(task) if runs(task) || can_start(s, record, task) => home_of(s, record),
        _ => None,
    });
    let waiting = waiting(s).into_iter().filter_map(|(record, ..)| home_of(s, record));
    let names = s.store().projects.order().first().filter(|_| s.place() == host::Place::Usage).map(String::as_str);
    starts.chain(waiting).chain(can_report(s)).chain(names).map(str::to_owned).collect()
}

/// Why nobody would do now what is asked of the project in the folder `home`: `what`, such as "start tasks".
fn nobody_would<H: ProjectsHost>(s: &H, home: &str, what: &str) -> Option<String> {
    let unknown = || Some(format!("The app is still finding out whether it can {what}. Try again in a moment."));
    if s.store().offline.is_some() {
        return Some(format!("The agents can't be reached, so the app can't {what} right now."));
    }
    // It may be another server, or the same one without the plugin.
    if s.projects().asks.read_again.as_ref().is_some_and(|read| !read.contains(home)) {
        return unknown();
    }
    match s.store().catalog(home) {
        None => unknown(),
        Some(Err(why)) => Some(format!("The app couldn't find out whether it can {what}: {why}")),
        Some(Ok(catalog)) => {
            let has = |one: &types::Shortcut| one.kind == ShortcutKind::Command && one.name == REPORT;
            let words = format!("The app can't {what}, because a part of it is missing.");
            (!catalog.shortcuts.iter().any(has)).then_some(words)
        }
    }
}

/// The same for a task.
fn nobody_for<H: ProjectsHost>(s: &H, record: &Record, what: &str) -> Option<String> {
    match home_of(s, record) {
        Some(home) => nobody_would(s, home, what),
        None => Some("The project of this task isn't in the list of projects with tasks.".into()),
    }
}

/// What a task waits for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Waits {
    /// That the user agrees to what it gives: they started it, and an agent may have written that it gives more than agents
    /// may give, or changed it since.
    Word,
    /// An answer in the conversation of its Worker.
    Talk,
    /// The same as [`Self::Word`], for a Worker that is held back in the middle of its work. The user can write to it as well.
    GoOn,
}

/// The tasks that wait for the user.
pub fn waiting<H: ProjectsHost>(s: &H) -> Vec<(&Record, &Task, Waits)> {
    // The tasks that the user started and somebody asked about since. The records come in the order they were made.
    let mut again: HashSet<&str> = HashSet::new();
    let mut started: HashSet<&str> = HashSet::new();
    for record in s.store().records.iter() {
        let Content::Event(event) = &record.content else { continue };
        let Some(task) = event.task.as_deref() else { continue };
        match event.what {
            Happened::Started if record.made.by == Author::User => {
                started.insert(task);
                again.remove(task);
            }
            // Its Worker asked, and failed after that: nobody asks about the start.
            Happened::Failed | Happened::Finished => {
                if record.made.by == Author::User {
                    started.remove(task);
                }
                again.remove(task);
            }
            Happened::Asked if started.contains(task) => _ = again.insert(task),
            _ => {}
        }
    }
    let tasks = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Task(task) => Some((record, &**task)),
        _ => None,
    });
    let waits = tasks.filter_map(|(record, task)| {
        let waits = match (task.state, &task.session) {
            (TaskState::NeedsUser, None) => Waits::Word,
            (TaskState::NeedsUser, Some(_)) if goes_on(s, record, task) => Waits::GoOn,
            (TaskState::NeedsUser, Some(_)) => Waits::Talk,
            (TaskState::Failed, _) if again.contains(&*record.id) => Waits::Word,
            _ => return None,
        };
        Some((record, task, waits))
    });
    // What a duel needs stands in `waits::duels`.
    let duels = types::blind::parts(&s.store().records);
    let free = |record: &Record, task: &Task| !starting(s, record) && !stopping(s, record, task);
    waits.filter(|(record, task, _)| free(record, task) && !duels.contains_key(&*record.id)).collect()
}

/// The task was started long ago, and nobody took it.
pub fn left<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    task.state == TaskState::Working && task.session.is_none() && s.now() - record.changed.at >= TAKES
}

/// The task failed or was stopped not long ago, or the user has only just seen that it failed, so they may want it to go on.
pub fn ended<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    let last = wrong::seen(s, &record.id).unwrap_or_default().max(record.changed.at);
    task.state == TaskState::Failed && (s.now() - last < AGAIN || wrong::stands(s, record, task))
}

/// What the user did last with each task, by its id, and when. Only the user can make an event in their name.
pub fn users_words<H: ProjectsHost>(s: &H) -> HashMap<&str, (Happened, Time)> {
    let theirs = s.store().records.iter().filter(|record| record.made.by == Author::User);
    // They come in the order they were made, so the newest one stays.
    let words = theirs.filter_map(|record| match &record.content {
        Content::Event(event) => Some((event.task.as_deref()?, (event.what, record.made.at))),
        _ => None,
    });
    words.filter(|(_, (what, _))| matches!(what, Happened::Started | Happened::Failed | Happened::Finished)).collect()
}

pub fn can_start<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    // One without a session waits for the user's word.
    let word = task.state == TaskState::NeedsUser && (task.session.is_none() || goes_on(s, record, task));
    let fits = task.state == TaskState::Next || word || left(s, record, task) || ended(s, record, task);
    fits && !starting(s, record) && !stopping(s, record, task) && !in_duel(s, record)
}

/// The task belongs to a duel, which stands under "Duels" with all that it needs. That goes for the losers after the choice too. A duel that an agent
/// wrote takes in nobody else's task.
pub fn in_duel<H: ProjectsHost>(s: &H, record: &Record) -> bool {
    types::blind::parts(&s.store().records).contains_key(&*record.id)
}

pub fn runs(task: &Task) -> bool {
    matches!(task.state, TaskState::Working | TaskState::NeedsUser)
}

/// How the Worker of a task stands that the user stopped.
#[derive(Clone, Copy, PartialEq)]
pub enum Stops {
    /// The plugin for tasks has to see it first.
    Soon,
    /// It works a minute later. It may have never ended, or it is talked to again, which the window hasn't seen.
    Not,
}

/// `None`: the user didn't stop the task, or its Worker has ended.
pub fn stops<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> Option<Stops> {
    if s.projects().asks.stopping.iter().any(|stop| stop.task == record.id) {
        return Some(Stops::Soon);
    }
    let session = task.session.as_ref().filter(|id| task.state == TaskState::Failed && s.store().works(id))?;
    let (_, at) = *users_words(s).get(&*record.id).filter(|(what, _)| *what == Happened::Failed)?;
    // A run that began after the stop isn't the task's: somebody talks to it again.
    let ended = s.store().session(session).and_then(|info| info.idle);
    let began = s.projects().asks.began.get(session).copied();
    if ended.max(began).is_some_and(|since| since >= at) {
        return None;
    }
    Some(if s.now() - at < TAKES { Stops::Soon } else { Stops::Not })
}

pub fn stopping<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    stops(s, record, task) == Some(Stops::Soon)
}

/// What came out of a task that is done, as its Worker said it, in one line.
pub fn result<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> Option<String> {
    let last = last_word(s, record, task, Happened::Finished)?;
    Some(without_goal(&last.text, &task.goal))
}

/// Why a task failed, in the same way.
pub fn reason<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> Option<String> {
    let last = last_word(s, record, task, Happened::Failed)?;
    let words = [Some(without_goal(&last.text, &task.goal)), last.why.as_deref().map(bits::flat)];
    Some(words.into_iter().flatten().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" "))
}

/// The whole result, or the whole reason, as it was written.
pub fn came_out<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> Option<String> {
    let last = end(s, record, task)?;
    Some([Some(last.text.as_str()), last.why.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("\n\n"))
}

/// What was written down when the task ended the way it stands now.
pub fn end<'a, H: ProjectsHost>(s: &'a H, record: &Record, task: &Task) -> Option<&'a Event> {
    match task.state {
        TaskState::Done => last_word(s, record, task, Happened::Finished),
        TaskState::Failed => last_word(s, record, task, Happened::Failed),
        TaskState::Next | TaskState::Working | TaskState::NeedsUser => None,
    }
}

/// The last event with which the task ended like that. Any other agent can write such an event, too.
fn last_word<'a, H: ProjectsHost>(s: &'a H, record: &Record, task: &Task, what: Happened) -> Option<&'a Event> {
    let events = s.store().records.iter().filter_map(|other| match &other.content {
        Content::Event(event) if event.task.as_ref() == Some(&record.id) => match &other.made.by {
            Author::Agent(session) if task.session.as_ref() != Some(session) => None,
            _ => Some(event),
        },
        _ => None,
    });
    events.filter(|event| event.what == what).last()
}

/// `text` without the goal of its task at its beginning, where the plugin for tasks writes it, cut when it is long.
pub fn without_goal(text: &str, goal: &str) -> String {
    let (text, goal) = (bits::flat(text), bits::flat(goal));
    let rest = text.strip_prefix(&goal).or_else(|| {
        let (before, rest) = text.split_once('…')?;
        goal.starts_with(before).then_some(rest)
    });
    rest.and_then(|rest| rest.strip_prefix(": ")).map_or(text.clone(), str::to_owned)
}

/// Where the task worked, and that nothing there is taken away when it ends.
pub fn leaves<H: ProjectsHost>(s: &H, task: &Task) -> Option<String> {
    let folder = &s.store().session(task.session.as_ref()?)?.directory;
    Some(match task.place {
        Place::NewWorktree { .. } => {
            format!("Its separate copy of the project stays, with what isn't committed: {folder}")
        }
        Place::Folder(_) => format!("What it changed and didn't commit stays in {folder}"),
    })
}

/// What the task gives, in a line below it: whoever starts it has to see that.
pub fn gives_line<H: ProjectsHost>(s: &H, task: &Task) -> El {
    let look = s.look();
    let free = task.permissions == Some(PermissionMode::FullAccess);
    let mut parts =
        gives(task).into_iter().filter(|(name, _)| ["Permissions", "Role", "Model", "Place", "Check"].contains(name));
    let (name, mode) = parts.next().expect("the permissions come first");
    let others: Vec<String> =
        parts.map(|(name, words)| format!("{}: {}", told_name(name), told(name, &words))).collect();
    row()
        .w_full()
        .flex_wrap()
        .gap(space::S)
        .child(
            bits::note(look, told(name, &mode))
                .color(if free { look.waits } else { look.muted })
                .wrap()
                .shrink()
                .min_w(0.0),
        )
        .child(bits::note(look, others.join("  ")).wrap_anywhere().shrink().min_w(0.0))
}

/// Says in the user's name what they did with a task. An agent can change the task's record too, but no agent can write
/// this, so the plugin for tasks goes by it. It has to be there before the record changes. Gives the id of the event.
fn word<H: ProjectsHost>(s: &mut H, task: &str, of: &Task, what: Happened, text: &str) -> String {
    let content = Content::Event(Event {
        project: of.project.clone(),
        task: Some(task.to_owned()),
        who: Author::User,
        what,
        text: text.into(),
        why: None,
        asks: None,
        leads_to: of.session.clone().map(LeadsTo::Session),
        at: s.now(),
    });
    let id = tracker::new_id(&content);
    s.save(Change::Save { id: id.clone(), content, revision: 0 });
    id
}

fn save_stopped<H: ProjectsHost>(s: &mut H, record: &Record, task: &Task, word: String) {
    let content = Content::Task(Box::new(Task { state: TaskState::Failed, ..task.clone() }));
    let ticket = s.save(Change::Save { id: record.id.clone(), content, revision: record.revision });
    let stop = Stopping { task: record.id.clone(), word, ticket: Some(ticket), from: record.revision };
    s.projects_mut().asks.stopping.push(stop);
}

pub fn can_stop<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    runs(task) && !stopping(s, record, task) && !starting(s, record) && !in_duel(s, record)
}

/// The button that stops the task `record`.
pub fn stop<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> El {
    let (record, task, of) = (record.clone(), task.clone(), record.id.clone());
    let key = format!("stop-{}", record.id);
    let button = small(s.look(), &key, "Stop").label(format!("Stop this task: {}", task.goal));
    let pressed = key.clone();
    let button = button.help("Stop this task").on_press(move |s: &mut H, _: &mut Tx| {
        // The second of two clicks can come before the button is gone.
        if stopping(s, &record, &task) {
            return;
        }
        if !settled::settled(s, &pressed) {
            return settled::miss(s, &record.id, &pressed);
        }
        stop_now(s, &record, &task);
    });
    settled::follow_as::<H>(button, key, &of)
}

/// Stops the task `record`.
pub fn stop_now<H: ProjectsHost>(s: &mut H, record: &Record, task: &Task) {
    if stopping(s, record, task) {
        return;
    }
    // Its agent would go on, and the task stand there as stopped.
    if s.store().offline.is_some() {
        return s.say("The agents can't be reached, so the task can't be stopped right now.".into());
    }
    // Without the plugin the window ends its run, as the button in its conversation does. "stopping…" stands
    // there until it has ended.
    if nobody_for(s, record, "stop tasks").is_some()
        && let Some(session) = task.session.clone()
    {
        s.send(Command::Stop { session });
    }
    let word = word(s, &record.id, task, Happened::Failed, "Stopped it.");
    save_stopped(s, record, task, word);
}

/// What is kept of what the user agreed to has these words. [`told`] says them so that they are understood.
const SETTINGS: &str = "What the settings allow";
const WORKTREE: &str = "A new worktree of ";
const BRANCH: &str = ", on the branch ";

/// What the task gives its agent, as its record says it, each with its name. Any agent can write an event about a task, so
/// what one says about it can't stand in for this.
fn gives(task: &Task) -> Vec<(&'static str, String)> {
    let mode = match task.permissions {
        Some(PermissionMode::FullAccess) => "Full access: it runs commands and changes files without asking",
        Some(PermissionMode::AcceptEdits) => {
            "It changes files by itself, except secrets such as .env, and asks before other things"
        }
        Some(PermissionMode::AskFirst) => "It asks before commands and changes",
        None => SETTINGS,
    };
    let model = task.model.as_ref().map(|model| {
        let effort = model.effort.as_ref().map(|effort| format!(", {effort}")).unwrap_or_default();
        format!("{}/{}{effort}", model.provider, model.id)
    });
    let place = match &task.place {
        Place::Folder(folder) => folder.clone(),
        Place::NewWorktree { of, branch: Some(branch) } => format!("{WORKTREE}{of}{BRANCH}{branch}"),
        Place::NewWorktree { of, branch: None } => format!("{WORKTREE}{of}"),
    };
    let all = [
        ("Permissions", Some(mode.to_owned())),
        ("Role", task.agent.clone()),
        ("Model", model),
        ("Place", Some(place)),
        ("Check", Some(task.check.clone()).filter(|check| !check.is_empty())),
        ("Issue", task.issue.clone()),
    ];
    all.into_iter().filter_map(|(name, words)| Some((name, words?))).collect()
}

/// The name of a part of what a task gives, as the user reads it. What they agreed to is kept under the other one, which
/// therefore never changes.
fn told_name(part: &str) -> &str {
    match part {
        "Place" => "Works in",
        "Check" => "Done when",
        _ => part,
    }
}

/// What a part says, as the user reads it. As above, it is kept with other words.
fn told(part: &str, words: &str) -> String {
    match part {
        "Permissions" if words == SETTINGS => "Default permissions".to_owned(),
        "Place" => match words.strip_prefix(WORKTREE) {
            // Only what a program puts in names a branch, and always after the folder.
            Some(of) => match of.rsplit_once(BRANCH) {
                Some((of, branch)) => format!("A separate copy of {of} (Git worktree), on the branch {branch}"),
                None => format!("A separate copy of {of} (Git worktree)"),
            },
            None => words.to_owned(),
        },
        _ => words.to_owned(),
    }
}

/// All that a task says about what its agent does and may do, by the name of each part.
pub fn parts(task: &Task) -> BTreeMap<String, String> {
    let gives = gives(task).into_iter().map(|(name, words)| (name.to_owned(), words));
    gives.chain([("Goal".to_owned(), task.goal.clone())]).collect()
}

/// What whoever starts a task fills in or puts elsewhere, such as in a worktree of its own.
const FILLED_IN: [&str; 3] = ["Role", "Model", "Place"];

/// The check that the plugin gives a task that has none, from `team/config/opencode.json`. Any other one is an order that
/// somebody wrote, and is said. So is that of a user who changed it there.
pub const USUAL_CHECK: &str = "The project's own checks pass, and a pull request is open";

/// Remembers what the user agreed to: a task that they made or started, and what they changed about it themselves. Whoever
/// only moves a task hasn't read the rest. The tracker keeps only the last change, and that is
/// often the plugin's, which notes the session.
fn agrees<H: ProjectsHost>(s: &mut H, records: &[Record]) {
    let mut agreed: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    let before = s.projects().kept().untaken.clone();
    let mut untaken = before.clone();
    let started: HashMap<String, Time> = users_words(s)
        .into_iter()
        .filter(|(_, (what, _))| *what == Happened::Started)
        .map(|(task, (_, at))| (task.to_owned(), at))
        .collect();
    for record in records {
        let Content::Task(task) = &record.content else { continue };
        let now = parts(task);
        let kept = s.projects().kept().agreed.get(&record.id).cloned();
        let asks = &mut s.projects_mut().asks;
        let seen = asks.seen.insert(record.id.clone(), now.clone());
        let was_started = untaken.remove(&record.id);
        let theirs = record.changed.by == Author::User;
        let word = started.get(&record.id).is_some_and(|at| (0..=AT_ONCE).contains(&(record.changed.at - at)));
        let starts = theirs && word && task.state == TaskState::Working;
        if theirs && (starts || was_started) && task.state == TaskState::Working && task.session.is_none() {
            untaken.insert(record.id.clone());
        }
        let made = theirs && kept.is_none() && record.made.by == Author::User;
        if starts || made {
            asks.changed.remove(&record.id);
            agreed.push((record.id.clone(), now));
            continue;
        }
        let Some(mut kept) = kept else { continue };
        // Between two lists of all records somebody else can have changed it too, and nobody knows what is whose.
        if let (true, 1, Some(seen)) = (theirs, records.len(), &seen) {
            for name in differing(seen, &now) {
                match now.get(name) {
                    Some(words) => _ = kept.insert(name.clone(), words.clone()),
                    None => _ = kept.remove(name),
                }
                asks.changed.get_mut(&record.id).into_iter().for_each(|who| _ = who.remove(name));
            }
            agreed.push((record.id.clone(), kept));
            continue;
        }
        // Whoever takes the task up right after the user started it does what they asked for.
        let taken = was_started && task.session.is_some();
        if taken {
            for name in FILLED_IN {
                match now.get(name) {
                    Some(words) => _ = kept.insert(name.to_owned(), words.clone()),
                    None => _ = kept.remove(name),
                }
            }
            if !kept.contains_key("Check") && now.get("Check").is_some_and(|check| check == USUAL_CHECK) {
                kept.insert("Check".into(), USUAL_CHECK.into());
            }
        }
        // Only what is different with this change is its author's. Between two lists of all records there can be many.
        let by = (records.len() == 1).then(|| (record.changed.by.clone(), record.changed.at));
        let who = asks.changed.entry(record.id.clone()).or_default();
        let before = seen.unwrap_or_else(|| kept.clone());
        for name in differing(&before, &now) {
            match &by {
                Some(by) => _ = who.insert(name.clone(), by.clone()),
                None => _ = who.remove(name),
            }
        }
        if taken {
            agreed.push((record.id.clone(), kept));
        }
    }
    agreed.retain(|(id, parts)| s.projects().kept().agreed.get(id) != Some(parts));
    if !agreed.is_empty() || untaken != before {
        keep(s, |kept| {
            kept.agreed.extend(agreed);
            // Another window may have kept more since.
            kept.untaken.retain(|id| untaken.contains(id) || !before.contains(id));
            kept.untaken.extend(untaken);
        });
    }
}

/// The names of the parts that aren't the same.
fn differing<'a>(before: &'a BTreeMap<String, String>, now: &'a BTreeMap<String, String>) -> Vec<&'a String> {
    let names: BTreeSet<&String> = before.keys().chain(now.keys()).collect();
    names.into_iter().filter(|name| before.get(*name) != now.get(*name)).collect()
}

/// Whether the program for tasks fills in the part `name` of an attempt in the user's duel, which they had left open. Then nobody
/// changed it: the usual check, and with the choice the model whose attempt it was.
fn fills_in<H: ProjectsHost>(
    s: &H,
    record: &Record,
    before: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
    name: &str,
) -> bool {
    let records = &s.store().records;
    !before.contains_key(name)
        && match name {
            "Check" => {
                now.get(name).is_some_and(|check| check == USUAL_CHECK)
                    && types::blind::duel_of(records, record).is_some()
            }
            "Model" => types::blind::is_model_told(records, record),
            _ => false,
        }
}

/// Says what somebody else changed about what the task gives since the user agreed to it, and who.
pub fn changed_since<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> Option<String> {
    let before = s.projects().kept().agreed.get(&record.id)?;
    let now = parts(task);
    let who = s.projects().asks.changed.get(&record.id);
    // Each one with all that they changed, and apart from that with what the user had left open.
    type By<'a> = (&'static str, Option<&'a (Author, Time)>);
    let mut said: Vec<(By, Vec<String>)> = Vec::new();
    for name in differing(before, &now).into_iter().filter(|name| !fills_in(s, record, before, &now, name)) {
        let words = |parts: &'_ BTreeMap<String, String>| parts.get(name).map(|words| told(name, words));
        let now = words(&now).unwrap_or_else(|| "nothing".into());
        let part = told_name(name);
        let (did, part) = match words(before) {
            Some(was) => ("changed", format!("{part}: {now} (before: {was})")),
            None => ("added", format!("{part}: {now}")),
        };
        let by = (did, who.and_then(|who| who.get(name)));
        match said.iter_mut().find(|(other, _)| *other == by) {
            Some((_, parts)) => parts.push(part),
            None => said.push((by, vec![part])),
        }
    }
    let said = said.into_iter().map(|((did, by), parts)| {
        let who = match by {
            Some((by, at)) => format!("{} {did} this at {}.", name_of(s, by), bits::when(s.now(), *at)),
            None => format!("This was {did} since you agreed to it."),
        };
        let parts: Vec<&str> = parts.iter().map(|part| part.trim_end_matches('.')).collect();
        format!("{who} {}", parts.join(". "))
    });
    let said: Vec<String> = said.collect();
    (!said.is_empty()).then(|| said.join(". "))
}

fn name_of<H: ProjectsHost>(s: &H, author: &Author) -> String {
    match author {
        Author::Agent(session) => whence::agent(s, session),
        Author::Program(name) => name.clone(),
        Author::User => "You".into(),
    }
}

/// The question that counts for the task. Who asked it is who made that record: the tracker says that, and the event only who
/// did it.
/// What its own Worker asked stands before all that others write about the task, and one that the user answers in words
/// stands until somebody did.
fn newest<'a, H: ProjectsHost>(s: &'a H, record: &Record, task: &Task) -> Option<(&'a Record, &'a Event)> {
    let waits = task.state == TaskState::NeedsUser;
    let worker = task.session.as_deref().filter(|_| waits);
    let (mut others, mut own, mut open) = (None, None, None);
    // They come in the order they were made.
    for other in s.store().records.iter() {
        let Content::Event(event) = &other.content else { continue };
        if event.task.as_ref() != Some(&record.id) {
            continue;
        }
        let by = &other.made.by;
        let by_worker = matches!((by, worker), (Author::Agent(session), Some(worker)) if session == worker);
        match event.what {
            Happened::Asked if by_worker => {
                own = Some((other, event));
                if event.asks == Some(tracker::Asks::Answer) {
                    open = own;
                }
            }
            Happened::Asked => others = Some((other, event)),
            Happened::Answered | Happened::Finished | Happened::Failed if by_worker || *by == Author::User => {
                open = None
            }
            Happened::Started if *by == Author::User => open = None,
            // An agent answered it in the user's place.
            Happened::Wrote if !by_worker && leads_to(event, worker) => open = None,
            _ => {}
        }
    }
    open.or(own).or(others)
}

fn leads_to(event: &Event, session: Option<&str>) -> bool {
    matches!((&event.leads_to, session), (Some(LeadsTo::Session(to)), Some(session)) if to == session)
}

/// Whether the Worker of the task is held back until the user agrees to what the task gives now. Only the Worker itself says
/// so, because the card stands in the place of what it asked.
pub fn goes_on<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    let (TaskState::NeedsUser, Some(session)) = (task.state, &task.session) else { return false };
    let Some((asked, event)) = newest(s, record, task) else { return false };
    if asked.made.by != Author::Agent(session.clone())
        || event.asks != Some(tracker::Asks::GoOn)
        || s.store().is_gone(session)
    {
        return false;
    }
    // Until the user agreed to it.
    let after = s.store().records.iter().skip_while(|other| other.id != asked.id);
    let mut after = after.filter(|other| other.made.by == Author::User);
    !after.any(|other| {
        matches!(&other.content, Content::Event(it) if it.what == Happened::Started && it.task.as_ref() == Some(&record.id))
    })
}

/// The goals that stand in the row of many proposals.
const GOALS: usize = 3;
/// The width that its words need beside the buttons.
const ROOM: f32 = 260.0;

/// How the words of an approval begin that is only asked for because of the hold: `format/held.json`.
pub const MISSED: &str = "A change of this task was missed, so it isn't known whether you took something away from it.";

/// The sessions of the Workers whose card for that is shown.
pub fn held<H: ProjectsHost>(s: &H) -> Vec<&str> {
    let held = waiting(s).into_iter().filter(|(.., waits)| *waits == Waits::GoOn);
    held.filter_map(|(_, task, _)| task.session.as_deref()).collect()
}

/// The card for that, when the Worker in `session` is the one. It gives way to what stands below it, down to its buttons.
pub fn go_on<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    let held = waiting(s)
        .into_iter()
        .find(|(_, task, waits)| *waits == Waits::GoOn && task.session.as_deref() == Some(session));
    let card = card(s, held.as_ref()?.0, held.as_ref()?.1, true).shrink().min_h(0.0);
    // One line of what scrolls stays, or nobody could come to its end.
    let least = space::S + 2.0 * space::M + bits::low(s.look(), size::LOW) + space::XS + text::BODY.line_px() + MORE;
    let place = col().key(format!("go-on-{session}")).w_full().min_h(least).shrink_by(GIVES_WAY);
    Some(place.px(space::S).pt(space::S).child(card))
}

/// What the Worker of the task asked last, and who that is. It stands above the text box in which the user answers.
pub fn asked_here<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    let look = s.look();
    let record = waits::answers(s, session)?;
    let Content::Task(task) = &record.content else { unreachable!("only tasks wait") };
    if goes_on(s, record, task) {
        return Some(card(s, record, task, true));
    }
    let (who, words) = match newest(s, record, task) {
        Some((asked, event)) => (name_of(s, &asked.made.by), asked_in(task, event)),
        None => (format!("#{}", s.name(session)), "It needs you, and didn't say why.".to_owned()),
    };
    let words = rune::text(words).selectable(true).font(text::BODY).color(look.text).wrap_anywhere();
    let about = bits::note(look, format!("{who} asks, for the task \u{201c}{}\u{201d}", task.goal));
    // A long one leaves room for the conversation.
    let words = col().w_full().max_h(QUESTION).scroll(rune::ScrollSpec::default()).child(words);
    let asked = col()
        .key("asked-here")
        .role("group")
        .label(format!("{who} asks"))
        .w_full()
        .padding(space::M)
        .gap(space::XS)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(about.wrap_anywhere().max_lines(2))
        .child(words);
    Some(asked)
}

/// The question itself. In front of it can stand the goal of the task, which is shown beside it.
fn asked_in(task: &Task, event: &Event) -> String {
    let words = event.why.as_ref().unwrap_or(&event.text);
    words.strip_prefix(&format!("{}: ", bits::flat(&task.goal))).unwrap_or(words).to_owned()
}

/// What the Worker of the task asked last.
pub fn question<H: ProjectsHost>(s: &H, record: &Record) -> Option<String> {
    let Content::Task(task) = &record.content else { return None };
    newest(s, record, task).map(|(_, event)| asked_in(task, event))
}

/// What an agent wrote last about why the task waits.
fn asked<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> Option<String> {
    let (asked, event) = newest(s, record, task)?;
    Some(format!("{}: {}", name_of(s, &asked.made.by), event.why.as_ref()?))
}

/// How high what a card in a thread says may get. What usual tasks say fits, so that one click answers.
fn room() -> f32 {
    rune::memo::window_size().map_or(QUESTION, |(_, high)| (high * CARD - AROUND).max(QUESTION))
}

/// A task that waits for the user's word. Everything that they agree to stands below the buttons, whole.
/// `in_thread`: there is little room, so what doesn't fit scrolls, the buttons stay in sight, and the task starts only once
/// the end of it was.
pub fn card<H: ProjectsHost>(s: &H, record: &Record, task: &Task, in_thread: bool) -> El {
    let look = s.look();
    let line = |name: &str, words: String, color| {
        let name = bits::note(look, name.to_owned()).w(98.0).shrink_by(0.0);
        let words = rune::text(words).font(text::SMALL).color(color).wrap_anywhere().grow(1.0).min_w(0.0);
        row().w_full().gap(space::S).items_baseline().child(name).child(words)
    };
    let free = task.permissions == Some(PermissionMode::FullAccess);
    let mut gives = gives(task).into_iter().map(|(name, words)| (name, told(name, &words))).map(|(name, words)| {
        line(told_name(name), words, if free && name == "Permissions" { look.waits } else { look.text })
    });
    let rights = gives.next();
    let missed = settled::missed(s, &record.id);
    let missed = missed.map(|words| bits::note(look, words).color(look.waits).wrap_anywhere());
    let goes_on = goes_on(s, record, task);
    let asks = if goes_on { "Continue anyway?" } else { "Start this task?" };
    let title = rune::text(asks).font(text::NAME).color(look.text).nowrap().shrink_by(0.0).key("asks");
    // On a phone the buttons have no room beside it, and it must be read before they are touched.
    let group = || row().flex_wrap().max_w_full().items_center().gap(space::S);
    let badge = (!in_thread).then(|| look::label(look, home::project_of(s, record)));
    let asked_for = group().child(title).children(badge);
    let stop = can_stop(s, record, task).then(|| stop(s, record, task));
    // Somebody can change the task while it is read.
    let key = format!("gives-{}-{}", record.id, record.revision);
    let start = if in_thread { start_once_read(s, record, task, &key) } else { start(s, record, task) };
    let buttons = group().children(stop).child(start);
    let goal = rune::text(task.goal.clone()).font(text::BODY).color(look.text).wrap_anywhere();
    // A task that a Coordinator started, for example.
    let unknown = goes_on && !s.projects().kept().agreed.contains_key(&record.id);
    let unknown = unknown.then(|| line("Changed", UNKNOWN.to_owned(), look.waits));
    let changed = unknown.or_else(|| changed_since(s, record, task).map(|words| line("Changed", words, look.waits)));
    // It begins with what the user mustn't miss. A goal can be long, and an agent wrote it.
    let first = rights.into_iter().chain(changed).chain([goal]);
    let said = asked(s, record, task).map(|words| said(s, &record.id, words));
    let all = col().w_full().shrink_by(0.0).gap(space::XS).children(first).children(gives).children(said);
    let all = if in_thread { scrolls(s, key, room(), all) } else { all };
    col()
        .key(format!("waits-{}", record.id))
        .role("group")
        .label(format!("{asks} {}", task.goal))
        .w_full()
        .padding(space::M)
        .gap(space::XS)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(
            row()
                .w_full()
                .shrink_by(0.0)
                .flex_wrap()
                .items_center()
                .gap(space::S)
                .child(asked_for.grow(1.0))
                .child(buttons),
        )
        .children(missed)
        .child(all)
}

/// Many tasks that `agent` proposes, in one row. It opens to a card for each.
pub fn proposals<H: ProjectsHost>(s: &H, agent: &str, tasks: &[(&Record, &Task)]) -> El {
    let look = s.look();
    let key = format!("proposals-{agent}-{}", tasks[0].1.project);
    let open = s.projects().asks.unfolded.contains(&key);
    let title = format!("{} proposes {} tasks", whence::agent(s, agent), tasks.len());
    let goals: Vec<String> = tasks.iter().take(GOALS).map(|(_, task)| bits::flat(&task.goal)).collect();
    let goals = goals.join(" · ");
    let turns = key.clone();
    let head = bits::pressable(look, key.clone(), format!("{title}: {goals}"))
        .expanded(open)
        .grow(1.0)
        .flex_basis(ROOM)
        .min_w(0.0)
        .min_h(look.row)
        .gap(space::S)
        .child(bits::glyph(look, if open { &bits::DOWN } else { &bits::RIGHT }, 14.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(rune::text(title.clone()).font(text::NAME).color(look.text).max_lines(2).wrap_anywhere())
                .child(bits::note(look, goals).truncate()),
        )
        .on_press(move |s: &mut H, _: &mut Tx| {
            let unfolded = &mut s.projects_mut().asks.unfolded;
            if !unfolded.remove(&turns) {
                unfolded.insert(turns.clone());
            }
        });
    let missed = settled::missed(s, &key).map(|words| bits::note(look, words).color(look.waits).wrap_anywhere());
    let cards = open.then(|| tasks.iter().map(|(record, task)| card(s, record, task, false)));
    col()
        .key(format!("waits-{key}"))
        .role("group")
        .label(title)
        .w_full()
        .padding(space::M)
        .gap(space::S)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(
            row()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap(space::S)
                .child(head)
                .child(look::label(look, home::project_of(s, tasks[0].0)))
                .child(reject_all(s, key, tasks)),
        )
        .children(missed)
        .children(cards.into_iter().flatten())
}

/// Rejects all of them but those that have just come or changed: they stay, and it is said. For a day the others are among
/// the tasks, with "Start again".
fn reject_all<H: ProjectsHost>(s: &H, of: String, tasks: &[(&Record, &Task)]) -> El {
    let shown: Vec<(Record, Task)> = tasks.iter().map(|(record, task)| ((*record).clone(), (*task).clone())).collect();
    let key = format!("reject-{of}");
    let pressed = key.clone();
    let button = small(s.look(), &key, "Reject all").on_press(move |s: &mut H, _: &mut Tx| {
        if !settled::settled(s, &pressed) {
            return settled::miss(s, &of, &pressed);
        }
        // One that has just come or changed is in `shown` too, and nobody has read it yet.
        let (read, new): (Vec<_>, Vec<_>) = shown.iter().partition(|(record, _)| settled::read(s, &record.id));
        if !new.is_empty() {
            settled::miss(s, &of, &pressed);
        }
        for (record, task) in read {
            // Somebody may have been faster with this one, and deleted it.
            let same = s.store().records.get(&record.id).is_some_and(|now| now.revision == record.revision);
            if same && can_stop(s, record, task) {
                let word = word(s, &record.id, task, Happened::Failed, "Rejected it.");
                save_stopped(s, record, task, word);
            }
        }
    });
    settled::follow::<H>(button, key)
}

/// What an agent says about it, folded to one line: most of it says again what the rows above say for sure.
fn said<H: ProjectsHost>(s: &H, id: &str, words: String) -> El {
    let look = s.look();
    let open = s.projects().asks.is_unfolded(id);
    let name = bits::note(look, "An agent says").w(98.0).shrink_by(0.0);
    let text = rune::text(if open { words.clone() } else { bits::flat(&words) });
    let text = text.font(text::SMALL).color(look.muted).grow(1.0).min_w(0.0);
    let text = if open { text.wrap_anywhere() } else { text.truncate() };
    let key = format!("said-{id}");
    let turns = id.to_owned();
    let help = if open { "Show one line of it" } else { "Show all of it" };
    let row = bits::pressable(look, key, format!("An agent says {words}"));
    // For a finger one line is higher than its words.
    let row = if open { row.items_baseline() } else { row.items_center() };
    row.help(help)
        .w_full()
        .gap(space::S)
        .child(name)
        .child(text)
        .child(bits::note(look, if open { "Less" } else { "More" }).shrink_by(0.0))
        .on_press(move |s: &mut H, _: &mut Tx| {
            s.projects_mut().asks.turn(&turns);
        })
}

/// `what` with a line under it that says so while not all of it is in sight.
pub fn scrolls<H: ProjectsHost>(s: &H, key: String, most: f32, what: El) -> El {
    let look = s.look();
    let more = s.projects().asks.ends.get(&key).map(|end| match end {
        true => bits::note(look, "The end"),
        false => bits::note(look, "More below, scroll to read it").color(look.waits),
    });
    let area = col().key(key.clone()).w_full().max_h(most).min_h(text::BODY.line_px()).shrink();
    let area = area.scroll(rune::ScrollSpec::default());
    let area = area.on_at_bottom(move |s: &mut H, end| {
        let asks = &mut s.projects_mut().asks;
        // What fits is at its end from the start, and has no line under it.
        if !end || asks.ends.contains_key(&key) {
            asks.ends.insert(key.clone(), end);
            if end {
                asks.ended.insert(key.clone());
            }
        }
    });
    let more = more.map(|line| line.shrink_by(0.0));
    col().w_full().min_h(0.0).shrink().gap(space::XS).child(area.child(what)).children(more)
}

/// What the card says when there is nothing to compare the task with.
const UNKNOWN: &str =
    "This app doesn't know what you agreed to before, so it can't say what is different now. Read all of it.";

/// The button that starts the task `record`.
pub fn start<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> El {
    let name = starts_as(task);
    let (this, task, id) = (record.clone(), task.clone(), record.id.clone());
    let key = format!("start-{id}");
    let pressed = key.clone();
    let button = small(s.look(), &key, name).label(format!("{name}: {}", task.goal));
    let button = button.help("Gives this task to an agent").on_press(move |s: &mut H, _: &mut Tx| {
        // The second of two clicks can come before the button is gone.
        if starting(s, &this) {
            return;
        }
        let id = &this.id;
        if !settled::settled(s, &pressed) || !settled::read(s, id) || steady::hides(s, id, &parts(&task)) {
            return settled::miss(s, id, &pressed);
        }
        start_now(s, &this, &task);
    });
    settled::follow_as::<H>(button, key, &id)
}

/// What the button that starts the task says.
pub fn starts_as(task: &Task) -> &'static str {
    match task.state {
        TaskState::Failed => "Start again",
        TaskState::NeedsUser if task.session.is_some() => "Continue",
        _ => "Start",
    }
}

/// The button that starts the task, whose words scroll as `key`. An agent can write them, so the user agrees to them only once
/// their end was in sight.
pub fn start_once_read<H: ProjectsHost>(s: &H, record: &Record, task: &Task, key: &str) -> El {
    if s.projects().asks.is_read(key) {
        return start(s, record, task);
    }
    let name = starts_as(task);
    small(s.look(), &format!("unread-{}", record.id), name)
        .label(format!("{name}, after you have read all of it: {}", task.goal))
        .help("Scroll to the end of the task first")
        .opacity(0.5)
        .on_press({
            // A low window with other things in it can leave no room to scroll there.
            let home = if goes_on(s, record, task) { " The card on Home shows all of it." } else { "" };
            move |s: &mut H, _: &mut Tx| {
                s.say(format!("Read the task to its end first: there is more below.{home}"));
            }
        })
}

/// Whether the user has seen all that the task gives now: they made it or agreed to it, and nobody changed it since.
pub fn knows<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    s.projects().kept().agreed.get(&record.id) == Some(&parts(task))
}

/// Shows what the task gives, in place of the button that starts it.
pub fn look_first<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> El {
    let name = starts_as(task);
    let id = record.id.clone();
    let key = format!("look-{id}");
    let button = small(s.look(), &key, &format!("{name}…")).label(format!("{name}…: {}", task.goal));
    let (of, pressed) = (id.clone(), key.clone());
    let button = button.help("Shows what it gives the agent first").on_press(move |s: &mut H, _: &mut Tx| {
        if settled::settled(s, &pressed) { task::show_all(s, &of, true) } else { settled::miss(s, &of, &pressed) }
    });
    settled::follow_as::<H>(button, key, &id)
}

/// Gives the task to an agent, in the user's name.
pub fn start_now<H: ProjectsHost>(s: &mut H, record: &Record, task: &Task) {
    if starting(s, record) {
        return;
    }
    // Without anybody to start it, it would stand there as one that is worked on.
    if let Some(why) = nobody_for(s, record, "start tasks") {
        return s.say(why);
    }
    // The plugin for tasks gives it to an agent, and puts the session in. One that ended goes on where it was.
    let session = task.session.clone().filter(|_| matches!(task.state, TaskState::Failed | TaskState::NeedsUser));
    let task = Task { state: TaskState::Working, session, ..task.clone() };
    let word = word(s, &record.id, &task, Happened::Started, "Started it.");
    let content = Content::Task(Box::new(task));
    let ticket = s.save(Change::Save { id: record.id.clone(), content, revision: record.revision });
    s.projects_mut().asks.starting.insert(ticket, Starting { task: record.id.clone(), word });
}
