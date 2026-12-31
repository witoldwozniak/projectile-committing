//! The start screen: what waits for the user, what ended while they were away and what works now, and the lists behind it
//! ([`shelf`]), with a row for each project and what the tracker knows.

use std::collections::{HashMap, HashSet};

use host::Place;
use look::{Mark, Part, motion, size, space, text};
use rune::{El, Side, Span, Tx, col, el, row, spacer};
use types::tracker::{Change, Content, Happened, MessageRef, Record, Reminder, Report, Task, TaskState};
use types::{Message, State as Doing, Time, Waits};

use crate::asks::Stops;
use crate::bits;
use crate::doing::{Goings, Sum, goings, pressing, sums, words};
use crate::{
    OnDisk, Places, ProjectsHost, asks, finder, first, icons, menu, settled, shelf, steady, task, timeline, waits, work,
};

/// How many channels a project names, and how many tasks its list shows at least before the rest is asked for.
const NAMED: usize = 4;
const TASKS: usize = 20;
/// Where the names of the projects begin, and those of their channels below them.
const NAMES: f32 = space::S + size::PROJECT + space::S;
/// With more projects than this, their rows name no channels. The strip has all of them, one click away.
const MANY: usize = 6;

pub fn view<H: ProjectsHost>(s: &H, mut places: Places) -> El {
    // The lists behind it are Home too: whoever reads there is here.
    let page = shelf::view(s, &mut places).unwrap_or_else(|| front(s, places));
    timeline::watch(s, page)
}

/// Home itself: what needs the user, what ended while they were away, what works now, and a line for each list.
fn front<H: ProjectsHost>(s: &H, mut places: Places) -> El {
    let look = s.look();
    // What waits is seen even before the first message.
    let first = first::begins(s) && waits::all(s).is_empty();
    let part = |key: &str, about: f32, content: El| Part { key: key.to_owned(), about, content };
    let mut all: Vec<Part> = Vec::new();
    all.extend(places.update.take().map(|card| part("update", 220.0, col().child(card))));
    all.push(if first {
        let steps = first::steps(s, places.provider);
        part("first", 420.0, col().gap(space::S).child(bits::title(look, "First steps")).children(steps))
    } else {
        part("waits", 200.0, waits(s))
    });
    let is_loading = !first && s.store().projects.order().is_empty() && s.store().offline.is_none() && !s.listed();
    all.extend(is_loading.then(|| part("loading", 20.0, bits::note(look, "Loading the projects."))));
    all.extend(timeline::news(s).map(|news| part("news", 220.0, news)));
    all.extend(works_now(s).map(|works| part("works", 40.0, works)));
    all.extend(shelf::lines(s, &places).map(|lines| part("more", 240.0, lines)));
    // It comes and goes in the first seconds, and moves nothing down here.
    // Whoever has no project yet has no task either, and needn't hear that it is looked for.
    let looks = s.store().records.offline.is_some() || !s.store().projects.order().is_empty();
    let unsure = asks::unsure(s).filter(|_| first && looks).map(|words| bits::note(look, words).wrap());
    all.extend(unsure.map(|words| part("unsure", 20.0, col().child(words))));
    look::column(look, s.pages(), H::pages, "home", None, None, all)
}

// What waits

fn waits<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let rows: Vec<El> = waits::all(s).iter().map(|waiting| waits::row(s, waiting)).collect();
    let (none, unsure) = (rows.is_empty(), asks::unsure(s));
    let note = match s.store().waits {
        Waits::Unsure if none => Some("Something may need you. The app couldn't find out."),
        Waits::Unsure => Some("Something else may need you. The app couldn't find out."),
        Waits::Unknown => Some("Looking for what needs you."),
        Waits::Known => (none && unsure.is_none()).then_some("Nothing needs you."),
    };
    let notes = note.map(str::to_owned).into_iter().chain(unsure);
    let notes = notes.map(|words| row().px(space::S).child(bits::note(look, words).wrap().shrink().min_w(0.0)));
    let title = (!none).then(|| row().px(space::S).child(bits::title(look, "Needs you")));
    let rows = col().w_full().gap(space::XS).motion(motion::ASIDE).children(rows).children(notes);
    col().gap(space::S).children(title).child(rows)
}

// What works now

/// Something that works, as Home names it.
struct Working<'a> {
    key: &'a str,
    name: String,
    project: Option<&'a str>,
    /// Said only where it is more than "working", because that stands above.
    words: Option<(Mark, &'static str)>,
    session: Option<&'a str>,
}

/// The tasks that are worked on, and the conversations that work without one. What works for one of them isn't named.
fn working<H: ProjectsHost>(s: &H) -> Vec<Working<'_>> {
    let store = s.store();
    let mut all: Vec<Working> = Vec::new();
    for Listed { record, task, words, mark, order, .. } in listed(s) {
        // Nobody works on one that isn't started, whatever the tracker says of it.
        if order != WORKS || words == "not started" {
            continue;
        }
        let session = task.session.as_deref().filter(|id| store.session(id).is_some());
        let words = (words != "working").then_some((mark, words));
        let (name, project) = (task.goal.clone(), Some(project_of(s, record)));
        all.push(Working { key: &record.id, name, project, words, session });
    }
    // Those of a duel stand there: which model works on what isn't told before the choice.
    let duels = types::blind::parts(&store.records);
    let of_duel = store.records.iter().filter(|record| duels.contains_key(&*record.id));
    let of_duel = of_duel.filter_map(|record| match &record.content {
        Content::Task(task) => task.session.as_deref(),
        _ => None,
    });
    let known: Vec<&str> = all.iter().filter_map(|one| one.session).chain(of_duel).collect();
    let mut works: Vec<&str> = store.working().filter(|id| crate::doing::state(s, id) == Doing::Works).collect();
    works.sort_unstable();
    for id in &works {
        let mut above = known.iter().chain(works.iter().filter(|other| *other != id));
        if above.any(|other| store.family.descends(id, other)) || store.session(id).is_none() {
            continue;
        }
        let project = crate::doing::home_of(s, id).map(|home| store.projects.name(home));
        let (mark, said) = words(s, id);
        let words = (said != "working").then_some((mark, said));
        all.push(Working { key: id, name: format!("#{}", s.name(id)), project, words, session: Some(id) });
    }
    all
}

/// One line that says how much works, and names it when it is opened.
fn works_now<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let all = working(s);
    if all.is_empty() {
        return None;
    }
    let open = s.projects().shelf.works;
    let says = format!("{} working", all.len());
    let head = bits::pressable(look, "works-now", says.clone())
        .expanded(open)
        .w_full()
        .h(look.row)
        .gap(space::S)
        .px(space::S)
        .child(bits::body(look, says))
        .child(bits::glyph(look, if open { &bits::DOWN } else { &bits::RIGHT }, size::ARROW))
        .on_press(|s: &mut H, _: &mut Tx| {
            let shelf = &mut s.projects_mut().shelf;
            shelf.works = !shelf.works;
        });
    let rows = open.then(|| {
        let rows = all.into_iter().map(|one| {
            let project = one.project.filter(|_| names_projects(s));
            let label = [Some(&*one.name), project, one.words.map(|(_, words)| words)];
            let label = label.into_iter().flatten().collect::<Vec<_>>().join(", ");
            let session = one.session.map(str::to_owned);
            bits::pressable(look, format!("works-{}", one.key), label)
                .w_full()
                .h(look.row)
                .gap(space::S)
                .px(space::S)
                .child(bits::body(look, bits::flat(&one.name)).truncate().shrink())
                .children(project.map(|name| look::label(look, name)))
                .child(spacer())
                .children(one.words.map(|(mark, words)| look::mark(look, mark, words).shrink_by(0.0)))
                .on_press(move |s: &mut H, tx: &mut Tx| match &session {
                    Some(session) => s.go(Place::Session(session.clone()), tx),
                    // It has no conversation yet, and its row says all that is known.
                    None => shelf::open(s, shelf::List::Tasks, tx),
                })
        });
        col().w_full().pl(space::L).children(rows)
    });
    Some(col().w_full().child(head).children(rows))
}

/// Whether a row says its project: with only one, all of them would say the same.
pub fn names_projects<H: ProjectsHost>(s: &H) -> bool {
    s.store().projects.order().len() > 1
}

// The projects

pub fn projects<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let without =
        asks::without_record(s).map(|words| row().px(space::S).child(bits::note(look, words).wrap().shrink()));
    let goings = goings(s);
    let sums = sums(s, &goings);
    let order = s.store().projects.order().iter();
    let rows = order.map(|home| project(s, home, sums.get(home).copied().unwrap_or_default(), &goings));
    col().w_full().gap(space::S).children(rows).children(without)
}

fn project<'a, H: ProjectsHost>(s: &'a H, home: &str, sum: Sum, goings: &Goings<'a>) -> El {
    let look = s.look();
    let name = s.store().projects.name(home).to_owned();
    let gone = s.folder_is(home) == OnDisk::Gone;
    let folder = home.to_owned();
    let says = if gone { "Its folder can't be found".to_owned() } else { sum.words() };
    // Only the part that needs the user or failed has a color, and the rest of the line stays quiet.
    let parts = if gone { vec![(Mark::Waits, says.clone())] } else { sum.parts() };
    let mut spans = Vec::new();
    let mut at = 0;
    for (mark, words) in &parts {
        spans.push(Span::new(at, at + words.len()).color(look.state(*mark)));
        at += words.len() + ", ".len();
    }
    let head = bits::pressable(look, format!("open-{home}"), format!("Open {name}, {says}"))
        .help(home.to_owned())
        .w_full()
        .gap(space::S)
        .px(space::S)
        .py(space::XS)
        .child(icons::icon(s, home, size::PROJECT))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(rune::text(name).font(text::NAME).color(look.text).truncate())
                .child(rune::rich(says, spans).font(text::SMALL).color(look.muted).truncate()),
        )
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Project(folder.clone()), tx));
    let card = col().w_full().key(format!("card-{home}")).role("group").min_w(0.0);
    if s.store().projects.order().len() > MANY {
        return card.child(head);
    }
    let named = pressing(s, home, goings);
    let none = named.is_empty().then(|| {
        let words = if s.store().is_loading(home) { "Loading\u{2026}" } else { "No channels yet" };
        row().pl(NAMES).child(bits::note(look, words))
    });
    let rows = named.into_iter().take(NAMED).map(|(id, state)| {
        let (mark, said) = words(s, id);
        let aside = match s.store().session(id).filter(|_| state == Doing::Idle) {
            Some(info) => bits::note(look, bits::ago(s.now(), info.active())).nowrap(),
            None => look::mark(look, mark, said),
        };
        let (name, session) = (s.name(id), id.to_owned());
        bits::pressable(look, format!("on-card-{id}"), format!("{name}, {said}"))
            .w_full()
            .h(bits::low(look, size::LOW))
            .gap(space::S)
            .pl(NAMES)
            .pr(space::S)
            .child(rune::text("#").font(text::SMALL).color(look.muted))
            .child(rune::text(name).font(text::SMALL).color(look.text).truncate().grow(1.0).min_w(0.0))
            .child(aside)
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(session.clone()), tx))
    });
    card.child(head).children(none).children(rows)
}

// What the tracker knows

pub fn project_of<'a, H: ProjectsHost>(s: &'a H, record: &Record) -> &'a str {
    let project = record.content.project().and_then(|id| s.store().records.get(id));
    match project.map(|record| &record.content) {
        Some(Content::Project(project)) => name_of(s, project),
        _ => "A project",
    }
}

/// What the user calls a project of the tracker.
pub fn name_of<'a, H: ProjectsHost>(s: &'a H, project: &'a types::tracker::Project) -> &'a str {
    let projects = &s.store().projects;
    let listed = projects.order().iter().find(|home| **home == project.directory).map(|home| projects.name(home));
    listed.or_else(|| projects.given_name(&project.directory)).unwrap_or(&project.name)
}

/// Whether the user took the project of `record` off the list. Then Home has only what needs them there or is worked on.
pub fn is_removed<H: ProjectsHost>(s: &H, record: &Record) -> bool {
    asks::home_of(s, record).is_some_and(|home| s.store().projects.is_removed(home))
}

/// The last group of [`Listed::order`] in which something goes on.
const WORKS: u8 = 1;

/// A task as Home lists it.
pub struct Listed<'a> {
    record: &'a Record,
    task: &'a Task,
    words: &'static str,
    mark: Mark,
    /// Its group, from top to bottom, and its place in there.
    order: u8,
    place: f64,
    /// Whether it has a button to stop it, and one to start it.
    stops: bool,
    starts: bool,
}

/// What the state of a task depends on besides its record.
struct Around<'a> {
    users: HashMap<&'a str, (Happened, Time)>,
    waiting: HashSet<&'a str>,
}

/// Whether the agent of `task` works. One that was answered does, and the tracker may hear of that later.
fn works<H: ProjectsHost>(s: &H, task: &Task) -> bool {
    task.session.as_ref().is_some_and(|session| s.store().works(session))
}

impl<'a> Around<'a> {
    fn of<H: ProjectsHost>(s: &'a H) -> Around<'a> {
        let waiting = asks::waiting(s).into_iter();
        let waiting = waiting.filter(|(_, task, waits)| *waits != asks::Waits::Talk || !works(s, task));
        Around { users: asks::users_words(s), waiting: waiting.map(|(record, ..)| &*record.id).collect() }
    }

    /// Its place in the list and the words for its state. `None`: it is over, and not worth a row there.
    fn row<H: ProjectsHost>(&self, s: &H, record: &Record, task: &Task) -> Option<(u8, &'static str, Mark, f64)> {
        let store = s.store();
        let works = works(s, task);
        let no_network = || task.session.as_ref().and_then(|id| store.session(id)).is_some_and(|info| info.no_network);
        // Also when a subagent of its Worker asks.
        let asks = || {
            let mut askers = store.requests().iter().filter_map(|request| request.session.as_deref());
            task.session.as_ref().is_some_and(|session| askers.any(|asker| store.family.descends(asker, session)))
        };
        let starting = asks::starting(s, record);
        let place = task.position;
        // The plugin for tasks puts the session in once an agent has it.
        Some(match (asks::stops(s, record, task), task.state) {
            // One that was stopped just now stays where it was.
            (Some(Stops::Soon), _) => (1, "stopping…", Mark::Quiet, place),
            (Some(Stops::Not), _) => (1, "stopped, but its agent still works", Mark::Waits, place),
            (None, _) if self.waiting.contains(&*record.id) => (0, "needs you", Mark::Waits, place),
            (None, TaskState::Working) if asks::left(s, record, task) && !starting => {
                (1, "not started", Mark::Quiet, place)
            }
            // It works for the harness, too, while it waits for an approval.
            (None, TaskState::NeedsUser) if asks() => (0, "needs you", Mark::Waits, place),
            (None, TaskState::NeedsUser) if works => (1, "working", Mark::Works, place),
            (None, TaskState::Working) if works && no_network() => (1, "waiting for the network", Mark::Quiet, place),
            (None, TaskState::Working) if task.session.is_some() && !starting => (1, "working", Mark::Works, place),
            (None, TaskState::Next) if !starting => (2, "not started", Mark::Quiet, place),
            (None, _) if starting || task.state == TaskState::Working => (1, "starting…", Mark::Works, place),
            // Of those that ended the last one comes first.
            (None, _) if asks::ended(s, record, task) => {
                let (words, mark) = self.over(record);
                (3, words, mark, -record.changed.at as f64)
            }
            _ => return None,
        })
    }

    /// The words for a task that came to nothing.
    fn over(&self, record: &Record) -> (&'static str, Mark) {
        let stopped = self.users.get(&*record.id).is_some_and(|(what, _)| *what == Happened::Failed);
        if stopped { ("stopped", Mark::Quiet) } else { ("failed", Mark::Failed) }
    }
}

/// How the task `record` stands, in the words of the list on Home.
pub fn stands<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> (&'static str, Mark) {
    let around = Around::of(s);
    match (around.row(s, record, task), task.state) {
        (Some((_, words, mark, _)), _) => (words, mark),
        (None, TaskState::Done) => ("done", Mark::Done),
        (None, _) => around.over(record),
    }
}

/// The tasks that need the user, those that run, what comes next, and what ended not long ago.
pub fn listed<H: ProjectsHost>(s: &H) -> Vec<Listed<'_>> {
    let around = Around::of(s);
    let mut all: Vec<Listed> = Vec::new();
    work::did("records");
    let duels = types::blind::parts(&s.store().records);
    let above = waits::tasks_above(s);
    for record in s.store().records.iter() {
        let Content::Task(task) = &record.content else { continue };
        // All of a duel stands under "Duels": the attempts, also those that lost, and what was given, which nobody starts.
        if duels.contains_key(&*record.id) {
            continue;
        }
        // It stands above, with what it asks.
        if above.contains(&*record.id) {
            continue;
        }
        let task: &Task = task;
        let Some((order, words, mark, place)) = around.row(s, record, task) else { continue };
        if order > WORKS && is_removed(s, record) {
            continue;
        }
        // One that waits for the user's word has its buttons above, beside what it gives.
        let talks = task.state == TaskState::NeedsUser && task.session.is_some() && !asks::goes_on(s, record, task);
        let here = !around.waiting.contains(&*record.id) || talks;
        let stops = here && asks::can_stop(s, record, task);
        let starts = here && asks::can_start(s, record, task);
        all.push(Listed { record, task, words, mark, order, place, stops, starts });
    }
    all.sort_by(|a, b| a.order.cmp(&b.order).then(a.place.total_cmp(&b.place)));
    all
}

pub fn tasks<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let mut found = listed(s);
    let now: Vec<(&Record, &'static str)> = found.iter().map(|listed| (listed.record, listed.words)).collect();
    let order = steady::order(s, &now);
    let above = waits::tasks_above(s);
    if order.is_empty() {
        return None;
    }
    let mut listed: Vec<Listed> = Vec::with_capacity(order.len());
    for (last, stands) in &order {
        if stands.is_some() {
            let at = found.iter().position(|listed| listed.record.id == last.id).expect("it stands in the list");
            listed.push(found.swap_remove(at));
            continue;
        }
        let now = s.store().records.get(&last.id).filter(|now| matches!(now.content, Content::Task(_)));
        let record: &Record = now.unwrap_or(last);
        let Content::Task(task) = &record.content else { unreachable!("only tasks have rows") };
        let (words, mark) = match task.state {
            _ if now.is_none() => ("deleted", Mark::Quiet),
            _ if above.contains(&*record.id) => ("needs you", Mark::Waits),
            TaskState::Done => ("finished", Mark::Done),
            TaskState::Failed => ("failed", Mark::Failed),
            _ => ("not in this list any more", Mark::Quiet),
        };
        listed.push(Listed { record, task, words, mark, order: WORKS, place: 0.0, stops: false, starts: false });
    }
    // While the rows keep their places, one that goes on can stand below others.
    let goes_on = listed.iter().rposition(|listed| listed.order <= WORKS).map_or(0, |last| last + 1);
    let shown = steady::shown(s, goes_on.max(TASKS));
    let left = if s.projects().asks.all { 0 } else { listed.len().saturating_sub(shown) };
    let shown = listed.len() - left;
    let rows = listed.into_iter().take(shown).map(|Listed { record, task, words, mark, stops, starts, .. }| {
        let has_room = |line: &str| steady::has_room(s, &record.id, line);
        // While somebody is there no button to start one comes up.
        let starts = starts && has_room("starts");
        let all = task::shows_all(s, &record.id);
        // Whoever starts it has to see what it gives, unless they know that.
        let ready = starts && (all && has_room("gives") || asks::knows(s, record, task));
        let result = (task.state == TaskState::Done).then(|| asks::result(s, record, task)).flatten();
        // Rights that somebody raised while it runs are a reason to stop it.
        let changed = (starts || stops).then(|| asks::changed_since(s, record, task)).flatten();
        let changed = changed.filter(|_| has_room("changed"));
        let leaves = asks::leaves(s, task).filter(|_| all && words == "stopped" && has_room("leaves"));
        // Beside the buttons it would push the title and them out of a narrow row.
        let missed = settled::missed(s, &record.id).filter(|_| has_room("missed"));
        let came = result.as_ref().map(|result| format!(": {result}")).unwrap_or_default();
        let row = bits::pressable(look, format!("task-{}", record.id), format!("{}, {words}{came}", task.goal))
            .w_full()
            .h(look.row)
            .gap(space::S)
            .px(space::S)
            .hover_group()
            .child(rune::text(task.goal.clone()).font(text::BODY).color(look.text).truncate().shrink())
            .children((!is_narrow() && names_projects(s)).then(|| look::label(look, project_of(s, record))))
            .children(result.map(|words| bits::note(look, words).truncate().shrink_by(2.0).min_w(0.0)))
            .child(spacer());
        // With both, nothing of the title would be left there. The menu has it too.
        // On the phone all of them are behind the button for the menu, until the row shows what an agent would get.
        let touch = look.row >= size::TOUCH;
        let stop = (stops && !(starts && is_narrow()) && !touch).then(|| asks::stop(s, record, task));
        let start = (ready && (all || !touch)).then(|| asks::start(s, record, task));
        let start = start.or_else(|| (starts && !ready && !touch).then(|| asks::look_first(s, record, task)));
        let buttons = stop.into_iter().chain(start).chain([more::<H>(look, record, &task.goal)]);
        let buttons = buttons.map(|button| bits::quiet(look, button));
        // The states stand below each other at the end, and the buttons come before them. For a finger these are always
        // there, and stand at the end themselves.
        let state = look::mark(look, mark, words).shrink_by(0.0);
        let row = if touch { row.child(state).children(buttons) } else { row.children(buttons).child(state) };
        let row = match task.session.clone().filter(|id| s.store().session(id).is_some()) {
            Some(id) => row.on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(id.clone()), tx)),
            None => {
                let of = record.id.clone();
                row.on_press(move |s: &mut H, _: &mut Tx| task::show_all(s, &of, !all))
            }
        };
        let row = menu::opens::<H>(row, menu::Of::Task(record.id.clone()), format!("more-{}", record.id), Side::Bottom);
        let below = |name, line: El| (name, col().w_full().px(space::S).pb(space::XS).child(line));
        let note = |words: String| bits::note(look, words).wrap_anywhere();
        let mut lines: Vec<(&'static str, El)> = Vec::new();
        lines.extend(missed.map(|words| below("missed", note(words.into()).color(look.waits))));
        let reason = (words == "failed" && has_room("reason")).then(|| asks::reason(s, record, task)).flatten();
        lines.extend(reason.map(|words| {
            let words = note(words);
            below("reason", if all { words } else { words.max_lines(2) })
        }));
        // Its row may cut it off, and whoever starts it agrees to all of it.
        let long = task.goal.chars().count() > if is_narrow() { 12 } else { 50 } || task.goal.contains('\n');
        let goal = || below("goal", bits::body(look, task.goal.clone()).wrap_anywhere());
        lines.extend((all && long && has_room("goal")).then(goal));
        lines.extend(
            (all && is_narrow() && has_room("project"))
                .then(|| below("project", note(project_of(s, record).to_owned()))),
        );
        lines.extend((all && has_room("gives")).then(|| below("gives", asks::gives_line(s, task))));
        lines.extend(changed.map(|words| below("changed", note(words).color(look.waits))));
        lines.extend(leaves.map(|words| below("leaves", note(words))));
        // It takes no room, and says that the button was there.
        lines.extend(starts.then(|| ("starts", el())));
        let lines = steady::below(s, &record.id, asks::parts(task), lines);
        col().key(format!("of-{}", record.id)).w_full().child(row).children(lines)
    });
    let others = (left > 0).then(|| {
        look::button(look, "all-tasks", &format!("Show {left} more"))
            .on_press(|s: &mut H, _: &mut Tx| s.projects_mut().asks.all = true)
    });
    Some(col().w_full().key("task-list").children(rows).children(others))
}

/// Whether the window has no room for more than the title, the state and the buttons in a row of a task.
fn is_narrow() -> bool {
    const NARROW: f32 = 600.0;
    rune::memo::window_size().is_some_and(|(wide, _)| wide < NARROW)
}

/// The button for the menu of the task, for whoever has no other mouse button.
pub fn more<H: ProjectsHost>(look: &look::Look, record: &Record, goal: &str) -> El {
    let key = format!("more-{}", record.id);
    let button = look::icon_button(look, &key, &format!("More about {goal}"), &bits::DOTS);
    menu::button::<H>(button, menu::Of::Task(record.id.clone()), &key)
}

pub fn reports<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let mut newest: Vec<&Record> = Vec::new();
    work::did("records");
    // They come in the order they were made.
    for record in s.store().records.iter().filter(|record| matches!(record.content, Content::Report(_))) {
        newest.retain(|known| known.content.project() != record.content.project());
        newest.insert(0, record);
    }
    let needs = |record: &Record| matches!(&record.content, Content::Report(report) if !report.waits.is_empty());
    newest.retain(|record| needs(record) || !is_removed(s, record));
    let mut without = asks::can_report(s);
    let can = without.clone();
    without.retain(|home| !newest.iter().any(|record| asks::home_of(s, record) == Some(home)));
    if newest.is_empty() && without.is_empty() {
        return None;
    }
    let rows = newest.into_iter().filter_map(|record| {
        let Content::Report(report) = &record.content else { return None };
        let asks = asks::home_of(s, record).filter(|home| can.contains(home));
        Some(self::report(s, record, report, asks.map(|home| asks::ask_for_a_report(s, home))))
    });
    let without = without.into_iter().map(|home| {
        let name = s.store().projects.name(home);
        row()
            .key(format!("no-report-{home}"))
            .hover_group()
            .w_full()
            .min_h(look.row)
            .items_center()
            .gap(space::S)
            .px(space::S)
            .child(bits::body(look, name).truncate())
            .child(bits::note(look, "No report yet").nowrap())
            .child(spacer())
            .child(asks::ask_for_a_report(s, home))
    });
    Some(col().w_full().gap(space::S).children(rows).children(without))
}

/// A report in two or three lines: whose it is, its first sentence, and what it says needs the user. A click shows the rest.
fn report<H: ProjectsHost>(s: &H, record: &Record, report: &Report, ask: Option<El>) -> El {
    let look = s.look();
    let ((now, now_whole), (waits, waits_whole)) =
        (bits::first_sentence(&report.now), bits::first_sentence(&report.waits));
    let more = !(now_whole && waits_whole && report.next.is_empty());
    let open = more && s.projects().shelf.reports.contains(&record.id);
    let name = project_of(s, record);
    let ago = bits::ago(s.now(), record.made.at);
    let part = |name: Option<&str>, words: &str| {
        (!words.is_empty()).then(|| {
            let name = name.map(|name| bits::note(look, name).w(98.0).shrink_by(0.0));
            let words = bits::body(look, words).wrap_anywhere().grow(1.0).min_w(0.0);
            row().w_full().gap(space::S).items_baseline().children(name).child(words)
        })
    };
    let parts = if open {
        [part(Some("Now"), &report.now), part(Some("Needs you"), &report.waits), part(Some("Next"), &report.next)]
    } else {
        [part(None, &now), part(Some("Needs you"), &waits), None]
    };
    let head = row()
        .grow(1.0)
        .min_w(0.0)
        .h(look.row)
        .items_center()
        .gap(space::S)
        .px(space::S)
        .child(rune::text(name.to_owned()).font(text::NAME).color(look.text).truncate())
        .child(bits::note(look, ago.clone()).nowrap());
    let head = if more {
        let id = record.id.clone();
        // What stands below it isn't part of the button, so a screen reader reads it as text.
        bits::pressable(look, format!("fold-{id}"), format!("{name}, {ago}, the whole report"))
            .expanded(open)
            .grow(1.0)
            .min_w(0.0)
            .child(head.child(bits::glyph(look, if open { &bits::DOWN } else { &bits::RIGHT }, size::ARROW)))
            .on_press(move |s: &mut H, _: &mut Tx| {
                let reports = &mut s.projects_mut().shelf.reports;
                if !reports.remove(&id) {
                    reports.insert(id.clone());
                }
            })
    } else {
        head
    };
    let head = row().w_full().items_center().gap(space::S).pr(space::S).child(head).children(ask);
    let words = col().w_full().gap(space::XS).px(space::S).children(parts.into_iter().flatten());
    col().key(format!("report-{}", record.id)).hover_group().w_full().child(head).child(words)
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
    Some(types::naming::shown(&text).split_whitespace().take(30).collect::<Vec<_>>().join(" "))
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
    let missed = settled::missed(s, id);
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
    let label = missed.map_or(title.clone(), |missed| format!("{title}, {missed}"));
    let missed = missed.map(|words| bits::note(look, words).color(look.waits).nowrap());
    bits::pressable(look, format!("marked-{id}"), label)
        .w_full()
        .gap(space::M)
        .px(space::S)
        .py(space::XS)
        .child(words)
        .hover_group()
        .child(bits::quiet(look, button))
        .children(missed.or(aside))
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Message(on.clone()), tx))
}

/// The `button` of the row `of`, with which the row goes away. Then the next one comes under the pointer, and the second
/// of two clicks isn't meant for that.
fn goes_away<H: ProjectsHost>(button: El, key: String, of: &str, change: Change) -> El {
    let (pressed, of) = (key.clone(), of.to_owned());
    let button = button.on_press(move |s: &mut H, _: &mut Tx| {
        if settled::settled(s, &pressed) { _ = s.save(change.clone()) } else { settled::miss(s, &of, &pressed) }
    });
    settled::follow::<H>(button, key)
}

pub fn bookmarks<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let edits = finder::edits(s);
    let mut rows = Vec::new();
    work::did("records");
    for record in s.store().records.iter() {
        let Content::Bookmark(mark) = &record.content else { continue };
        let (id, revision) = (record.id.clone(), record.revision);
        let remove = look::icon_button(look, &format!("unmark-{id}"), "Remove the bookmark", &bits::CLOSE);
        let remove = goes_away::<H>(remove, format!("unmark-{id}"), &record.id, Change::Remove { id, revision });
        rows.insert(0, marked(s, &edits, &record.id, &mark.on, &mark.note, None, remove));
    }
    (!rows.is_empty()).then(|| col().w_full().children(rows))
}

/// Those that aren't done, the next one first.
pub fn reminders<H: ProjectsHost>(s: &H) -> Option<El> {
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
        let button = look::icon_button(look, &format!("done-{}", record.id), "Done", &bits::DONE);
        let done = goes_away::<H>(button, format!("done-{}", record.id), &record.id, done);
        let due = reminder.at <= s.now();
        let words = bits::when(s.now(), reminder.at);
        let at = rune::text(words).font(text::SMALL).color(if due { look.waits } else { look.muted }).nowrap();
        marked(s, &edits, &record.id, &reminder.on, &reminder.note, Some(at), done)
    });
    let rows: Vec<El> = rows.collect();
    (!rows.is_empty()).then(|| col().w_full().children(rows))
}
