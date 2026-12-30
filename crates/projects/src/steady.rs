//! The rows of the tasks on Home keep their places while somebody has the pointer among them, and for a while after one
//! changed. Agents end, fail and ask all the time, and a click that was meant for one task must not land on another that
//! came up in its place. What ended meanwhile stays in the list with its result until then.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use rune::{El, Tx};

use crate::ProjectsHost;

/// How long the rows stay after one changed, in seconds. Long enough to read the result of the one that ended.
const STAYS: f64 = 5.0;

/// How long a pointer that lies still counts as somebody at the list, in seconds. After a night nobody is, and whoever comes
/// back moves it first.
const RESTS: f64 = 60.0;

#[derive(Default)]
pub struct Steady {
    rows: RefCell<Vec<Row>>,
    /// How many of them were shown.
    shown: Cell<usize>,
    /// When the pointer moved last, while it is on the list.
    over: Option<f64>,
    /// Until when they stay without that, on the window's clock.
    until: Cell<Option<f64>>,
}

struct Row {
    task: String,
    /// How the task stands, in the words of its row.
    stands: &'static str,
    /// Which of the lines below it were drawn.
    lines: Vec<&'static str>,
}

/// Whether somebody is at the list with the pointer.
fn is_over<H: ProjectsHost>(s: &H) -> bool {
    s.projects().steady.over.is_some_and(|moved| s.clock() - moved < RESTS)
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
    let over = is_over(s);
    let holds = |until: Option<f64>| over || until.is_some_and(|until| clock < until);
    let held = holds(steady.until.get());
    let mut changed = false;
    // An ended one goes when nobody is there any more, or something else became of it.
    rows.retain(|row| stands(&row.task).is_some() || ended(&row.task) && (row.stands != ENDED || held));
    for row in rows.iter_mut() {
        let stands = stands(&row.task).unwrap_or(ENDED);
        if row.stands != stands {
            (row.stands, changed) = (stands, true);
        }
    }
    for (task, stands) in now {
        if !rows.iter().any(|row| row.task == *task) {
            changed |= !first;
            rows.push(Row { task: (*task).to_owned(), stands, lines: Vec::new() });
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

/// Whether to draw `line` below the row of `task`, when it `wants` to be there. While somebody is at the list none comes: all
/// rows below would move.
pub fn has_line<H: ProjectsHost>(s: &H, task: &str, line: &'static str, wants: bool) -> bool {
    let mut rows = s.projects().steady.rows.borrow_mut();
    let Some(row) = rows.iter_mut().find(|row| row.task == task) else { return wants };
    let had = row.lines.contains(&line);
    if is_over(s) && !had {
        return false;
    }
    row.lines.retain(|other| *other != line);
    row.lines.extend(wants.then_some(line));
    wants
}

/// The same for what the user did themselves, which is answered at once.
pub fn answers<H: ProjectsHost>(s: &H, task: &str, line: &'static str) {
    let mut rows = s.projects().steady.rows.borrow_mut();
    if let Some(row) = rows.iter_mut().find(|row| row.task == task && !row.lines.contains(&line)) {
        row.lines.push(line);
    }
}

/// How many rows to show, when it would be `rows` by itself: while they stay, none goes out of sight.
pub fn shown<H: ProjectsHost>(s: &H, rows: usize) -> usize {
    let shown = &s.projects().steady.shown;
    shown.set(shown.get().max(rows));
    shown.get()
}

/// Notices the pointer on `list`, which has the rows.
pub fn watch<H: ProjectsHost>(list: El) -> El {
    let list = list.on_hover_change(|s: &mut H, over, _: &mut Tx| {
        let clock = s.clock();
        s.projects_mut().steady.over = over.then_some(clock);
    });
    list.on_pointer_move_local(|s: &mut H, _, tx: &mut Tx| {
        let clock = s.clock();
        s.projects_mut().steady.over = Some(clock);
        // Nothing is drawn differently for it.
        tx.live_only();
    })
}

/// Returns whether the rows stayed long enough just now, so that they are drawn in their own order.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let clock = s.clock();
    let steady = &mut s.projects_mut().steady;
    let over = steady.over.map(|moved| moved + RESTS);
    let ends = |until: Option<f64>| until.is_some_and(|until| clock >= until);
    let (rests, stayed) = (ends(over), ends(steady.until.get()));
    if rests {
        steady.over = None;
    }
    if stayed {
        steady.until.set(None);
    }
    let next = [over.filter(|_| !rests), steady.until.get()].into_iter().flatten().reduce(f64::min);
    if let Some(next) = next {
        tx.wake_after(Duration::from_secs_f64(next - clock));
    }
    rests || stayed
}
