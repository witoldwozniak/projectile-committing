//! What Home asks of agents: a new report of a project, and the start of a task.

use std::collections::{BTreeSet, HashMap, HashSet};

use look::{Look, space};
use rune::{El, Tx, row};
use types::tracker::{Change, Content, Happened, Record, Task, TaskState, Update as Tracked};
use types::{ShortcutKind, Ticket, Time, Update};

use crate::channels::COORDINATOR;
use crate::{ProjectsHost, bits};

/// How long a report is waited for. An agent has to write it, after what it does now.
const WAITS: Time = 10 * bits::MINUTE;

/// The command that the team's plugin for tasks brings along. A server that has it starts tasks too.
pub const UPDATE_NOW: &str = "update-now";

#[derive(Default)]
pub struct Asks {
    /// The reports that were asked for, by the folder of the project.
    reports: HashMap<String, Asked>,
    wanted: Vec<Wanted>,
    /// The tasks that the user started, until the tracker answers.
    starting: HashMap<Ticket, String>,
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
    let Update::NotSent { message, why, .. } = update else { return };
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
        Tracked::Record(record) if matches!(record.content, Content::Report(_)) => {
            let home = home_of(s, record).map(str::to_owned);
            let made = record.made.at;
            let reports = &mut s.projects_mut().asks.reports;
            if let Some(home) = home.filter(|home| reports.get(home).is_some_and(|asked| made >= asked.at)) {
                reports.remove(&home);
            }
        }
        _ => {}
    }
}

/// Redraws when a report was waited for long enough.
pub fn poll<H: ProjectsHost>(s: &H, tx: &mut Tx) {
    let waits = s.projects().asks.reports.values().filter(|asked| asked.problem.is_none());
    let left = waits.map(|asked| asked.at + WAITS - s.now()).filter(|left| *left > 0).min();
    if let Some(left) = left {
        tx.wake_after(std::time::Duration::from_millis(left as u64 + 1));
    }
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
        .children(words.map(|words| bits::note(look, words).wrap()))
        .child(button)
}

fn small(look: &Look, key: &str, words: &str) -> El {
    look::button(look, key, words).h(bits::low(look, 24.0)).fill(look.selected).shrink_by(0.0)
}

/// Whether the user started the task `record` and the tracker hasn't answered yet.
pub fn starting<H: ProjectsHost>(s: &H, record: &Record) -> bool {
    s.projects().asks.starting.values().any(|id| *id == record.id)
}

/// The folders of the projects with a task that can be started. The window reads their catalogs, because only they tell
/// whether anybody would start it.
pub fn have_tasks_to_start<H: ProjectsHost>(s: &H) -> BTreeSet<String> {
    let waits = |record: &&Record| match &record.content {
        Content::Task(task) => match task.state {
            TaskState::Next => true,
            TaskState::NeedsUser => task.session.is_none(),
            _ => false,
        },
        _ => false,
    };
    s.store().records.iter().filter(waits).filter_map(|record| home_of(s, record)).map(str::to_owned).collect()
}

/// Why nobody would start the task `record`. It would then stand there as one that is worked on, for good.
fn cannot_start<H: ProjectsHost>(s: &H, record: &Record) -> Option<String> {
    let Some(home) = home_of(s, record) else {
        return Some("The work tracker doesn't know the project of this task.".into());
    };
    match s.store().catalog(home) {
        None => Some("The window doesn't know yet whether the server can start tasks. Try again in a moment.".into()),
        Some(Err(why)) => Some(format!("Whether the server can start tasks couldn't be read: {why}")),
        Some(Ok(catalog)) => {
            let starts = |one: &types::Shortcut| one.kind == ShortcutKind::Command && one.name == UPDATE_NOW;
            let words = "The server can't start tasks, because the team's plugin for them isn't there.";
            (!catalog.shortcuts.iter().any(starts)).then(|| words.into())
        }
    }
}

/// What the task `record` gives its agent, when the user has to read that before it starts: they started it, and an agent
/// may have written that it gives more than agents may give. Starting it again is the user's word.
pub fn gives<'a, H: ProjectsHost>(s: &'a H, record: &Record, task: &Task) -> Option<&'a str> {
    if task.state != TaskState::NeedsUser || task.session.is_some() {
        return None;
    }
    let asked = s.store().records.iter().filter_map(|other| match &other.content {
        Content::Event(event) if event.what == Happened::Asked && event.task.as_ref() == Some(&record.id) => {
            Some(event)
        }
        _ => None,
    });
    // They come in the order they were made.
    asked.last().and_then(|event| event.why.as_deref())
}

/// The button that starts the task `record`, when it can be started.
pub fn start<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> Option<El> {
    let can = task.state == TaskState::Next || gives(s, record, task).is_some();
    if !can || starting(s, record) {
        return None;
    }
    let look = s.look();
    // The plugin for tasks gives it to an agent, and puts the session in.
    let content = Content::Task(Box::new(Task { state: TaskState::Working, session: None, ..task.clone() }));
    let (id, revision, this) = (record.id.clone(), record.revision, record.clone());
    let button = small(look, &format!("start-{id}"), "Start").label(format!("Start this task: {}", task.goal));
    Some(button.help("Start this task").on_press(move |s: &mut H, _: &mut Tx| {
        if let Some(why) = cannot_start(s, &this) {
            return s.say(why);
        }
        let ticket = s.save(Change::Save { id: id.clone(), content: content.clone(), revision });
        s.projects_mut().asks.starting.insert(ticket, id.clone());
    }))
}
