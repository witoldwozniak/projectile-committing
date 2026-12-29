//! The duels on the start screen: what is suggested, what runs, what waits for the choice, and the table.

use host::Host;
use look::{Mark, corner, space};
use rune::{El, Tx, col, row, spacer};
use types::blind::{is_open, is_part};
use types::tracker::{Change, Content, Duel, Record, TaskState};

use crate::{DuelHost, bits, compare, stands, start, table, task, was_read};

/// So long all of a duel may take to be written down (`WRITTEN_MS` in `team/config/tasks/duels.ts`).
const WRITTEN: i64 = 60_000;

/// `None` while there never was a duel.
pub fn view<H: DuelHost>(s: &H) -> Option<El> {
    let look = s.look();
    let duels: Vec<(&Record, &Duel)> = s
        .store()
        .records
        .iter()
        .filter_map(|record| match &record.content {
            Content::Duel(duel) => Some((record, duel)),
            _ => None,
        })
        .collect();
    if duels.is_empty() {
        return None;
    }
    let open = duels.iter().filter(|(_, duel)| duel.choice.is_none());
    let mut open: Vec<_> = open.map(|(record, duel)| (rank(s, record, duel), *record, *duel)).collect();
    // What waits for the user comes first.
    open.sort_by_key(|(rank, record, _)| (*rank, record.made.at));
    let rows = open.into_iter().filter_map(|(_, record, duel)| match is_open(record, duel) {
        true if torn(s, record, duel) => Some(broken(s, record)),
        true => Some(line(s, record, duel)),
        false => suggested(s, record, duel),
    });
    let decided = duels.iter().filter(|(_, duel)| duel.choice.is_some()).count();
    let shown = s.duels().table;
    let words = if shown { "Hide the table" } else { "How the models did" };
    let table = (decided > 0).then(|| {
        look::button(look, "duel-table-open", words)
            .expanded(shown)
            .on_press(|s: &mut H, _: &mut Tx| s.duels_mut().table = !s.duels().table)
    });
    let begin = look::button(look, "duel-new", "New duel").on_press(|s: &mut H, tx: &mut Tx| start::open(s, tx));
    let past = (decided > 0).then(|| bits::note(look, format!("{decided} decided")));
    let foot = row().w_full().items_center().gap(space::S).child(begin).children(table).child(spacer()).children(past);
    let all = col().w_full().gap(space::XS).children(rows).child(foot);
    Some(all.children((shown && decided > 0).then(|| table::view(s))))
}

/// The window that started it ended before it had written all of it down, so the program for tasks begins nothing.
fn torn<H: DuelHost>(s: &H, record: &Record, duel: &Duel) -> bool {
    let all = std::iter::once(&duel.task).chain(&duel.attempts).all(|id| task(s, id).is_some());
    !all && s.now() - record.made.at >= WRITTEN
}

fn broken<H: DuelHost>(s: &H, record: &Record) -> El {
    let look = s.look();
    let (id, name) = (record.id.clone(), format!("torn-{}", record.id));
    let seen = name.clone();
    let away = look::button(look, &format!("duel-away-{id}"), "Take it away").on_press(move |s: &mut H, _: &mut Tx| {
        if was_read(s, &seen) {
            remove(s, &id);
        }
    });
    let about = "Not all of it could be written down, or a part was removed. Start another one.".to_owned();
    stands::<H>(card(s, name.clone()).child(words(s, "A duel that isn't whole", about)).child(away), name)
}

fn rank<H: DuelHost>(s: &H, record: &Record, duel: &Duel) -> u8 {
    u8::from(is_open(record, duel) && !compare::needs(s, duel) && !compare::are_through(s, duel))
}

fn card<H: Host>(s: &H, key: String) -> El {
    row()
        .key(key)
        .w_full()
        .min_h(s.look().row)
        .items_center()
        .gap(space::S)
        .padding(space::S)
        .radius(corner::ROW)
        .fill(s.look().raised)
}

fn words<H: Host>(s: &H, goal: &str, about: String) -> El {
    let look = s.look();
    col()
        .grow(1.0)
        .min_w(0.0)
        .child(bits::body(look, bits::line(goal)).truncate())
        .child(bits::note(look, about).truncate())
}

fn goal<'a, H: Host>(s: &'a H, duel: &Duel) -> &'a str {
    task(s, &duel.task).map_or("A task that was removed", |(_, task)| &task.goal)
}

/// The user's duels that run or wait for the choice, where they can't be compared: on the phone.
pub fn glance<H: Host>(s: &H) -> Option<El> {
    let open = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Duel(duel) if is_open(record, duel) => Some(state(s, record, duel).0),
        _ => None,
    });
    let open: Vec<El> = open.collect();
    let note = bits::note(s.look(), "A duel is compared and decided on the computer.").wrap();
    (!open.is_empty()).then(|| col().w_full().gap(space::XS).children(open).child(note))
}

/// The duel's row, and what it says about the state.
fn state<H: Host>(s: &H, record: &Record, duel: &Duel) -> (El, String) {
    let states = duel.attempts.iter().enumerate().filter_map(|(at, id)| {
        let state = task(s, id)?.1.state;
        (state == TaskState::NeedsUser).then(|| format!("Attempt {} needs you", bits::letter(at)))
    });
    let states: Vec<String> = states.collect();
    let (mark, said) = if compare::are_through(s, duel) {
        (Mark::Waits, "Choose".to_owned())
    } else if states.is_empty() {
        (Mark::Works, "works".to_owned())
    } else {
        (Mark::Waits, states.join(", "))
    };
    let about = format!("{} attempts at {}", duel.attempts.len(), bits::line(&duel.kind_of_work));
    let row = card(s, format!("duel-line-{}", record.id)).child(words(s, goal(s, duel), about));
    (row.child(look::mark(s.look(), mark, &said)), said)
}

fn line<H: DuelHost>(s: &H, record: &Record, duel: &Duel) -> El {
    let look = s.look();
    let (row, said) = state(s, record, duel);
    let id = record.id.clone();
    row.role("button")
        .label(format!("Duel: {}, {said}", bits::line(goal(s, duel))))
        .focusable(true)
        .hover(look.selected)
        .focus_ring(2.0, -2.0, look.accent)
        .on_press(move |s: &mut H, tx: &mut Tx| {
            crate::open(s, &id, tx);
        })
}

/// One that an agent suggests. It is there once all of its tasks are.
fn suggested<H: DuelHost>(s: &H, record: &Record, duel: &Duel) -> Option<El> {
    let look = s.look();
    let own = |id: &String| s.store().records.get(id).is_some_and(|part| is_part(record, part));
    if !std::iter::once(&duel.task).chain(&duel.attempts).all(own) {
        return None;
    }
    let name = format!("suggested-{}", record.id);
    let about = format!("An agent suggests a duel of {} models. Nothing has started.", duel.attempts.len());
    let (look_at, drop, seen) = (record.id.clone(), record.id.clone(), name.clone());
    let see = look::button(look, &format!("duel-see-{}", record.id), "Look at it").fill(look.accent);
    let see = see.on_press(move |s: &mut H, _: &mut Tx| start::from_suggestion(s, &look_at));
    let no = look::button(look, &format!("duel-no-{}", record.id), "No").on_press(move |s: &mut H, _: &mut Tx| {
        if was_read(s, &seen) {
            remove(s, &drop);
        }
    });
    Some(stands::<H>(card(s, name.clone()).child(words(s, goal(s, duel), about)).child(see).child(no), name))
}

/// Takes a suggestion away, with its tasks.
pub fn remove<H: DuelHost>(s: &mut H, id: &str) {
    let Some((record, duel)) = crate::duel(s, id) else { return };
    // An agent can name any task in it, also one of the user's.
    let parts = duel.attempts.iter().chain([&duel.task]).filter_map(|id| s.store().records.get(id));
    let parts = parts.filter(|part| is_part(record, part));
    // The duel last: as long as it is there, its tasks count as parts of it.
    let all: Vec<(String, u64)> = parts.chain([record]).map(|record| (record.id.clone(), record.revision)).collect();
    for (id, revision) in all {
        s.save(Change::Remove { id, revision });
    }
}
