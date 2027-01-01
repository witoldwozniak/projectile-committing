//! Keeps the list of threads to what goes on. A thread whose task is done goes to the archive by itself once nothing is left to
//! do there, and the rows stay where they are while somebody has the pointer among them.
//!
//! Nothing of it is stored: each look finds out anew from what the harness and the tracker say. So a thread that works again is
//! back at once, and a clock that was wrong for a while leaves no trace.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use rune::{El, Tx};
use types::blind::{self, Role};
use types::tracker::{self, Content, Event, Happened, LeadsTo, TaskState};
use types::{Author, Message, Outcome, Session, State as Doing, Time, Update};

use crate::bits::{DAY, HOUR, MINUTE};
use crate::{ProjectsHost, asks, channels, doing, home_open, keep};

/// How long a pointer that lies still counts as somebody at the list, in seconds.
const RESTS: f64 = 60.0;
/// The longest time between two looks at what is due, in seconds. A computer that slept doesn't count that time.
const LOOKS: f64 = 600.0;

/// The place of a row that came while the list was held.
pub const LATE: usize = usize::MAX;

/// Where a thread stands in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// It has a row of its own.
    Listed,
    /// Behind the line that says how many are done.
    Done,
    Away,
}

/// Where each row was among the others, and where it stood, by its thread.
type Places = HashMap<String, (usize, Stands)>;

#[derive(Default)]
pub struct Tidy {
    pulls: Pulls,
    /// The tracker's records changed since `pulls` was read from them.
    read: bool,
    /// The sessions that are open, each with whether it was in the archive when it was opened, and hasn't left that since.
    opened: Vec<(String, bool)>,
    /// When the pointer moved last, while it is on the list.
    over: Option<f64>,
    /// How the list of this project was when the pointer came: where each row was among the others, and where it stood.
    held: Option<(String, Places)>,
    /// The row with the keyboard, and where it was when it got that. A channel isn't a thread, and stands nowhere.
    keyboard: Option<(String, Option<Stands>)>,
    /// The next time that a thread goes by itself, and when to look again, on the window's clock.
    due: Option<(Option<Time>, f64)>,
    /// The time of day and the window's clock at the last frame.
    last: Option<(Time, f64)>,
}

/// What the tracker knows about pull requests and duels.
#[derive(Default)]
struct Pulls {
    /// The addresses of those that were merged.
    merged: HashSet<String>,
    /// Those that the agent of a task reviewed, by the task.
    judged: HashMap<String, HashSet<String>>,
    /// The tasks of duels in which the user hasn't chosen.
    open: HashSet<String>,
}

impl Pulls {
    fn of(records: &tracker::Records) -> Pulls {
        let mut pulls = Pulls::default();
        for record in records.iter() {
            let Content::Event(Event { task, what, leads_to: Some(LeadsTo::PullRequest(url)), .. }) = &record.content
            else {
                continue;
            };
            if *what == Happened::Merged {
                pulls.merged.insert(url.clone());
            }
            if let Some(task) = task.as_ref().filter(|_| *what == Happened::Decided) {
                pulls.judged.entry(task.clone()).or_default().insert(url.clone());
            }
        }
        let parts = blind::parts(records).into_iter().filter(|(_, role)| *role != Role::Lost);
        pulls.open = parts.map(|(task, _)| task.to_owned()).collect();
        pulls
    }
}

/// What the task of the thread `info` is up to while it isn't over, whatever its agent does right now: it can rest while a
/// command runs.
pub fn goes_on<H: ProjectsHost>(s: &H, info: &Session) -> Option<TaskState> {
    let (_, task) = s.store().records.task_of(&info.id).filter(|_| info.parent.is_some())?;
    Some(task.state).filter(|state| matches!(state, TaskState::Working | TaskState::NeedsUser))
}

/// Whether the thread `info`, which is in the state `state`, did what it was there for.
pub fn is_done<H: ProjectsHost>(s: &H, info: &Session, state: Doing) -> bool {
    state == Doing::Idle
        && info.parent.is_some()
        && s.store().outcome(info) == Some(Outcome::Succeeded)
        && goes_on(s, info).is_none()
}

/// Whether the agent answered something that the user wrote in the thread, and they haven't seen it. What a thread says
/// otherwise goes to the Coordinator, so that isn't a reply to the user.
pub fn has_reply<H: ProjectsHost>(s: &H, info: &Session) -> bool {
    let kept = s.projects().kept();
    let Some(wrote) = kept.wrote.get(&info.id) else { return false };
    let read = kept.read.get(&info.id).copied().unwrap_or(kept.since);
    *wrote > read && info.idle.is_some_and(|idle| idle > *wrote)
}

/// From when on the thread `info` is in the archive without anybody's doing. `None`: it stays, until something else happens.
fn leaves<H: ProjectsHost>(s: &H, info: &Session, state: Doing) -> Option<Time> {
    let tidy = &s.projects().tidy;
    // One that was opened out of the archive needn't leave it for that.
    let was_here = tidy.opened.iter().any(|(id, was_away)| *id == info.id && !was_away);
    let goes_on = goes_on(s, info).is_some();
    if !doing::is_rest(state) || state == Doing::Failed || goes_on || was_here || has_reply(s, info) {
        return None;
    }
    let left = if is_done(s, info, state) { ready(s, info)? } else { info.active() + DAY };
    let wrote = s.projects().kept().wrote.get(&info.id);
    Some(wrote.map_or(left, |wrote| left.max(wrote + HOUR)))
}

/// From when on nothing is left to do in the thread `info`, which is done. `None` while its pull request or the user's choice in
/// its duel waits, however long that takes. Nobody writes down that a pull request was closed, so that counts as waiting.
fn ready<H: ProjectsHost>(s: &H, info: &Session) -> Option<Time> {
    let (records, pulls) = (&s.store().records, &s.projects().tidy.pulls);
    let Some((record, task)) = records.task_of(&info.id) else {
        // While the tasks aren't known, it may have a pull request that waits.
        return Some(info.active() + if asks::unsure(s).is_some() { DAY } else { HOUR });
    };
    let judged = pulls.judged.get(&record.id).into_iter().flatten();
    let mut all = task.pull_requests.iter().chain(judged).peekable();
    if pulls.open.contains(&record.id) {
        None
    } else if all.peek().is_none() {
        Some(records.ended(record).unwrap_or_default().max(info.active()) + HOUR)
    } else {
        all.all(|url| pulls.merged.contains(url)).then_some(Time::MIN)
    }
}

/// Whether the thread `info` went to the archive by itself.
pub fn has_left<H: ProjectsHost>(s: &H, info: &Session, state: Doing) -> bool {
    leaves(s, info, state).is_some_and(|at| s.now() >= at)
}

/// Where the thread `id` is drawn that belongs to `now`. While somebody is at the list, a row stays where it is. What was out of
/// sight comes at once.
pub fn stands<H: ProjectsHost>(s: &H, home: &str, id: &str, now: Stands) -> Stands {
    let tidy = &s.projects().tidy;
    let in_sight = |stands: &Stands| *stands == Stands::Listed || channels::shows(s, *stands, id);
    let keyboard = tidy.keyboard.as_ref().filter(|(row, _)| row == id).and_then(|(_, stands)| *stands);
    place(s, home, id).map(|(_, stands)| stands).or(keyboard).filter(in_sight).unwrap_or(now)
}

/// The place of `id` in the list while that is held, and where it stands.
fn place<H: ProjectsHost>(s: &H, home: &str, id: &str) -> Option<(usize, Stands)> {
    held(s, home)?.get(id).copied()
}

fn held<'a, H: ProjectsHost>(s: &'a H, home: &str) -> Option<&'a Places> {
    s.projects().tidy.held.as_ref().filter(|(held, _)| held == home).map(|(_, rows)| rows)
}

/// The place of the row `id`, which stands at `stands`, among the others while the list is held. One that came meanwhile
/// has [`LATE`]. Without the pointer all are equal.
pub fn order<H: ProjectsHost>(s: &H, home: &str, id: &str, stands: Stands) -> usize {
    match held(s, home) {
        Some(rows) => rows.get(id).filter(|(_, stood)| *stood == stands).map_or(LATE, |(at, _)| *at),
        None => 0,
    }
}

/// The user changed the list themselves, and sees that at once.
pub fn release<H: ProjectsHost>(s: &mut H) {
    let tidy = &mut s.projects_mut().tidy;
    (tidy.held, tidy.keyboard, tidy.due) = (None, None, None);
}

/// Notices the pointer on `list`.
pub fn watch<H: ProjectsHost>(list: El) -> El {
    let list = list.on_hover_change(|s: &mut H, over, _: &mut Tx| {
        if over {
            hold(s);
        } else {
            let tidy = &mut s.projects_mut().tidy;
            (tidy.over, tidy.held) = (None, None);
        }
    });
    list.on_pointer_move_local(|s: &mut H, _, tx: &mut Tx| {
        hold(s);
        // Nothing is drawn differently for it.
        tx.live_only();
    })
}

fn hold<H: ProjectsHost>(s: &mut H) {
    let clock = s.clock();
    s.projects_mut().tidy.over = Some(clock);
    let Some(home) = home_open(s) else { return };
    if s.projects().tidy.held.as_ref().is_none_or(|(held, _)| *held != home) {
        let rows = channels::channels(s, &home).standing().into_iter().enumerate();
        let rows = rows.map(|(at, (id, stands))| (id, (at, stands))).collect();
        s.projects_mut().tidy.held = Some((home, rows));
    }
}

pub fn hear<H: ProjectsHost>(s: &mut H, update: &Update) {
    let last = |messages: &[Message]| messages.iter().filter_map(wrote).max();
    let (session, at) = match update {
        Update::Session(_) | Update::Works { .. } | Update::Gone(_) => {
            let tidy = &mut s.projects_mut().tidy;
            tidy.due = None;
            // It is out of the archive, also when it ends before the next frame.
            if let Update::Works { session, works: true } = update {
                tidy.opened.iter_mut().filter(|(id, _)| id == session).for_each(|(_, was_away)| *was_away = false);
            }
            return;
        }
        Update::Message { session, message } => (session, wrote(message)),
        Update::Messages { session, messages, .. } => (session, last(messages)),
        _ => return,
    };
    let Some(at) = at.filter(|_| s.store().session(session).is_some_and(|info| info.parent.is_some())) else { return };
    if s.projects().kept().wrote.get(session).is_none_or(|known| *known < at) {
        keep(s, |kept| _ = kept.wrote.insert(session.clone(), at));
        s.projects_mut().tidy.due = None;
    }
}

/// When the user wrote `message`, if they did.
fn wrote(message: &Message) -> Option<Time> {
    match message {
        Message::User(message) if message.by == Author::User => message.created,
        _ => None,
    }
}

pub fn hear_tracker<H: ProjectsHost>(s: &mut H, update: &tracker::Update) {
    use tracker::Update::{All, Record, Removed};
    if matches!(update, All(_) | Record(_) | Removed { .. }) {
        s.projects_mut().tidy.read = false;
    }
}

/// Returns whether the list is drawn differently now.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let (clock, now) = (s.clock(), s.now());
    let mut changed = false;
    if !s.projects().tidy.read {
        let pulls = Pulls::of(&s.store().records);
        let tidy = &mut s.projects_mut().tidy;
        (tidy.pulls, tidy.read, tidy.due) = (pulls, true, None);
        changed = true;
    }
    changed |= opens(s);
    follow_keyboard(s, tx);
    let tidy = &mut s.projects_mut().tidy;
    let last = tidy.last.replace((now, clock));
    let passed = |(then, before): (Time, f64)| (now - then) as f64 - (clock - before) * 1000.0;
    if last.is_some_and(|last| passed(last).abs() > MINUTE as f64) {
        // Somebody set the clock, or the computer slept.
        (tidy.due, changed) = (None, true);
    }
    if let Some(over) = tidy.over {
        if clock - over >= RESTS {
            (tidy.over, tidy.held, changed) = (None, None, true);
        } else {
            tx.wake_after(Duration::from_secs_f64(over + RESTS - clock));
        }
    }
    if let Some((due, looks)) = tidy.due {
        let is_due = due.is_some_and(|due| due <= now);
        changed |= is_due;
        if is_due || looks <= clock {
            tidy.due = None;
        }
    }
    if s.projects().tidy.due.is_none() {
        let threads = s.store().sessions().filter(|info| info.parent.is_some());
        let due = threads.filter_map(|info| leaves(s, info, doing::state(s, &info.id))).filter(|at| *at > now).min();
        let wait = due.map_or(LOOKS, |due| ((due - now) as f64 / 1000.0).min(LOOKS));
        s.projects_mut().tidy.due = Some((due, clock + wait));
    }
    if let Some((Some(_), looks)) = s.projects().tidy.due {
        tx.wake_after(Duration::from_secs_f64((looks - clock).max(0.001)));
    }
    changed
}

/// Follows which threads are open, and which of them are still in the archive. Returns whether that changed.
fn opens<H: ProjectsHost>(s: &mut H) -> bool {
    let before = &s.projects().tidy.opened;
    let is_away = |id: &String| {
        let was_away = before.iter().find(|(known, _)| known == id).is_none_or(|(_, was_away)| *was_away);
        was_away && s.store().session(id).is_some_and(|info| doing::is_away(s, info))
    };
    let opened: Vec<(String, bool)> =
        s.open_chats().into_iter().map(|id| (is_away(&id), id)).map(|(away, id)| (id, away)).collect();
    if *before == opened {
        return false;
    }
    let tidy = &mut s.projects_mut().tidy;
    (tidy.opened, tidy.due) = (opened, None);
    true
}

/// A row with the keyboard doesn't go out of sight, or the keyboard would be nowhere.
fn follow_keyboard<H: ProjectsHost>(s: &mut H, tx: &Tx) {
    let row = tx.focused().and_then(|path| path.rsplit('/').next()?.strip_prefix("channel-"));
    if s.projects().tidy.keyboard.as_ref().map(|(id, _)| id.as_str()) == row {
        return;
    }
    let keyboard = row.and_then(|id| {
        let home = home_open(s)?;
        let standing = channels::channels(s, &home).standing();
        let stands = standing.into_iter().find(|(row, _)| *row == id).map(|(_, stands)| stands);
        Some((id.to_owned(), stands))
    });
    s.projects_mut().tidy.keyboard = keyboard;
}
