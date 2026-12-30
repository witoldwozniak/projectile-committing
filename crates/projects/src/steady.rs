//! The rows of the tasks on Home keep their places while somebody has the pointer among them, and for a while after one
//! changed. Agents end, fail and ask all the time, and a click that was meant for one task must not land on another that
//! came up in its place. What ended meanwhile stays in the list with its result until then, and each row keeps its height.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use rune::{El, Tx, col};
use types::tracker::Record;

use crate::ProjectsHost;

/// How long the rows stay after one changed, in seconds. Long enough to read the result of the one that ended.
const STAYS: f64 = 5.0;

/// How long a pointer that lies still counts as somebody at the list, in seconds. After a night nobody is, and whoever comes
/// back moves it first.
const RESTS: f64 = 60.0;

#[derive(Default)]
pub struct Steady {
    rows: RefCell<Vec<Row>>,
    /// How high the section above them is.
    above: Option<f32>,
    /// How many of them were shown.
    shown: Cell<usize>,
    /// When the pointer moved last, while it is on the list.
    over: Option<f64>,
    /// Until when they stay without that, on the window's clock.
    until: Cell<Option<f64>>,
}

struct Row {
    task: String,
    /// The task as it was last, for one that somebody removes.
    record: Rc<Record>,
    /// How the task stands, in the words of its row.
    stands: &'static str,
    /// How high all the lines below it are. `None` until they were laid out, and then they take the room that they need.
    height: Option<f32>,
    /// How many times it was free to take another height.
    freed: usize,
    /// Which of those lines were drawn when it was free last, and what the task gave then.
    lines: Vec<&'static str>,
    told: BTreeMap<String, String>,
}

impl Row {
    fn free(&mut self) {
        self.height = None;
        self.freed += 1;
    }
}

/// Whether somebody is at the list with the pointer.
fn is_over<H: ProjectsHost>(s: &H) -> bool {
    s.projects().steady.over.is_some_and(|moved| s.clock() - moved < RESTS)
}

/// Puts `now`, the tasks as they would stand by themselves with how each stands, into the order in which they are drawn.
/// One that isn't among them any more stays for a while, with `None` for how it stands.
pub fn order<H: ProjectsHost>(s: &H, now: &[(&Record, &'static str)]) -> Vec<(Rc<Record>, Option<&'static str>)> {
    /// Of a task that has no place in the list any more. No other row says this.
    const GONE: &str = "";
    let (steady, clock) = (&s.projects().steady, s.clock());
    let mut rows = steady.rows.borrow_mut();
    let first = rows.is_empty();
    let find = |task: &str| now.iter().find(|(record, _)| record.id == task);
    let over = is_over(s);
    let holds = |until: Option<f64>| over || until.is_some_and(|until| clock < until);
    let held = holds(steady.until.get());
    let mut changed = false;
    rows.retain(|row| find(&row.task).is_some() || row.stands != GONE || held);
    for row in rows.iter_mut() {
        let found = find(&row.task);
        let stands = found.map_or(GONE, |(_, stands)| *stands);
        if row.stands != stands {
            (row.stands, changed) = (stands, true);
            // The user did that themselves, and is answered at once.
            if stands == "stopped" {
                row.free();
            }
        }
        if let Some((record, _)) = found
            && record.revision != row.record.revision
        {
            row.record = Rc::new((*record).clone());
        }
    }
    for (record, stands) in now {
        if !rows.iter().any(|row| row.task == record.id) {
            changed |= !first;
            let (task, record) = (record.id.clone(), Rc::new((*record).clone()));
            let (lines, told) = Default::default();
            rows.push(Row { task, record, stands, height: None, freed: 0, lines, told });
        }
    }
    if changed {
        steady.until.set(Some(clock + STAYS));
    }
    if !holds(steady.until.get()) {
        steady.shown.set(0);
        let place = |row: &Row| now.iter().position(|(record, _)| record.id == row.task);
        rows.sort_by_key(place);
    }
    rows.iter().map(|row| (row.record.clone(), Some(row.stands).filter(|stands| *stands != GONE))).collect()
}

/// The height that the lines below the row of `task` have to keep, because somebody is at the list.
fn held<H: ProjectsHost>(s: &H, row: &Row) -> Option<f32> {
    row.height.filter(|_| is_over(s))
}

/// Whether `line` can be drawn below the row of `task` now. While somebody is at the list no other one comes.
pub fn has_room<H: ProjectsHost>(s: &H, task: &str, line: &str) -> bool {
    let rows = s.projects().steady.rows.borrow();
    let row = rows.iter().find(|row| row.task == task);
    row.is_none_or(|row| held(s, row).is_none() || row.lines.contains(&line))
}

/// The `lines` below the row of `task`, each with its name. `told` is what the task gives, as they and the row say it.
/// While somebody is at the list they are as high together as they were: with room where one went, and cut off where one
/// got longer.
pub fn below<H: ProjectsHost>(
    s: &H,
    task: &str,
    told: BTreeMap<String, String>,
    lines: Vec<(&'static str, El)>,
) -> Option<El> {
    let mut rows = s.projects().steady.rows.borrow_mut();
    let row = rows.iter_mut().find(|row| row.task == task)?;
    let held = held(s, row);
    if held.is_none() {
        row.lines = lines.iter().map(|(name, _)| *name).collect();
        row.told = told;
    }
    let task = task.to_owned();
    // It hears of its first place, so each time that the row is free it is a new one.
    let below = col().key(format!("below-{task}-{}", row.freed)).w_full();
    let below = below.children(lines.into_iter().map(|(_, line)| line));
    let below = match held {
        Some(height) => below.h(height).clip_y(),
        None => below,
    };
    Some(below.on_layout_tx(move |s: &mut H, [_, _, _, height]: [f32; 4], tx: &mut Tx| {
        if let Some(row) = s.projects_mut().steady.rows.get_mut().iter_mut().find(|row| row.task == task) {
            row.height = Some(height);
        }
        // Nothing is drawn differently for it.
        tx.live_only();
    }))
}

/// `section` stands above the list, and something comes into it all the time. While somebody is at the list it stays as high as
/// it is, or all rows would move on.
pub fn above<H: ProjectsHost>(s: &H, section: El) -> El {
    let steady = &s.projects().steady;
    let section = match steady.above.filter(|_| is_over(s)) {
        Some(height) => section.h(height).clip_y(),
        None => section,
    };
    section.on_layout_tx(|s: &mut H, [_, _, _, height]: [f32; 4], tx: &mut Tx| {
        s.projects_mut().steady.above = Some(height);
        // Nothing is drawn differently for it.
        tx.live_only();
    })
}

/// Whether the task gives something else than its row could say, because the row keeps its height.
pub fn hides<H: ProjectsHost>(s: &H, task: &str, gives: &BTreeMap<String, String>) -> bool {
    let rows = s.projects().steady.rows.borrow();
    rows.iter().find(|row| row.task == task).is_some_and(|row| held(s, row).is_some() && row.told != *gives)
}

/// Lets the row of `task` say all, for what the user does there themselves.
pub fn free<H: ProjectsHost>(s: &mut H, task: &str) {
    let rows = s.projects_mut().steady.rows.get_mut();
    if let Some(row) = rows.iter_mut().find(|row| row.task == task) {
        row.free();
    }
}

/// How many rows to show, when it would be `rows` by itself: while they stay, none goes out of sight.
pub fn shown<H: ProjectsHost>(s: &H, rows: usize) -> usize {
    let shown = &s.projects().steady.shown;
    shown.set(shown.get().max(rows));
    shown.get()
}

/// Notices the pointer on `list`, which has the rows and their heading.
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
