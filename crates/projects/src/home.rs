//! The start screen: what waits for the user, a card for each project, and what the tracker knows.

use std::collections::HashMap;

use host::Place;
use look::{corner, motion, size, space, text};
use rune::{Color, El, Tx, col, el, row, spacer};
use types::tracker::{Change, Content, Happened, MessageRef, Record, Reminder, Task, TaskState};
use types::{Message, State as Doing, Waits};

use crate::asks::Stops;
use crate::bits::{self, count};
use crate::doing::{Goings, Sum, goings, pressing, sums, words};
use crate::{Places, ProjectsHost, asks, finder, first, icons, notes, settled, timeline, work};

/// The narrowest that a project's card gets before they stand in fewer columns, and the most columns that the page has.
const CARD: f32 = 260.0;
const COLUMNS: usize = 3;
/// How many channels a card names, and how many tasks the home page lists.
const NAMED: usize = 4;
const TASKS: usize = 8;

pub fn view<H: ProjectsHost>(s: &H, places: Places) -> El {
    let look = s.look();
    let section = |key: &str, words: &str, content: Vec<El>| {
        col().key(key.to_owned()).w_full().gap(space::S).child(bits::title(look, words)).children(content)
    };
    // What nobody else drew comes from the tracker's records.
    let (first, provider) = (first::begins(s), places.provider);
    let places = Places {
        provider: None,
        tasks: places.tasks.or_else(|| tasks(s)),
        timeline: places.timeline.or_else(|| timeline::view(s)),
        reports: places.reports.or_else(|| reports(s)),
        bookmarks: places.bookmarks.or_else(|| bookmarks(s)),
        reminders: places.reminders.or_else(|| reminders(s)),
        ..places
    };
    let without = asks::without_record(s).map(|words| bits::note(look, words).wrap());
    let projects = cards(s).into_iter().chain(without).collect();
    let mut all = match waits(s) {
        // What waits is seen even before the first message.
        None if first => vec![section("first", "First steps", first::steps(s, provider))],
        waits => vec![section("waits", "Waits for you", waits.unwrap_or_else(|| vec![bits::note(look, "Nothing.")]))],
    };
    if !(first && s.store().projects.order().is_empty()) {
        all.push(section("projects", "Projects", projects));
    }
    all.extend(places.filled().into_iter().map(|(key, title, content)| section(key, title, vec![content])));
    timeline::watch(s, bits::page(look, "home", all))
}

fn card(look: &look::Look) -> El {
    col().w_full().radius(corner::ROW).fill(look.raised)
}

// What waits

/// `None`: nothing waits.
fn waits<H: ProjectsHost>(s: &H) -> Option<Vec<El>> {
    let look = s.look();
    let store = s.store();
    let requests = store.requests().iter().map(|request| {
        let home = store.home_of_request(request);
        let name = request.session.as_deref().map(|id| format!("#{}", s.name(id)));
        let place = Place::Request(request.id.clone());
        waiting(s, format!("waits-{}", request.id), home, name, request.words(), place)
    });
    // The question itself is asked in the threads, by the part "Approvals and questions".
    let used_up = store.used_up().into_iter().map(|by| {
        let first = by.sessions[0];
        let threads = count(by.sessions.len(), "thread waits", "threads wait");
        let limit = by.used_up.limit.as_deref().map(|limit| format!(" \"{limit}\"")).unwrap_or_default();
        let renews = by.used_up.renews.map(|at| format!(" It renews {}.", bits::when(s.now(), at))).unwrap_or_default();
        let words = format!("The limit{limit} of {} is used up, and {threads}.{renews}", by.used_up.provider);
        let key = format!("waits-limit-{}-{}", by.used_up.provider, by.used_up.limit.as_deref().unwrap_or_default());
        let place = Place::Session(first.id.clone());
        waiting(s, key, store.home(&first.id), Some(format!("#{}", s.name(&first.id))), words, place)
    });
    let mut rows: Vec<El> = requests.chain(used_up).chain(notes::rows(s)).chain(asks::rows(s)).collect();
    let note = match store.waits {
        Waits::Unsure => Some("Something else may wait, but the server didn't say."),
        Waits::Unknown => Some("Looking for what waits for you."),
        Waits::Known if rows.is_empty() => return None,
        Waits::Known => None,
    };
    rows.extend(note.map(|words| bits::note(look, words)));
    Some(vec![col().w_full().gap(space::XS).motion(motion::ASIDE).children(rows)])
}

fn waiting<H: ProjectsHost>(
    s: &H,
    key: String,
    home: Option<&str>,
    name: Option<String>,
    words: String,
    place: Place,
) -> El {
    let look = s.look();
    let project = home.map(|home| s.store().projects.name(home)).unwrap_or("A project");
    let from = name.map_or_else(|| project.to_owned(), |name| format!("{project}  {name}"));
    bits::pressable(look, key, format!("{words} {from}"))
        .w_full()
        .gap(space::M)
        .padding(space::M)
        .fill(look.raised)
        .hover(look.selected)
        .child(match home {
            Some(home) => icons::icon(s, home, size::PROJECT),
            None => look::project(look, project, size::PROJECT),
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(rune::text(words).font(text::NAME).color(look.text).max_lines(2).wrap_anywhere())
                .child(bits::note(look, from).truncate()),
        )
        .child(rune::text("Answer").font(text::SMALL).color(look.waits).nowrap())
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(place.clone(), tx))
}

// The projects

fn cards<H: ProjectsHost>(s: &H) -> Vec<El> {
    let look = s.look();
    let order = s.store().projects.order();
    if order.is_empty() {
        let lost = s.store().offline.is_some() || s.listed();
        return if lost { Vec::new() } else { vec![bits::note(look, "Loading the projects.")] };
    }
    let goings = goings(s);
    let sums = sums(s, &goings);
    let cards = order.iter().map(|home| project(s, home, sums.get(home).copied().unwrap_or_default(), &goings));
    // Not a grid: its columns are never narrower than a card, and with large text a phone is.
    let share = |card: El| card.grow(1.0).flex_basis(CARD).min_w(0.0).max_w_frac(1.0);
    // They keep the cards of the last row as wide as the others.
    let fill = (1..COLUMNS).map(|_| share(el().h(0.0)));
    vec![row().w_full().flex_wrap().gap(space::S).children(cards.map(share)).children(fill)]
}

fn project<'a, H: ProjectsHost>(s: &'a H, home: &str, sum: Sum, goings: &Goings<'a>) -> El {
    let look = s.look();
    let name = s.store().projects.name(home).to_owned();
    let color = if sum.waits > 0 { look.waits } else { look.muted };
    let folder = home.to_owned();
    let head = bits::pressable(look, format!("open-{home}"), format!("Open {name}, {}", sum.words()))
        .help(home.to_owned())
        .w_full()
        .gap(space::S)
        .padding(space::S)
        .child(icons::icon(s, home, size::PROJECT))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(rune::text(name).font(text::NAME).color(look.text).truncate())
                .child(rune::text(sum.words()).font(text::SMALL).color(color).truncate()),
        )
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Project(folder.clone()), tx));
    let named = pressing(s, home, goings);
    let none = named.is_empty().then(|| row().px(space::S).child(bits::note(look, "No conversations yet")));
    let rows = named.into_iter().take(NAMED).map(|(id, state)| {
        let (mark, said) = words(s, id);
        let aside = match s.store().session(id).filter(|_| state == Doing::Idle) {
            Some(info) => bits::note(look, bits::ago(s.now(), info.active())).nowrap(),
            None => look::mark(look, mark, said),
        };
        let (name, session) = (s.name(id), id.to_owned());
        bits::pressable(look, format!("on-card-{id}"), format!("{name}, {said}"))
            .w_full()
            .h(bits::low(look, 26.0))
            .gap(space::S)
            .px(space::S)
            .child(rune::text("#").font(text::SMALL).color(look.muted))
            .child(rune::text(name).font(text::SMALL).color(look.text).truncate().grow(1.0).min_w(0.0))
            .child(aside)
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(session.clone()), tx))
    });
    let card = card(look).key(format!("card-{home}")).role("group").min_w(0.0).padding(space::XS);
    card.child(head).children(none).children(rows)
}

// What the tracker knows

pub fn project_of<'a, H: ProjectsHost>(s: &'a H, record: &Record) -> &'a str {
    let project = record.content.project().and_then(|id| s.store().records.get(id));
    match project.map(|record| &record.content) {
        Some(Content::Project(project)) => &project.name,
        _ => "A project",
    }
}

/// A task as Home lists it.
struct Listed<'a> {
    record: &'a Record,
    task: &'a Task,
    words: &'static str,
    color: Color,
    /// Its group, from top to bottom, and its place in there.
    order: u8,
    place: f64,
    /// Whether it has a button to stop it, and one to start it.
    stops: bool,
    starts: bool,
}

/// The tasks that need the user, those that run, what comes next, and what ended not long ago.
fn listed<H: ProjectsHost>(s: &H) -> Vec<Listed<'_>> {
    let look = s.look();
    let users = asks::users_words(s);
    let mut all: Vec<Listed> = Vec::new();
    work::did("records");
    for record in s.store().records.iter() {
        let Content::Task(task) = &record.content else { continue };
        let task: &Task = task;
        let starting = asks::starting(s, record);
        let place = task.position;
        // The plugin for tasks puts the session in once an agent has it.
        let (order, words, color, place) = match (asks::stops(s, record, task), task.state) {
            // One that was stopped just now stays where it was.
            (Some(Stops::Soon), _) => (1, "is being stopped", look.muted, place),
            (Some(Stops::Not), _) => (1, "stopped, and its agent works", look.waits, place),
            (None, TaskState::NeedsUser) if !starting => (0, "waits for you", look.waits, place),
            (None, TaskState::Working) if asks::left(s, record, task) && !starting => {
                (1, "nobody started it", look.link, place)
            }
            (None, TaskState::Working) if task.session.is_some() && !starting => (1, "works", look.link, place),
            (None, TaskState::Next) if !starting => (2, "next", look.muted, place),
            (None, _) if starting || task.state == TaskState::Working => (1, "is being started", look.link, place),
            // Of those that ended the last one comes first.
            (None, _) if asks::ended(s, record, task) => {
                let stopped = users.get(&*record.id).is_some_and(|(what, _)| *what == Happened::Failed);
                let (words, color) = if stopped { ("stopped", look.muted) } else { ("failed", look.failed) };
                (3, words, color, -record.changed.at as f64)
            }
            _ => continue,
        };
        // One that waits for the user's word has its buttons above, beside what it gives.
        let here = task.state != TaskState::NeedsUser || task.session.is_some();
        let stops = here && asks::can_stop(s, record, task);
        let starts = here && asks::can_start(s, record, task);
        all.push(Listed { record, task, words, color, order, place, stops, starts });
    }
    all.sort_by(|a, b| a.order.cmp(&b.order).then(a.place.total_cmp(&b.place)));
    all
}

fn tasks<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let listed = listed(s);
    if listed.is_empty() {
        return None;
    }
    let left = if s.projects().asks.all { 0 } else { listed.len().saturating_sub(TASKS) };
    let shown = listed.len() - left;
    let rows = listed.into_iter().take(shown).map(|Listed { record, task, words, color, stops, starts, .. }| {
        let leaves = asks::leaves(s, task).filter(|_| words == "stopped");
        let (words, color) = settled::missed(s, &record.id).map_or((words, color), |words| (words, look.waits));
        let row = bits::pressable(look, format!("task-{}", record.id), format!("{}, {words}", task.goal))
            .w_full()
            .h(look.row)
            .gap(space::S)
            .px(space::S)
            .child(rune::text(task.goal.clone()).font(text::BODY).color(look.text).truncate().shrink())
            .child(look::badge(look, project_of(s, record)))
            .child(spacer())
            .child(rune::text(words).font(text::SMALL).color(color).nowrap())
            .children(stops.then(|| asks::stop(s, record, task)))
            .children(starts.then(|| asks::start(s, record, task)));
        let row = match task.session.clone().filter(|id| s.store().session(id).is_some()) {
            Some(id) => row.on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(id.clone()), tx)),
            None => row,
        };
        let below = |line: El| col().w_full().px(space::S).pb(space::XS).child(line);
        col()
            .key(format!("of-{}", record.id))
            .w_full()
            .child(row)
            .children(starts.then(|| below(asks::gives_line(s, task))))
            .children(leaves.map(|words| below(bits::note(look, words).wrap_anywhere())))
    });
    let more = (left > 0).then(|| {
        look::button(look, "all-tasks", &format!("Show {left} more"))
            .on_press(|s: &mut H, _: &mut Tx| s.projects_mut().asks.all = true)
    });
    Some(card(look).padding(space::XS).children(rows).children(more))
}

/// The newest report of each project.
fn reports<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let mut newest: Vec<&Record> = Vec::new();
    work::did("records");
    // They come in the order they were made.
    for record in s.store().records.iter().filter(|record| matches!(record.content, Content::Report(_))) {
        newest.retain(|known| known.content.project() != record.content.project());
        newest.insert(0, record);
    }
    let mut without = asks::can_report(s);
    let can = without.clone();
    without.retain(|home| !newest.iter().any(|record| asks::home_of(s, record) == Some(home)));
    if newest.is_empty() && without.is_empty() {
        return None;
    }
    let cards = newest.into_iter().filter_map(|record| {
        let Content::Report(report) = &record.content else { return None };
        let part = |name: &str, words: &str, color: Color| {
            (!words.is_empty()).then(|| {
                let name = rune::text(name.to_owned()).font(text::SMALL).color(color).w(84.0).shrink_by(0.0);
                let words = bits::body(look, words).wrap().grow(1.0).min_w(0.0);
                row().w_full().gap(space::S).items_baseline().child(name).child(words)
            })
        };
        let head = row()
            .items_center()
            .gap(space::S)
            .child(look::badge(look, project_of(s, record)))
            .child(bits::note(look, bits::ago(s.now(), record.made.at)))
            .child(spacer())
            .children(asks::home_of(s, record).filter(|home| can.contains(home)).map(|home| asks::update_now(s, home)));
        let parts = [
            part("Now", &report.now, look.muted),
            part("Waits for you", &report.waits, look.waits),
            part("Next", &report.next, look.muted),
        ];
        let card = card(look).key(format!("report-{}", record.id)).padding(space::M).gap(space::XS);
        Some(card.child(head).children(parts.into_iter().flatten()))
    });
    let without = without.into_iter().map(|home| {
        let name = s.store().projects.name(home);
        card(look).key(format!("no-report-{home}")).padding(space::M).child(
            row()
                .items_center()
                .gap(space::S)
                .child(look::badge(look, name))
                .child(bits::note(look, "No report yet"))
                .child(spacer())
                .child(asks::update_now(s, home)),
        )
    });
    Some(col().w_full().gap(space::XS).children(cards).children(without))
}

/// What [`finder::edits`] gives.
type Edits<'a> = HashMap<(&'a str, &'a str), Option<&'a str>>;

/// The first words of the message, when the window has it.
fn quote<H: ProjectsHost>(s: &H, edits: &Edits, on: &MessageRef) -> Option<String> {
    let messages = &s.store().talk(&on.session)?.messages;
    let text = match messages.iter().find(|message| message.id() == on.message)? {
        Message::User(message) => message.text.clone(),
        Message::Reply(reply) => reply.text(),
        Message::Notice(_) | Message::Compaction(_) => return None,
    };
    let text = match edits.get(&(on.session.as_str(), on.message.as_str())) {
        Some(newer) => (*newer)?.to_owned(),
        None => text,
    };
    Some(text.split_whitespace().take(30).collect::<Vec<_>>().join(" "))
}

/// A row that leads to a message, with a button at its end.
fn marked<H: ProjectsHost>(
    s: &H,
    edits: &Edits,
    id: &str,
    on: &MessageRef,
    note: &str,
    aside: Option<El>,
    button: El,
) -> El {
    let look = s.look();
    let quote = quote(s, edits, on);
    let title = if note.is_empty() { quote.clone().unwrap_or_else(|| "A message".into()) } else { note.to_owned() };
    let from = format!("#{}", s.name(&on.session));
    let below =
        if note.is_empty() { from } else { [Some(from), quote].into_iter().flatten().collect::<Vec<_>>().join("  ") };
    let on = on.clone();
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(bits::body(look, title.clone()).truncate())
        .child(bits::note(look, below).truncate());
    bits::pressable(look, format!("marked-{id}"), title)
        .w_full()
        .gap(space::M)
        .px(space::S)
        .py(space::XS)
        .child(words)
        .children(aside)
        .child(button)
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Message(on.clone()), tx))
}

fn bookmarks<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let edits = finder::edits(s);
    let mut rows = Vec::new();
    work::did("records");
    for record in s.store().records.iter() {
        let Content::Bookmark(mark) = &record.content else { continue };
        let (id, revision) = (record.id.clone(), record.revision);
        let remove = look::icon_button(look, &format!("unmark-{id}"), "Remove the bookmark", &bits::CLOSE).on_press(
            move |s: &mut H, _: &mut Tx| {
                s.save(Change::Remove { id: id.clone(), revision });
            },
        );
        rows.insert(0, marked(s, &edits, &record.id, &mark.on, &mark.note, None, remove));
    }
    (!rows.is_empty()).then(|| card(look).padding(space::XS).children(rows))
}

/// Those that aren't done, the next one first.
fn reminders<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let edits = finder::edits(s);
    let mut found: Vec<(&Record, &Reminder)> = Vec::new();
    work::did("records");
    for record in s.store().records.iter() {
        match &record.content {
            Content::Reminder(reminder) if !reminder.done => found.push((record, reminder)),
            _ => {}
        }
    }
    found.sort_by_key(|(_, reminder)| reminder.at);
    let rows = found.iter().map(|(record, reminder)| {
        let done = Change::Save {
            id: record.id.clone(),
            content: Content::Reminder(Reminder { done: true, ..(*reminder).clone() }),
            revision: record.revision,
        };
        let done = look::icon_button(look, &format!("done-{}", record.id), "Done", &bits::PUT_AWAY).on_press(
            move |s: &mut H, _: &mut Tx| {
                s.save(done.clone());
            },
        );
        let due = reminder.at <= s.now();
        let words = bits::when(s.now(), reminder.at);
        let at = rune::text(words).font(text::SMALL).color(if due { look.waits } else { look.muted }).nowrap();
        marked(s, &edits, &record.id, &reminder.on, &reminder.note, Some(at), done)
    });
    let rows: Vec<El> = rows.collect();
    (!rows.is_empty()).then(|| card(look).padding(space::XS).children(rows))
}
