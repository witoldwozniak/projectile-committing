//! What stands above the messages of a thread whose agent has a task: what it is to do, how it stands, what came out and how
//! that was checked. Without it the user would have to read the whole thread for that.

use host::{Beside, Place};
use look::{size, space, text};
use rune::{El, Tx, col, row};
use types::Item;
use types::agents::{Place as Works, Since};
use types::tracker::{Record, Task, TaskState};

use crate::{ProjectsHost, asks, bits, home, settled};

/// How high it may get when all of it is shown. The conversation keeps its room, and the rest scrolls.
const MOST: f32 = 240.0;

/// The task of the thread `session` and its state. `None` as well for one of a duel, which stands under "Duels" with all
/// that it needs, and says nothing of who is who.
fn task<'a, H: ProjectsHost>(s: &'a H, session: &str) -> Option<(&'a Record, &'a Task)> {
    let (record, task) = s.store().records.task_of(session)?;
    (!asks::in_duel(s, record)).then_some((record, task))
}

/// Whether the button that stops the thread `session` stands there, so nobody else needs one. After the click on it, too: another
/// one would look as if that hadn't counted.
pub fn stops<H: ProjectsHost>(s: &H, session: &str) -> bool {
    task(s, session).is_some_and(|(record, task)| {
        has_buttons(s, record, task) && (asks::can_stop(s, record, task) || asks::stopping(s, record, task))
    })
}

/// One that is held back has them on its card above the text box, beside what they agree to.
fn has_buttons<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    !(task.state == TaskState::NeedsUser && asks::goes_on(s, record, task))
}

pub fn view<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    let (record, task) = task(s, session)?;
    let look = s.look();
    let fold = format!("head-{}", record.id);
    let open = s.projects().asks.is_unfolded(&fold);
    let (state, mark) = home::stands(s, record, task);
    let end = asks::end(s, record, task);
    let line = |name: &str, words: &str| {
        let shown = look::plain(&if open { words.to_owned() } else { bits::flat(words) });
        let shown = rune::text(shown).font(text::SMALL).color(look.text).selectable(open).grow(1.0).min_w(0.0);
        let shown = if open { shown.wrap_anywhere() } else { shown.truncate() };
        let name = bits::note(look, name.to_owned()).w(66.0).shrink_by(0.0);
        row().w_full().gap(space::S).items_baseline().child(name).child(shown)
    };
    let came = end.map(|event| asks::without_goal(&event.text, &task.goal));
    // What the program writes down about a failure has its reason beside it, and there a Worker says how it checked.
    let why = end.and_then(|event| event.why.as_deref());
    let mut lines = vec![line("Goal", &task.goal)];
    lines.extend(came.map(|words| line("Result", &words)));
    lines.extend(why.map(|words| line(if task.state == TaskState::Done { "Checked" } else { "Why" }, words)));
    if open && end.is_none() && !task.check.is_empty() {
        lines.push(line("Done when", &task.check));
    }
    lines.extend(
        asks::leaves(s, task).filter(|_| open && task.state != TaskState::Working).map(|words| line("Files", &words)),
    );
    let lines = col().w_full().gap(space::XS).children(lines);
    // Somebody can change the task while it is read.
    let all = format!("{fold}-all-{}", record.revision);
    let lines = if open { asks::scrolls(s, all.clone(), MOST, lines.shrink_by(0.0)) } else { lines };

    let buttons = has_buttons(s, record, task);
    let stop = (buttons && asks::can_stop(s, record, task)).then(|| asks::stop(s, record, task));
    let starts = buttons && asks::can_start(s, record, task);
    // Whoever starts it has to see what it gives, and the whole goal, unless they know that.
    let ready = open || asks::knows(s, record, task);
    let start = starts.then(|| match ready {
        true if open => asks::start_once_read(s, record, task, &all),
        true => asks::start(s, record, task),
        false => first(s, record, task, &fold),
    });
    let gives = (starts && open).then(|| asks::gives_line(s, task));
    let changed = asks::changed_since(s, record, task).filter(|_| starts || stop.is_some());
    let changed = changed.map(|words| bits::note(look, words).color(look.waits).wrap_anywhere());
    let missed = settled::missed(s, &record.id).filter(|_| buttons);
    let missed = missed.map(|words| bits::note(look, words).color(look.waits).wrap_anywhere());
    // The display shows what belongs to the conversation that is open, so beside another one there is no such button.
    let here = s.place() == Place::Session(session.to_owned()) && s.store().session(session).is_some();
    let changes = here.then(|| {
        let since = match task.place {
            Works::NewWorktree { .. } => Since::MainBranch,
            Works::Folder(_) => Since::LastCommit,
        };
        asks::small(look, "head-changes", "Changes")
            .help("Shows on the display what changed in its folder")
            .on_press(move |s: &mut H, tx: &mut Tx| s.show(Item::Changes { since }, Beside::Tab, tx))
    });
    let more = asks::small(look, &fold, if open { "Less" } else { "More" })
        .label(if open { "Show less about the task" } else { "Show all about the task" })
        .on_press({
            let fold = fold.clone();
            move |s: &mut H, _: &mut Tx| s.projects_mut().asks.turn(&fold)
        });
    let title = row()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(space::S)
        .child(bits::note(look, "Task"))
        .child(rune::text(state).font(text::NAME).color(look.state(mark)).nowrap().grow(1.0))
        .child(row().flex_wrap().gap(space::S).children(stop).children(start).children(changes).child(more));
    let body = col()
        .key(format!("head-of-{session}"))
        .role("group")
        .label(format!("The task: {}, {state}", task.goal))
        .w_full()
        .px(space::L)
        .py(space::S)
        .gap(space::XS)
        .child(title)
        .children(missed)
        .child(lines)
        .children(gives)
        .children(changed);
    let line = rune::el().w_full().h(size::LINE).fill(look.line);
    Some(col().w_full().shrink_by(0.0).fill(look.chat).child(body).child(line))
}

/// Stands in place of the button that starts the task, and shows all about it.
fn first<H: ProjectsHost>(s: &H, record: &Record, task: &Task, fold: &str) -> El {
    let name = format!("{}\u{2026}", asks::starts_as(task));
    let fold = fold.to_owned();
    asks::small(s.look(), &format!("look-{}", record.id), &name)
        .label(format!("{name}: {}", task.goal))
        .help("Shows what it gives the agent first")
        .on_press(move |s: &mut H, _: &mut Tx| {
            if !s.projects().asks.is_unfolded(&fold) {
                s.projects_mut().asks.turn(&fold);
            }
        })
}
