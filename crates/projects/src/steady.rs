//! The rows of the tasks on Home keep their places while somebody has the pointer among them, and for a while after one
//! changed. Agents end, fail and ask all the time, and a click that was meant for one task must not land on another that
//! came up in its place. What ended meanwhile stays in the list with its result until then.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use rune::{El, Tx};

use crate::ProjectsHost;

/// How long the rows stay after one changed, in seconds. Long enough to read the result of the one that ended.
const STAYS: f64 = 5.0;

#[derive(Default)]
pub struct Steady {
    rows: RefCell<Vec<Row>>,
    /// How many of them were shown.
    shown: Cell<usize>,
    /// The pointer is on the list.
    over: bool,
    /// Until when they stay without that, on the window's clock.
    until: Cell<Option<f64>>,
}

struct Row {
    task: String,
    /// How the task stands, in the words of its row.
    stands: &'static str,
    /// When that changed.
    since: Option<f64>,
}

/// Puts `now`, the tasks as they would stand by themselves with how each stands, into the order in which they are drawn.
/// `ended` says of one that isn't among them whether it was done: it stays for a while, with `None` for how it stands.
pub fn order<H: ProjectsHost>(
    s: &H,
    now: &[(&str, &'static str)],
    ended: impl Fn(&str) -> bool,
) -> Vec<(String, Option<&'static str>)> {
    /// Of a task that is done. No other row says this.
    const ENDED: &str = "";
    let (steady, clock) = (&s.projects().steady, s.clock());
    let mut rows = steady.rows.borrow_mut();
    let first = rows.is_empty();
    let stands = |task: &str| now.iter().find(|(other, _)| *other == task).map(|(_, stands)| *stands);
    let holds = |until: Option<f64>| steady.over || until.is_some_and(|until| clock < until);
    let held = holds(steady.until.get());
    let mut changed = false;
    // An ended one goes when nobody is there any more, or something else became of it.
    rows.retain(|row| stands(&row.task).is_some() || ended(&row.task) && (row.stands != ENDED || held));
    for row in rows.iter_mut() {
        let stands = stands(&row.task).unwrap_or(ENDED);
        if row.stands != stands {
            (row.stands, row.since, changed) = (stands, Some(clock), true);
        }
    }
    for (task, stands) in now {
        if !rows.iter().any(|row| row.task == *task) {
            changed |= !first;
            rows.push(Row { task: (*task).to_owned(), stands, since: None });
        }
    }
    if changed {
        steady.until.set(Some(clock + STAYS));
    }
    if !holds(steady.until.get()) {
        steady.shown.set(0);
        let place = |row: &Row| now.iter().position(|(task, _)| *task == row.task);
        rows.sort_by_key(place);
    }
    rows.iter().map(|row| (row.task.clone(), Some(row.stands).filter(|stands| *stands != ENDED))).collect()
}

/// Whether the row of `task` changed just now, with somebody at the list. It gets no higher then, and no other button.
pub fn is_new<H: ProjectsHost>(s: &H, task: &str) -> bool {
    let steady = &s.projects().steady;
    let since = steady.rows.borrow().iter().find(|row| row.task == task).and_then(|row| row.since);
    steady.over && since.is_some_and(|since| s.clock() - since < STAYS)
}

/// How many rows to show, when it would be `rows` by itself: while they stay, none goes out of sight.
pub fn shown<H: ProjectsHost>(s: &H, rows: usize) -> usize {
    let shown = &s.projects().steady.shown;
    shown.set(shown.get().max(rows));
    shown.get()
}

/// Notices the pointer on `list`, which has the rows.
pub fn watch<H: ProjectsHost>(list: El) -> El {
    list.on_hover_change(|s: &mut H, over, _: &mut Tx| s.projects_mut().steady.over = over)
}

/// Returns whether the rows stayed long enough just now, so that they are drawn in their own order.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let (steady, clock) = (&s.projects().steady, s.clock());
    let Some(until) = steady.until.get() else { return false };
    if clock < until {
        tx.wake_after(Duration::from_secs_f64(until - clock));
        return false;
    }
    steady.until.set(None);
    true
}
