//! Everything that waits for the user, in one place. Home lists it, and the number on its icon and the summary of the
//! timeline count the same, so nothing can wait without being seen.

use std::collections::{HashMap, HashSet};

use host::Place;
use look::{size, space, text};
use rune::{El, Side, Tx, col};
use types::blind;
use types::tracker::{Author, Content, Duel, Record, Task, TaskState};
use types::{Ask, Deleted, Denied, Draft, Request, Session, State as Doing, UsedUpBy};

use crate::bits::count;
use crate::whence::{self, Whence};
use crate::{ProjectsHost, asks, bits, denied, doing, home, icons, menu, notes};

pub enum Waiting<'a> {
    /// An approval or a question of an agent.
    Request(&'a Request),
    /// What the agent of this conversation wanted and didn't get, because nobody answered.
    Denied(&'a str, Vec<&'a Denied>),
    /// A limit, with all that stands still because of it.
    UsedUp(UsedUpBy<'a>),
    /// A session that stands still after a restart.
    Restart(&'a Session),
    /// A question of the program that delivers.
    Note(&'a notes::Shown),
    /// A task that starts when the user agrees to what it gives.
    Word(&'a Record, &'a Task),
    /// Many tasks that one agent proposes for one project. Together they take the room of one, or they would bury the rest.
    Proposals(&'a str, Vec<(&'a Record, &'a Task)>),
    /// A task whose Worker asked and ended its turn. The answer goes into its conversation.
    Talk(&'a Record, &'a Task, &'a str),
    /// What the user wrote in a conversation that was deleted. It is in a new one, which nothing else leads to.
    Moved(Draft, Deleted),
    /// A session that failed or has a message that wasn't sent, in a project that the user took off the list. Elsewhere the
    /// project says it.
    Left(&'a str, Doing),
    /// A duel in which the user chooses now, or with the letter of an attempt that can't go on without them. Whose that is
    /// isn't said.
    Duel(&'a Record, &'a Duel, Option<char>),
}

/// The most tasks of one agent that each have a card of their own.
const EACH: usize = 3;

/// All of it, in the order in which Home lists it. What an agent only proposes comes last: nobody waits for it.
pub fn all<H: ProjectsHost>(s: &H) -> Vec<Waiting<'_>> {
    let store = s.store();
    let mut all: Vec<Waiting> = requests(s).into_iter().map(Waiting::Request).collect();
    let used_up = store.used_up();
    let limited: Vec<&str> = used_up.iter().flat_map(|by| &by.sessions).map(|session| &*session.id).collect();
    // What stands still for another reason. Its requests are listed already.
    let asked = |id: &str| store.requests().iter().any(|request| request.session.as_deref() == Some(id));
    let still = store.sessions().filter(|info| s.state(&info.id) == Doing::Waits);
    let still = still.filter(|info| !asked(&info.id) && !limited.contains(&&*info.id));
    let still: Vec<Waiting> = still.map(Waiting::Restart).collect();
    let late = denied::groups(s);
    let denied_in: HashSet<&str> = late.iter().map(|(root, _)| *root).collect();
    all.extend(late.into_iter().map(|(root, those)| Waiting::Denied(root, those)));
    all.extend(used_up.into_iter().map(Waiting::UsedUp));
    all.extend(still);
    all.extend(notes::asked(s).map(Waiting::Note));
    let (proposed, tasks): (Vec<Waiting>, Vec<Waiting>) = tasks(s).into_iter().partition(|one| match one {
        Waiting::Proposals(..) => true,
        Waiting::Word(record, task) => proposed_by(record, task).is_some(),
        _ => false,
    });
    // A Worker that stays put for what was denied says nothing more than that.
    all.extend(
        tasks.into_iter().filter(|one| !matches!(one, Waiting::Talk(.., session) if denied_in.contains(session))),
    );
    all.extend(duels(s));
    // What the user wrote isn't lost with a project that they took off the list.
    let homes = store.projects.order().iter().chain(s.projects().kept().removed.keys());
    let written = homes.flat_map(|home| s.written_in(home));
    all.extend(written.filter_map(|session| doing::moved(s, session)).map(|(draft, was)| Waiting::Moved(draft, was)));
    all.extend(left(s));
    all.extend(proposed);
    all
}

/// The agent that proposes the task, which nobody works on yet.
fn proposed_by<'a>(record: &'a Record, task: &Task) -> Option<&'a str> {
    match &record.made.by {
        Author::Agent(agent) if task.state == TaskState::NeedsUser && task.session.is_none() => Some(agent),
        _ => None,
    }
}

/// Puts the tasks that one agent proposes for one project together, when they are many.
fn together(waiting: Vec<Waiting<'_>>) -> Vec<Waiting<'_>> {
    let by = |one: &Waiting<'_>| match one {
        Waiting::Word(record, task) => proposed_by(record, task).map(|agent| (agent.to_owned(), task.project.clone())),
        _ => None,
    };
    let mut counts: HashMap<(String, String), usize> = HashMap::new();
    waiting.iter().filter_map(by).for_each(|from| *counts.entry(from).or_default() += 1);
    let (many, mut all): (Vec<Waiting>, Vec<Waiting>) =
        waiting.into_iter().partition(|one| by(one).is_some_and(|from| counts[&from] > EACH));
    let mut groups: Vec<(&str, Vec<(&Record, &Task)>)> = Vec::new();
    for one in many {
        let Waiting::Word(record, task) = one else { unreachable!("only those are counted") };
        let agent = proposed_by(record, task).expect("only those are counted");
        let same =
            |group: &&mut (&str, Vec<(&Record, &Task)>)| group.0 == agent && group.1[0].1.project == task.project;
        match groups.iter_mut().find(same) {
            Some((_, tasks)) => tasks.push((record, task)),
            None => groups.push((agent, vec![(record, task)])),
        }
    }
    all.extend(groups.into_iter().map(|(agent, tasks)| Waiting::Proposals(agent, tasks)));
    all
}

/// Nothing on the list tells of these any more.
fn left<H: ProjectsHost>(s: &H) -> Vec<Waiting<'_>> {
    let removed = &s.projects().kept().removed;
    if removed.is_empty() {
        return Vec::new();
    }
    let gone = |info: &&Session| doing::home_of(s, &info.id).is_some_and(|home| removed.contains_key(home));
    let known = s.store().sessions().filter(|info| info.archived.is_none()).filter(gone).map(|info| &*info.id);
    let all = known.chain(removed.keys().flat_map(|home| s.written_in(home)));
    let left = all.filter_map(|session| match doing::state(s, session) {
        Doing::Unsent => Some(Waiting::Left(session, Doing::Unsent)),
        Doing::Failed if doing::fresh(s, session) => Some(Waiting::Left(session, Doing::Failed)),
        _ => None,
    });
    left.collect()
}

/// The approvals and questions. While a Worker is held back, its card stands for each approval of the hold: the card's click
/// ends it. Whatever waits after that is listed again.
pub fn requests<H: ProjectsHost>(s: &H) -> Vec<&Request> {
    let store = s.store();
    let of_hold =
        |request: &Request| matches!(&request.ask, Ask::Approval(asks) if asks.message.starts_with(asks::MISSED));
    let held = if store.requests().iter().any(of_hold) { asks::held(s) } else { Vec::new() };
    let is_held = |request: &Request| {
        let of = |session: &str| held.iter().any(|worker| store.family.descends(session, worker));
        of_hold(request) && request.session.as_deref().is_some_and(of)
    };
    store.requests().iter().filter(|request| !is_held(request)).collect()
}

/// Whether something may wait that nobody told the window of.
pub fn unsure<H: ProjectsHost>(s: &H) -> bool {
    s.store().waits != types::Waits::Known || asks::unsure(s).is_some()
}

/// The tasks among it. One whose conversation stands there already isn't said again.
pub fn tasks<H: ProjectsHost>(s: &H) -> Vec<Waiting<'_>> {
    let store = s.store();
    // While its Worker works, it asks nothing: it was answered, or it is still about to ask. The tracker may hear of that
    // later. And in a conversation that was deleted nobody can answer.
    let asks = |session: &str| s.state(session) != Doing::Waits && !store.works(session) && !store.is_gone(session);
    let waiting = asks::waiting(s).into_iter().filter_map(|(record, task, waits)| match (waits, &task.session) {
        (asks::Waits::Word | asks::Waits::GoOn, _) => Some(Waiting::Word(record, task)),
        (asks::Waits::Talk, Some(session)) if asks(session) => Some(Waiting::Talk(record, task, session)),
        (asks::Waits::Talk, _) => None,
    });
    together(waiting.collect())
}

fn task_of<'a, H: ProjectsHost>(s: &'a H, id: &str) -> Option<&'a Task> {
    match &s.store().records.get(id)?.content {
        Content::Task(task) => Some(task),
        _ => None,
    }
}

/// What waits in the user's duels. An attempt that stands still after a restart is listed for that already.
pub fn duels<H: ProjectsHost>(s: &H) -> Vec<Waiting<'_>> {
    let waiting = blind::waiting(s.store()).into_iter().filter_map(|(record, at)| {
        let Content::Duel(duel) = &record.content else { return None };
        let attempt = at.and_then(|at| task_of(s, &duel.attempts[at])).and_then(|task| task.session.as_deref());
        let listed = attempt.is_some_and(|session| s.state(session) == Doing::Waits);
        (!listed).then(|| Waiting::Duel(record, duel, at.map(blind::letter)))
    });
    waiting.collect()
}

/// The task that waits for an answer of the user in the conversation `session` of its Worker. That has a text box for as long.
pub fn answers<'a, H: ProjectsHost>(s: &'a H, session: &str) -> Option<&'a Record> {
    // Looking through all records takes long. A Worker that the user started on Home stands under no other conversation, and
    // is known by what it waits for.
    if s.store().family.parent(session).is_none() && !asks::asking(s).contains(session) {
        return None;
    }
    if s.store().works(session) {
        return None;
    }
    let mut waiting = asks::waiting(s).into_iter();
    let here = waiting.find(|(_, task, waits)| *waits != asks::Waits::Word && task.session.as_deref() == Some(session));
    here.map(|(record, ..)| record)
}

/// The tasks that stand under "Needs you", by their ids.
pub fn tasks_above<H: ProjectsHost>(s: &H) -> HashSet<&str> {
    let tasks = tasks(s).into_iter().flat_map(|waiting| match waiting {
        Waiting::Word(record, _) | Waiting::Talk(record, ..) => vec![&*record.id],
        Waiting::Proposals(_, tasks) => tasks.into_iter().map(|(record, _)| &*record.id).collect(),
        // Duels have a section of their own, and the others are no tasks.
        Waiting::Duel(..)
        | Waiting::Request(_)
        | Waiting::Denied(..)
        | Waiting::UsedUp(_)
        | Waiting::Restart(_)
        | Waiting::Note(_)
        | Waiting::Moved(..)
        | Waiting::Left(..) => Vec::new(),
    });
    tasks.collect()
}

pub fn row<H: ProjectsHost>(s: &H, waiting: &Waiting) -> El {
    let store = s.store();
    let of = |session: &str| whence::session(s, session);
    match waiting {
        Waiting::Request(request) => {
            let from = match &request.session {
                Some(session) => of(session),
                None => whence::folder(s, store.home_of_request(request), None),
            };
            line(s, &request.id, from, request.words(), None, Place::Request(request.id.clone()))
        }
        Waiting::Denied(root, all) => denied::row_of(s, root, all),
        // The question itself is asked in the threads, by the part "Approvals and questions".
        Waiting::UsedUp(by) => {
            let first = &by.sessions[0].id;
            let threads = count(by.sessions.len(), "thread", "threads");
            let limit = by.used_up.limit.as_deref();
            let named = limit.map(|limit| format!(" \"{limit}\"")).unwrap_or_default();
            let renews = by.used_up.renews.map(|at| format!(" It resets {}.", bits::when(s.now(), at)));
            let provider = &by.used_up.provider;
            let words =
                format!("{provider}: the limit{named} is used up. {threads} stopped.{}", renews.unwrap_or_default());
            let key = format!("limit-{provider}-{}", limit.unwrap_or_default());
            line(s, &key, of(first), words, None, Place::Session(first.clone()))
        }
        Waiting::Restart(info) => {
            let words = "Stopped by a restart. Open it to continue.".to_owned();
            line(s, &info.id, of(&info.id), words, None, Place::Session(info.id.clone()))
        }
        Waiting::Note(shown) => notes::home_row(s, shown),
        Waiting::Word(record, task) => asks::card(s, record, task, false),
        Waiting::Proposals(agent, tasks) => asks::proposals(s, agent, tasks),
        Waiting::Talk(record, task, session) => {
            let place = Place::Session((*session).to_owned());
            let from = whence::task(s, record, session);
            let more = bits::quiet(s.look(), home::more::<H>(s.look(), record, &task.goal));
            let asks = asks::question(s, record);
            let press = move |s: &mut H, tx: &mut Tx| s.go(place.clone(), tx);
            let line = entry(s, &record.id, from, task.goal.clone(), asks, ("Answer", Some(more)), press);
            menu::opens::<H>(line, menu::Of::Task(record.id.clone()), format!("more-{}", record.id), Side::Bottom)
        }
        Waiting::Moved(draft, was_in) => {
            let home = Some(store.projects.around(&draft.directory));
            let words = draft.words.clone().unwrap_or_default();
            let place = Place::Session(draft.session.clone());
            line(s, &draft.session, whence::folder(s, home, None), words, Some(was_in.says()), place)
        }
        Waiting::Left(session, state) => {
            let words = if *state == Doing::Unsent { "Your message wasn't sent" } else { "The agent failed" };
            let place = Place::Session((*session).to_owned());
            entry(s, session, of(session), words.to_owned(), None, ("Open", None), move |s: &mut H, tx: &mut Tx| {
                s.go(place.clone(), tx);
            })
        }
        Waiting::Duel(record, duel, letter) => {
            let goal = task_of(s, &duel.task).map_or("A duel", |task| &task.goal).to_owned();
            let asks = match letter {
                Some(letter) => format!("Attempt {letter} needs you"),
                None => "All attempts have finished. Choose the best one".to_owned(),
            };
            let key = letter.map_or_else(|| record.id.clone(), |letter| format!("{}-{letter}", record.id));
            let id = record.id.clone();
            let from = whence::folder(s, asks::home_of(s, record), Some("Duel".to_owned()));
            entry(s, &key, from, goal, Some(asks), ("Answer", None), move |s: &mut H, tx: &mut Tx| s.open_duel(&id, tx))
        }
    }
}

/// `asks` is what is asked, where `words` don't say it. What the user wrote themselves has nothing to answer.
fn line<H: ProjectsHost>(s: &H, key: &str, from: Whence, words: String, asks: Option<String>, place: Place) -> El {
    let does =
        if matches!(&place, Place::Session(session) if doing::moved(s, session).is_some()) { "Open" } else { "Answer" };
    entry(s, key, from, words, asks, (does, None), move |s: &mut H, tx: &mut Tx| s.go(place.clone(), tx))
}

/// `does` is the word at its end, which stands below those of the other rows. `more` is a button that shows with the pointer,
/// before the word, and for a finger always, behind it.
fn entry<H: ProjectsHost>(
    s: &H,
    key: &str,
    from: Whence,
    words: String,
    asks: Option<String>,
    (does, more): (&'static str, Option<El>),
    press: impl Fn(&mut H, &mut Tx) + 'static,
) -> El {
    let look = s.look();
    let (icon, from) = match from {
        Whence::Loading => (whence::no_icon(look), None),
        Whence::From(home, name) => {
            let icon = home.map_or_else(|| whence::no_icon(look), |home| icons::icon(s, home, size::PROJECT));
            let project = home.map(|home| s.store().projects.name(home).to_owned());
            let names: Vec<String> = project.into_iter().chain(name).collect();
            (icon, Some(if names.is_empty() { "Its project isn't known".to_owned() } else { names.join("  ") }))
        }
    };
    let asks = asks.map(|asks| bits::flat(&asks));
    let label =
        [Some(&words), asks.as_ref(), from.as_ref()].into_iter().flatten().cloned().collect::<Vec<_>>().join(" ");
    let asks = asks.map(|asks| bits::note(look, asks).color(look.text).max_lines(3).wrap_anywhere());
    let (before, behind) = if look.row >= size::TOUCH { (None, more) } else { (more, None) };
    bits::pressable(look, format!("waits-{key}"), label)
        .hover_group()
        .w_full()
        .gap(space::M)
        .padding(space::M)
        .fill(look.raised)
        .hover(look.selected)
        .child(icon)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(rune::text(words).font(text::NAME).color(look.text).max_lines(3).wrap_anywhere())
                .children(asks)
                .child(match from {
                    Some(from) => bits::note(look, from).truncate(),
                    None => whence::no_names(look),
                }),
        )
        .children(before)
        .child(rune::text(does).font(text::SMALL).color(look.waits).nowrap())
        .children(behind)
        .on_press(press)
}
