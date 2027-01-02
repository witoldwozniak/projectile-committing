//! What went wrong, on Home: tasks and conversations that failed, and messages that weren't sent. Each stays there until the
//! user has opened it or put it away, or it goes on. The time alone never takes one away.

use std::collections::BTreeMap;

use host::Place;
use look::{Mark, size, space};
use rune::{El, Tx, col, row, spacer};
use serde::{Deserialize, Serialize};
use types::tracker::{Content, Record, Task, TaskState};
use types::{State as Doing, Time};

use crate::shelf::{self, List};
use crate::{ProjectsHost, asks, bits, doing, home, keep, settled, task, waits, work};

/// How many of them Home shows before the rest is asked for.
const FEW: usize = 5;

/// What the user has seen of it, for the next window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    /// Tasks that failed before this aren't told of any more: nobody kept then whether the user had seen them.
    pub since: Option<Time>,
    /// When the user opened or put away each one that failed, by its task or its session.
    pub at: BTreeMap<String, Time>,
}

pub enum Wrong<'a> {
    Task(&'a Record, &'a Task),
    /// A conversation or a thread that failed, or has a message that wasn't sent.
    Session(&'a str, Doing),
}

impl Wrong<'_> {
    pub fn id(&self) -> &str {
        match self {
            Wrong::Task(record, _) => &record.id,
            Wrong::Session(session, _) => session,
        }
    }
}

/// When the user opened or put away the task or session `id`.
pub fn seen<H: ProjectsHost>(s: &H, id: &str) -> Option<Time> {
    s.projects().kept().failures.at.get(id).copied()
}

/// Whether the task failed and the user hasn't seen that. One that they stopped didn't fail.
pub fn stands<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    let records = &s.store().records;
    if task.state != TaskState::Failed || records.was_stopped(&record.id) {
        return false;
    }
    let since = s.projects().kept().failures.since.unwrap_or_else(|| s.now() - bits::DAY);
    let ended = records.ended(record).unwrap_or(record.changed.at);
    ended > since && seen(s, &record.id).is_none_or(|seen| ended > seen)
}

/// Whether it is told here how the task ended, and not among what ended since the user left.
pub fn tells<H: ProjectsHost>(s: &H, id: &str) -> bool {
    let Some(record) = s.store().records.get(id) else { return false };
    matches!(&record.content, Content::Task(task) if task.state == TaskState::Failed) && !home::is_removed(s, record)
}

/// All of it, what wasn't sent first. What stands under "Needs you" isn't among it, such as what is left in a project that the
/// user took off the list.
pub fn all<H: ProjectsHost>(s: &H) -> Vec<Wrong<'_>> {
    let store = s.store();
    let projects = &store.projects;
    let (duels, above) = (types::blind::parts(&store.records), waits::tasks_above(s));
    let unheard = projects.order().iter().flat_map(|home| s.written_in(home));
    let mut sessions: Vec<(Time, Wrong)> = unheard
        .filter(|id| store.session(id).is_none() && doing::state(s, id) == Doing::Unsent)
        .map(|id| (Time::MAX, Wrong::Session(id, Doing::Unsent)))
        .collect();
    for info in store.sessions().filter(|info| info.archived.is_none()) {
        let state = doing::state(s, &info.id);
        if !matches!(state, Doing::Unsent | Doing::Failed) {
            continue;
        }
        if doing::home_of(s, &info.id).is_none_or(|home| !projects.order().iter().any(|one| one == home)) {
            continue;
        }
        if state == Doing::Unsent {
            sessions.push((Time::MAX, Wrong::Session(&info.id, state)));
            continue;
        }
        // Its task says it. Those of a duel have no row of their own, so their threads do.
        let task = store.records.task_of(&info.id).filter(|(record, _)| !duels.contains_key(&*record.id));
        let is_told = task.is_some_and(|(_, task)| task.state == TaskState::Failed);
        let is_seen = seen(s, &info.id).is_some_and(|seen| info.active() <= seen);
        if !is_told && !is_seen && doing::fresh(s, &info.id) {
            sessions.push((info.active(), Wrong::Session(&info.id, state)));
        }
    }
    work::did("records");
    let tasks = store.records.iter().filter_map(|record| match &record.content {
        Content::Task(task) => Some((record, &**task)),
        _ => None,
    });
    let tasks = tasks.filter(|(record, task)| stands(s, record, task) && !asks::starting(s, record));
    let tasks = tasks.filter(|(record, _)| !duels.contains_key(&*record.id) && !above.contains(&*record.id));
    let tasks = tasks.filter(|(record, _)| !home::is_removed(s, record));
    sessions.extend(tasks.map(|(record, task)| (record.changed.at, Wrong::Task(record, task))));
    sessions.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    sessions.into_iter().map(|(_, wrong)| wrong).collect()
}

/// The user has seen how the task or session `id` ended.
pub fn sees<H: ProjectsHost>(s: &mut H, id: &str) {
    let store = s.store();
    let ended = store.records.get(id).map(|record| store.records.ended(record).unwrap_or(record.changed.at));
    let ended = ended.or_else(|| store.session(id).map(|info| info.active()));
    // What ended by the clock of another computer can be ahead of this one.
    let now = s.now().max(ended.unwrap_or_default());
    // What is gone for good needs no note. Until all is listed, nobody knows what is.
    let known = s.listed() && store.records.offline.is_none();
    let there = |id: &String| store.records.get(id).is_some() || store.session(id).is_some();
    let gone: Vec<String> = match known {
        true => s.projects().kept().failures.at.keys().filter(|id| !there(id)).cloned().collect(),
        false => Vec::new(),
    };
    keep(s, |kept| {
        kept.failures.at.retain(|id, _| !gone.contains(id));
        kept.failures.at.insert(id.to_owned(), now);
    });
}

/// Whoever has the thread of a task on screen sees that it failed, wherever they came from.
pub fn poll<H: ProjectsHost>(s: &mut H) -> bool {
    if !s.focused() {
        return false;
    }
    let tasks = s.on_screen().into_iter().filter_map(|open| {
        let task = s.store().records.task_of(&open).filter(|(record, task)| stands(s, record, task));
        task.map(|(record, _)| record.id.clone())
    });
    let tasks: Vec<String> = tasks.collect();
    tasks.iter().for_each(|id| sees(s, id));
    !tasks.is_empty()
}

/// `None`: nothing went wrong that the user hasn't seen.
pub fn view<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let all = all(s);
    if all.is_empty() {
        return None;
    }
    let open = s.projects().shelf.wrong;
    let left = all.len().saturating_sub(FEW);
    let shown = if open { all.len() } else { FEW };
    let rows = all.iter().take(shown).map(|wrong| line(s, wrong));
    let more = (left > 0).then(|| {
        let failed = !all.iter().skip(FEW).any(|wrong| matches!(wrong, Wrong::Session(_, Doing::Unsent)));
        let what = if failed { "failed" } else { "went wrong" };
        let says = if open { "Show fewer".to_owned() } else { format!("{left} more {what}") };
        let words = if open { bits::note(look, says.clone()) } else { look::mark(look, Mark::Failed, &says) };
        bits::pressable(look, "all-wrong", says)
            .expanded(open)
            .w_full()
            .h(look.row)
            .gap(space::S)
            .px(space::S)
            .child(words)
            .child(bits::glyph(look, if open { &bits::DOWN } else { &bits::RIGHT }, size::ARROW))
            .on_press(|s: &mut H, _: &mut Tx| {
                let shelf = &mut s.projects_mut().shelf;
                shelf.wrong = !shelf.wrong;
            })
    });
    let title = row().px(space::S).child(bits::note(look, "Went wrong").role("heading"));
    Some(col().w_full().gap(space::XS).child(title).child(col().w_full().children(rows).children(more)))
}

fn line<H: ProjectsHost>(s: &H, wrong: &Wrong) -> El {
    let look = s.look();
    let id = wrong.id().to_owned();
    let (name, project, says, why) = match wrong {
        Wrong::Task(record, task) => {
            (task.goal.clone(), Some(home::project_of(s, record)), "failed", asks::reason(s, record, task))
        }
        Wrong::Session(session, state) => {
            let project = doing::home_of(s, session).map(|home| s.store().projects.name(home));
            let says = if *state == Doing::Unsent { "not sent" } else { "failed" };
            (format!("#{}", s.name(session)), project, says, None)
        }
    };
    let project = project.filter(|_| home::names_projects(s));
    let label = [Some(&*name), project, Some(says)].into_iter().flatten().collect::<Vec<_>>().join(", ");
    // What the user wrote goes only when they send it or throw it away, where it stands.
    let can_go = !matches!(wrong, Wrong::Session(_, Doing::Unsent));
    let button = can_go.then(|| {
        let key = format!("put-away-{id}");
        let (of, pressed) = (id.clone(), key.clone());
        let button = look::icon_button(look, &key, &format!("Put away: {name}"), &bits::CLOSE);
        let button = button.help("Put it away").on_press(move |s: &mut H, _: &mut Tx| {
            // The next one comes under the pointer, and the second of two clicks isn't meant for that.
            if settled::settled(s, &pressed) { sees(s, &of) } else { settled::miss(s, &of, &pressed) }
        });
        bits::quiet(look, settled::follow::<H>(button, key))
    });
    let missed = settled::missed(s, &id).map(|words| bits::note(look, words).color(look.waits).nowrap());
    let place = match wrong {
        Wrong::Task(_, task) => task.session.clone().filter(|id| s.store().session(id).is_some()),
        Wrong::Session(session, _) => Some((*session).to_owned()),
    };
    let row = bits::pressable(look, format!("wrong-{id}"), label)
        .w_full()
        .h(look.row)
        .gap(space::S)
        .px(space::S)
        .hover_group()
        .child(bits::body(look, bits::flat(&name)).truncate().shrink())
        .children(project.map(|name| look::label(look, name)))
        .child(spacer())
        .children(missed);
    let row = match why {
        Some(why) => row.help(why),
        None => row,
    };
    let state = look::mark(look, Mark::Failed, says).shrink_by(0.0);
    // As in the list of the tasks: for a finger the button is always there, and stands at the end itself.
    let touch = look.row >= size::TOUCH;
    let row = if touch { row.child(state).children(button) } else { row.children(button).child(state) };
    row.on_press(move |s: &mut H, tx: &mut Tx| match &place {
        Some(session) => s.go(Place::Session(session.clone()), tx),
        // It never had a conversation, and its row says all that is known.
        None => {
            task::show_all(s, &id, true);
            sees(s, &id);
            shelf::open(s, List::Tasks, tx);
        }
    })
}
