//! What Home asks of agents: a new report of a project, and the start of a task.

use std::collections::{BTreeSet, HashMap, HashSet};

use look::{Look, corner, space, text};
use rune::{El, Tx, col, row, spacer};
use types::agents::{PermissionMode, Place};
use types::tracker::{Author, Change, Content, Happened, Record, Task, TaskState, Update as Tracked};
use types::{ShortcutKind, Ticket, Time, Update};

use crate::channels::COORDINATOR;
use crate::{ProjectsHost, bits, home, settled};

/// How long a report is waited for. An agent has to write it, after what it does now.
const WAITS: Time = 10 * bits::MINUTE;

/// How long the plugin may take until a task that was started has a session. It looks every two seconds.
const TAKES: Time = bits::MINUTE;

/// The command that the team's plugin for tasks brings along. A server that has it starts tasks too.
pub const UPDATE_NOW: &str = "update-now";

#[derive(Default)]
pub struct Asks {
    /// The reports that were asked for, by the folder of the project.
    reports: HashMap<String, Asked>,
    wanted: Vec<Wanted>,
    /// The tasks that the user started, until the tracker answers.
    starting: HashMap<Ticket, String>,
    /// The folders whose catalogs came since the server was away. `None`: it never was.
    read_again: Option<HashSet<String>>,
    /// When something will have been waited for long enough.
    next: Option<Time>,
    /// The folders of the projects whose record can't be made, because somebody removed it.
    removed: BTreeSet<String>,
}

struct Asked {
    at: Time,
    /// The message that asks, once it was sent.
    message: Option<String>,
    problem: Option<String>,
}

/// A report that the user wants: `session` is the conversation of the project's Coordinator. The window runs
/// [`UPDATE_NOW`] there and says with [`sent`] as which message.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub home: String,
    pub session: String,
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
        Update::Offline(_) => return s.projects_mut().asks.read_again = Some(HashSet::new()),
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
        Tracked::Done(ticket) | Tracked::Refused { ticket, .. } => _ = asks.starting.remove(ticket),
        Tracked::Record(record) => came(s, record),
        // After the tracker was away, one that came meanwhile is among all.
        Tracked::All(records) => records.iter().for_each(|record| came(s, record)),
        _ => {}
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
    let waits = s.projects().asks.reports.values().filter(|asked| asked.problem.is_none());
    let reports = waits.map(|asked| asked.at + WAITS);
    let tasks = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Task(task) if task.state == TaskState::Working && task.session.is_none() => {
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
    before.is_some_and(|before| before <= now)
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
    (!names.is_empty()).then(|| format!("Removed from the work tracker, so without tasks and reports: {names}."))
}

/// The folder of the project that a record belongs to.
pub fn home_of<'a, H: ProjectsHost>(s: &'a H, record: &Record) -> Option<&'a str> {
    let project = s.store().records.get(record.content.project()?)?;
    match &project.content {
        Content::Project(project) => Some(&project.directory),
        _ => None,
    }
}

/// The latest conversation of the project with its Coordinator.
pub fn coordinator<'a, H: ProjectsHost>(s: &'a H, home: &str) -> Option<&'a str> {
    let all = s.store().conversations(home).into_iter();
    let theirs = all.filter(|info| info.agent.as_deref() == Some(COORDINATOR));
    theirs.max_by_key(|info| (info.created, &info.id)).map(|info| &*info.id)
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
        return s.say("This project has no conversation with a coordinator any more.".into());
    };
    let asked = Asked { at: s.now(), message: None, problem: None };
    let asks = &mut s.projects_mut().asks;
    asks.reports.insert(home.to_owned(), asked);
    asks.wanted.push(Wanted { home: home.to_owned(), session });
}

/// "Update now" for the project in the folder `home`, or how it stands with the report that was asked for.
pub fn update_now<H: ProjectsHost>(s: &H, home: &str) -> El {
    let look = s.look();
    let asked = s.projects().asks.reports.get(home);
    let words = match asked {
        Some(Asked { problem: Some(why), .. }) => Some(format!("It couldn't be asked: {why}")),
        Some(Asked { at, .. }) if s.now() - at >= WAITS => Some("No report came.".to_owned()),
        Some(_) => return bits::note(look, "Asked for a report"),
        None => None,
    };
    let home = home.to_owned();
    let button = small(look, &format!("update-{home}"), "Update now")
        .help("Asks the project's coordinator for a report")
        .on_press(move |s: &mut H, _: &mut Tx| ask(s, &home));
    row()
        .items_center()
        .gap(space::S)
        .min_w(0.0)
        .shrink()
        .children(words.map(|words| bits::note(look, words).wrap_anywhere().shrink().min_w(0.0)))
        .child(button)
}

fn small(look: &Look, key: &str, words: &str) -> El {
    look::button(look, key, words).h(bits::low(look, 24.0)).fill(look.selected).shrink_by(0.0)
}

/// Whether the user started the task `record` and the tracker hasn't answered yet.
pub fn starting<H: ProjectsHost>(s: &H, record: &Record) -> bool {
    s.projects().asks.starting.values().any(|id| *id == record.id)
}

/// The folders of the projects that something can be asked of here. The window reads their catalogs, because only they tell
/// whether the server has the plugin that does it.
pub fn need_catalogs<H: ProjectsHost>(s: &H) -> BTreeSet<String> {
    let starts = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Task(task) if can_start(s, record, task) => home_of(s, record),
        _ => None,
    });
    starts.chain(can_report(s)).map(str::to_owned).collect()
}

/// Why nobody would do now what is asked of the project in the folder `home`: `what`, such as "start tasks".
fn nobody_would<H: ProjectsHost>(s: &H, home: &str, what: &str) -> Option<String> {
    let unknown = || Some(format!("The window doesn't know yet whether the server can {what}. Try again in a moment."));
    if s.store().offline.is_some() {
        return Some(format!("The server can't be reached, so nobody would {what}."));
    }
    // It may be another server, or the same one without the plugin.
    if s.projects().asks.read_again.as_ref().is_some_and(|read| !read.contains(home)) {
        return unknown();
    }
    match s.store().catalog(home) {
        None => unknown(),
        Some(Err(why)) => Some(format!("Whether the server can {what} couldn't be read: {why}")),
        Some(Ok(catalog)) => {
            let has = |one: &types::Shortcut| one.kind == ShortcutKind::Command && one.name == UPDATE_NOW;
            let words = format!("The server can't {what}, because the team's plugin for tasks isn't there.");
            (!catalog.shortcuts.iter().any(has)).then_some(words)
        }
    }
}

/// Whether the task waits for the user's word: they started it, and it may give more than an agent may give.
fn waits(task: &Task) -> bool {
    task.state == TaskState::NeedsUser && task.session.is_none()
}

/// The tasks that wait for the user's word. The others that need the user have a conversation where they are answered.
pub fn waiting<H: ProjectsHost>(s: &H) -> impl Iterator<Item = (&Record, &Task)> {
    let tasks = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Task(task) => Some((record, &**task)),
        _ => None,
    });
    tasks.filter(|(record, task)| waits(task) && !starting(s, record) && !in_duel(s, record))
}

/// The task belongs to a duel that isn't decided. The one that was given has no Worker of its own, and nothing may show
/// which model has which attempt. Both stand under "Duels".
fn in_duel<H: ProjectsHost>(s: &H, record: &Record) -> bool {
    s.store().records.iter().any(|other| {
        let Content::Duel(duel) = &other.content else { return false };
        duel.choice.is_none() && (duel.task == record.id || duel.attempts.contains(&record.id))
    })
}

/// The task was started long ago, and nobody took it.
pub fn left<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    task.state == TaskState::Working && task.session.is_none() && s.now() - record.changed.at >= TAKES
}

pub fn can_start<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    let fits = task.state == TaskState::Next || waits(task) || left(s, record, task);
    fits && !starting(s, record) && !in_duel(s, record)
}

/// What the task gives its agent, as its record says it, each with its name. Any agent can write an event about a task, so
/// what one says about it can't stand in for this.
fn gives(task: &Task) -> Vec<(&'static str, String)> {
    let mode = match task.permissions {
        Some(PermissionMode::FullAccess) => "Full access: it runs commands and changes files without asking",
        Some(PermissionMode::AcceptEdits) => "It changes files by itself, and asks before other things",
        Some(PermissionMode::AskFirst) => "It asks before commands and changes",
        None => "What the settings allow",
    };
    let model = task.model.as_ref().map(|model| {
        let effort = model.effort.as_ref().map(|effort| format!(", {effort}")).unwrap_or_default();
        format!("{}/{}{effort}", model.provider, model.id)
    });
    let place = match &task.place {
        Place::Folder(folder) => folder.clone(),
        Place::NewWorktree { of, branch: Some(branch) } => format!("A new worktree of {of}, on the branch {branch}"),
        Place::NewWorktree { of, branch: None } => format!("A new worktree of {of}"),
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

/// What an agent wrote last about why the task waits.
fn asked<H: ProjectsHost>(s: &H, record: &Record) -> Option<String> {
    let asked = s.store().records.iter().filter_map(|other| match &other.content {
        Content::Event(event) if event.what == Happened::Asked && event.task.as_ref() == Some(&record.id) => {
            Some((&other.made.by, event))
        }
        _ => None,
    });
    // They come in the order they were made. The tracker says who made one, and the event only who did something.
    let (by, event) = asked.last()?;
    let by = match by {
        Author::Agent(session) => format!("#{}", s.name(session)),
        Author::Program(name) => name.clone(),
        Author::User => "You".into(),
    };
    Some(format!("{by}: {}", event.why.as_ref()?))
}

/// The tasks that wait for the user's word as rows of Home. Everything that they agree to stands beside the button, whole.
pub fn rows<H: ProjectsHost>(s: &H) -> Vec<El> {
    let look = s.look();
    let line = |name: &str, words: String, color| {
        let name = bits::note(look, name.to_owned()).w(84.0).shrink_by(0.0);
        let words = rune::text(words).font(text::SMALL).color(color).wrap_anywhere().grow(1.0).min_w(0.0);
        row().w_full().gap(space::S).items_baseline().child(name).child(words)
    };
    let rows = waiting(s).map(|(record, task)| {
        let free = task.permissions == Some(PermissionMode::FullAccess);
        let gives = gives(task)
            .into_iter()
            .map(|(name, words)| line(name, words, if free && name == "Permissions" { look.waits } else { look.text }));
        let title = rune::text(format!("Start it like that? {}", task.goal)).font(text::NAME).color(look.text);
        col()
            .key(format!("waits-{}", record.id))
            .w_full()
            .padding(space::M)
            .gap(space::XS)
            .radius(corner::ROW)
            .fill(look.raised)
            .child(
                row()
                    .w_full()
                    .items_start()
                    .gap(space::S)
                    .child(title.wrap_anywhere().shrink().min_w(0.0))
                    .child(look::badge(look, home::project_of(s, record)))
                    .child(spacer())
                    .children(start(s, record, task)),
            )
            .children(gives)
            .children(asked(s, record).map(|words| line("An agent says", words, look.muted)))
    });
    rows.collect()
}

/// The button that starts the task `record`, when it can be started.
pub fn start<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> Option<El> {
    if !can_start(s, record, task) {
        return None;
    }
    let look = s.look();
    // The plugin for tasks gives it to an agent, and puts the session in.
    let content = Content::Task(Box::new(Task { state: TaskState::Working, session: None, ..task.clone() }));
    let (id, revision, this) = (record.id.clone(), record.revision, record.clone());
    let button = small(look, &format!("start-{id}"), "Start").label(format!("Start this task: {}", task.goal));
    Some(button.help("Start this task").on_press(move |s: &mut H, _: &mut Tx| {
        if !settled::settled(s) {
            return;
        }
        // Without anybody to start it, it would stand there as one that is worked on.
        let why = match home_of(s, &this) {
            Some(home) => nobody_would(s, home, "start tasks"),
            None => Some("The work tracker doesn't know the project of this task.".into()),
        };
        if let Some(why) = why {
            return s.say(why);
        }
        let ticket = s.save(Change::Save { id: id.clone(), content: content.clone(), revision });
        s.projects_mut().asks.starting.insert(ticket, id.clone());
    }))
}
