//! What all agents did, on the home page. What belongs to one task is one entry. The newest stand on top, down to a line
//! where the user looked last, and what is older comes on request.

use std::collections::{BTreeMap, HashSet};

use host::Place;
use look::{corner, motion, size, space, text};
use rune::{Align, Color, El, TextEdit, Tx, col, el, row, spacer};
use types::Time;
use types::tracker::{Author, Content, Event, Happened, LeadsTo, Task, TaskState};

use crate::bits::{self, count, matches};
use crate::kept::Looked;
use crate::{ProjectsHost, home, keep};

/// How many entries come at once.
const STEP: usize = 30;
/// Whoever comes back within this time, in milliseconds, still finds the line where it was.
const BRIEF: Time = 5 * bits::MINUTE;
/// The same for whoever stayed on the page and did nothing, because reading takes no hands.
const READS: Time = 30 * bits::MINUTE;
/// How long the page has to stay in front after the pointer moved until the user counts as there, in seconds.
const GLANCE: f64 = 10.0;

#[derive(Default)]
pub struct State {
    /// Where the pointer was first since the page is in front.
    pointer: Option<(f32, f32)>,
    /// When it moved from there, on the window's clock. On a page that comes to the front while nobody is at the computer
    /// it never does.
    since: Option<f64>,
    /// The user was really there since then.
    there: bool,
    /// How far the page was scrolled when it was drawn last.
    scrolled: Option<f32>,
    /// The list goes back to the oldest line of the last day.
    pub earlier: bool,
    pub query: TextEdit,
    project: Option<String>,
    who: Option<Author>,
    kind: Option<Kind>,
    /// Entries that show all their events.
    unfolded: HashSet<String>,
    /// How many more than at first are shown, above the line and below it.
    more: (usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tasks,
    Merges,
    Failures,
    Decisions,
    Messages,
    Questions,
}

const KINDS: [(Kind, &str); 6] = [
    (Kind::Tasks, "Tasks"),
    (Kind::Merges, "Merges"),
    (Kind::Failures, "Failures"),
    (Kind::Decisions, "Decisions"),
    (Kind::Messages, "Messages"),
    (Kind::Questions, "Questions"),
];

impl Kind {
    fn of(what: Happened) -> Kind {
        match what {
            Happened::Started | Happened::Finished => Kind::Tasks,
            Happened::Merged | Happened::Undone => Kind::Merges,
            Happened::Failed => Kind::Failures,
            Happened::Decided => Kind::Decisions,
            Happened::Wrote => Kind::Messages,
            Happened::Asked | Happened::Answered => Kind::Questions,
        }
    }
}

impl State {
    /// Shows every entry, for a picture of all of them.
    pub fn show_all(&mut self) {
        self.more = (usize::MAX / 2, usize::MAX / 2);
    }
}

/// A task from its start to its end, or an event that belongs to none.
pub struct Entry<'a> {
    key: String,
    project: &'a str,
    task: Option<&'a Task>,
    /// In the order they happened. Never empty.
    pub events: Vec<&'a Event>,
}

impl Entry<'_> {
    fn last(&self) -> &Event {
        self.events.last().expect("an entry has an event")
    }

    fn at(&self) -> Time {
        self.last().at
    }

    /// How the task stands after all of this, when the events say so.
    fn ends(&self) -> Option<&Event> {
        let ends = |what: &Happened| {
            use Happened::{Failed, Finished, Merged, Started, Undone};
            matches!(what, Started | Finished | Failed | Merged | Undone)
        };
        self.events.iter().rev().copied().find(|event| ends(&event.what))
    }
}

/// Everything that happened, the newest first.
pub fn entries<H: ProjectsHost>(s: &H) -> Vec<Entry<'_>> {
    let records = &s.store().records;
    let mut all: BTreeMap<String, Entry> = BTreeMap::new();
    crate::work::did("records");
    for record in records.iter() {
        let Content::Event(event) = &record.content else { continue };
        let key = event.task.clone().unwrap_or_else(|| record.id.clone());
        let task = event.task.as_ref().and_then(|id| records.get(id)).and_then(|record| match &record.content {
            Content::Task(task) => Some(&**task),
            _ => None,
        });
        let entry = Entry { key: key.clone(), project: &event.project, task, events: Vec::new() };
        all.entry(key).or_insert(entry).events.push(event);
    }
    let mut all: Vec<Entry> = all.into_values().collect();
    all.iter_mut().for_each(|entry| entry.events.sort_by_key(|event| event.at));
    all.sort_by_key(|entry| std::cmp::Reverse(entry.at()));
    all
}

fn fits<H: ProjectsHost>(s: &H, entry: &Entry) -> bool {
    let filter = &s.projects().timeline;
    let query = filter.query.text.trim();
    let named = |event: &&&Event| {
        let goal = entry.task.map(|task| task.goal.as_str()).unwrap_or_default();
        let why = event.why.as_deref().unwrap_or_default();
        matches(query, &format!("{goal} {} {why} {}", event.text, who(s, &event.who)))
    };
    let fits = |event: &&&Event| {
        filter.who.as_ref().is_none_or(|who| *who == event.who)
            && filter.kind.is_none_or(|kind| kind == Kind::of(event.what))
            && named(event)
    };
    filter.project.as_ref().is_none_or(|project| project == entry.project) && entry.events.iter().any(|e| fits(&e))
}

/// "4 merged, 1 failed, 2 need you": how the tasks since `line` stand, and what waits now.
pub fn summary<H: ProjectsHost>(s: &H, entries: &[Entry], line: Time) -> String {
    let how = |wanted: &str| {
        entries.iter().filter(|entry| entry.at() > line && entry.ends().map(word) == Some(wanted)).count()
    };
    let waits = crate::waiting(s);
    // One that waits for the user is counted there.
    let needs = |entry: &&Entry| entry.task.is_some_and(|task| task.state == TaskState::NeedsUser);
    let going = entries.iter().filter(|entry| entry.at() > line && entry.ends().map(word) == Some("started"));
    let going = going.filter(|entry| !needs(entry)).count();
    let said = [
        (how("merged"), "merged"),
        (how("finished"), "finished"),
        (how("failed"), "failed"),
        (how("stopped"), "stopped"),
        (how("undone"), "undone"),
        (going, "still going"),
        (waits, if waits == 1 { "needs you" } else { "need you" }),
    ];
    let said: Vec<String> = said.iter().filter(|(n, _)| *n > 0).map(|(n, words)| format!("{n} {words}")).collect();
    if said.is_empty() { "Nothing new since you looked".to_owned() } else { said.join(", ") }
}

/// Where the line stands: where the user left off on an earlier visit.
pub fn line<H: ProjectsHost>(s: &H) -> Time {
    let looked = &s.projects().kept().timeline;
    match earliest(s) {
        Some(line) if s.projects().timeline.earlier => line,
        // Until they were really there, nobody knows that they came.
        _ if !s.projects().timeline.there && s.now() - looked.last > BRIEF => looked.last,
        _ => looked.line,
    }
}

/// The oldest line of the last day, when that is further back than the one of this visit.
fn earliest<H: ProjectsHost>(s: &H) -> Option<Time> {
    let looked = &s.projects().kept().timeline;
    let lines = looked.lines.iter().filter(|(at, line)| s.now() - **at < bits::DAY && **line > 0);
    lines.map(|(_, line)| *line).min().filter(|line| *line < looked.line)
}

/// Remembers when the user was there. The page alone doesn't count: every window opens on it. They were there when they did
/// something on it ([`touch`]), or when it stayed in front for [`GLANCE`] after the pointer
/// moved on it.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let clock = s.clock();
    if !in_front(s) {
        let timeline = &mut s.projects_mut().timeline;
        (timeline.pointer, timeline.since, timeline.there, timeline.scrolled) = (None, None, false, None);
        return std::mem::take(&mut timeline.earlier);
    }
    let timeline = &mut s.projects_mut().timeline;
    let Some(since) = timeline.since.filter(|_| !timeline.there) else { return false };
    let left = GLANCE - (clock - since);
    if left > 0.0 {
        tx.wake_after(std::time::Duration::from_secs_f64(left));
        return false;
    }
    touch(s)
}

fn in_front<H: ProjectsHost>(s: &H) -> bool {
    s.focused() && s.place() == Place::Home
}

/// The user did something on the page: a click, a key, or scrolling. Moving the pointer isn't enough. Returns whether the
/// line moved.
pub fn touch<H: ProjectsHost>(s: &mut H) -> bool {
    if !in_front(s) {
        return false;
    }
    let absent = if std::mem::replace(&mut s.projects_mut().timeline.there, true) { READS } else { BRIEF };
    let (now, last) = (s.now(), s.projects().kept().timeline.last);
    if now - last > absent {
        s.projects_mut().timeline.more = (0, 0);
        keep(s, |kept| {
            let looked = &mut kept.timeline;
            looked.lines.retain(|at, _| now - at < bits::DAY);
            looked.lines.insert(now, looked.line);
            (looked.last, looked.line) = (now, last);
        });
        return true;
    }
    // Not for each click, because it writes a file.
    if now - last > bits::MINUTE {
        keep(s, |kept| kept.timeline.last = now);
    }
    false
}

/// The pointer is at `point`. The first time only says where it rests: a page that comes to the front under it hears of it
/// too.
pub fn pointed<H: ProjectsHost>(s: &mut H, point: (f32, f32)) {
    let clock = s.clock();
    let timeline = &mut s.projects_mut().timeline;
    if *timeline.pointer.get_or_insert(point) != point {
        timeline.since.get_or_insert(clock);
    }
}

/// Lets `page`, the page that the timeline is on, say when the user does something there.
pub fn watch<H: ProjectsHost>(s: &H, page: El) -> El {
    let timeline = &s.projects().timeline;
    // Only until it is known, because each move that is heard draws the page again.
    let page = if timeline.there || timeline.since.is_some() {
        page
    } else {
        page.on_pointer_move(|s: &mut H, at| pointed(s, (at.x, at.y)))
    };
    page.on_any_press(|s: &mut H, _, at, _| {
        // It hears of every press in the window, and one on the strip leads away from here.
        if (0.0..=at.w).contains(&at.x) && (0.0..=at.h).contains(&at.y) {
            touch(s);
        }
    })
    .on_key_preview(|s: &mut H, _, _| {
        touch(s);
        false
    })
    .on_scroll_offset_state(|s: &mut H, at, _| {
        // The first one only says where the page stands.
        let before = s.projects_mut().timeline.scrolled.replace(at.offset[1]);
        if before.is_some_and(|before| before != at.offset[1]) {
            touch(s);
        }
    })
}

/// A clock that was wrong once must not hide anything: what was kept from a time that is still to come counts for nothing.
pub fn mend(looked: &mut Looked, now: Time) {
    if looked.last > now {
        looked.last = now;
        looked.line = if looked.line > now { 0 } else { looked.line };
    }
    looked.lines.retain(|at, line| *line <= now && *at <= now);
}

fn who<H: ProjectsHost>(s: &H, author: &Author) -> String {
    match author {
        Author::User => "You".to_owned(),
        Author::Program(name) => name.clone(),
        Author::Agent(id) if s.store().session(id).is_some() => s.name(id),
        Author::Agent(_) => "An agent".to_owned(),
    }
}

/// Where a click on the event leads, inside the window.
pub fn place_of<H: ProjectsHost>(s: &H, event: &Event) -> Option<Place> {
    let records = &s.store().records;
    let thread = || {
        let task = event.task.as_ref().and_then(|id| records.get(id));
        let session = match task.map(|record| &record.content) {
            Some(Content::Task(task)) => task.session.clone(),
            _ => None,
        };
        let session = session.or_else(|| match &event.who {
            Author::Agent(session) => Some(session.clone()),
            _ => None,
        });
        session.filter(|id| s.store().session(id).is_some()).map(Place::Session)
    };
    let project = || match records.get(&event.project).map(|record| &record.content) {
        Some(Content::Project(project)) => Some(Place::Project(project.directory.clone())),
        _ => None,
    };
    match &event.leads_to {
        Some(LeadsTo::Message(on)) => Some(Place::Message(on.clone())),
        Some(LeadsTo::Session(session)) => Some(Place::Session(session.clone())),
        Some(LeadsTo::Commit(_) | LeadsTo::PullRequest(_)) | None => thread().or_else(project),
    }
}

/// Opens what the event is about. A pull request opens beside the thread that made it.
fn follow<H: ProjectsHost>(s: &mut H, place: Place, address: Option<&str>, tx: &mut Tx) {
    s.go(place, tx);
    // The window says so itself when it couldn't go there.
    if let (Some(address), Place::Session(here)) = (address, s.place()) {
        s.follow(&here, address, None, false, tx);
    }
}

fn color<H: ProjectsHost>(s: &H, event: &Event) -> Color {
    let look = s.look();
    match event.what {
        Happened::Failed if event.who == Author::User => look.muted,
        Happened::Merged | Happened::Finished => look.done,
        Happened::Failed => look.failed,
        Happened::Asked => look.waits,
        Happened::Undone | Happened::Decided => look.link,
        Happened::Started | Happened::Wrote | Happened::Answered => look.muted,
    }
}

fn word(event: &Event) -> &'static str {
    match event.what {
        // No agent can say that the user did something.
        Happened::Failed if event.who == Author::User => "stopped",
        Happened::Started => "started",
        Happened::Finished => "finished",
        Happened::Failed => "failed",
        Happened::Merged => "merged",
        Happened::Undone => "undone",
        Happened::Decided => "decided",
        Happened::Wrote => "wrote",
        Happened::Asked => "asked",
        Happened::Answered => "answered",
    }
}

/// `None` while the tracker has told of nothing that happened.
pub fn view<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let all = entries(s);
    if all.is_empty() {
        return None;
    }
    let state = &s.projects().timeline;
    let (line, now) = (line(s), s.now());
    let summary = rune::text(summary(s, &all, line)).font(text::NAME).color(look.text).wrap().grow(1.0).min_w(0.0);
    let before = earliest(s).map(|before| {
        chip(s, "earlier".into(), &format!("Since {}", bits::when(now, before)), state.earlier)
            .help("Show everything since your first visit in the last 24 hours")
            .on_press(|s: &mut H, _: &mut Tx| {
                let timeline = &mut s.projects_mut().timeline;
                timeline.earlier = !timeline.earlier;
            })
    });
    let summary = row().w_full().items_center().gap(space::S).child(summary).children(before);
    let fitting: Vec<&Entry> = all.iter().filter(|entry| fits(s, entry)).collect();
    let (new, old): (Vec<&Entry>, Vec<&Entry>) = fitting.iter().partition(|entry| entry.at() > line);
    let more = |key: &str, left: usize, which: fn(&mut State) -> &mut usize| {
        (left > 0).then(|| {
            look::button(look, key, &format!("Show {} more", left.min(STEP)))
                .on_press(move |s: &mut H, _: &mut Tx| *which(&mut s.projects_mut().timeline) += STEP)
        })
    };
    let shown_new = STEP + state.more.0;
    let news = new.iter().take(shown_new).map(|entry| view_entry(s, entry));
    let more_new = more("more-new", new.len().saturating_sub(shown_new), |state| &mut state.more.0);
    // Older ones wait behind their button, but not when there is nothing else to see.
    let shown_old = if new.is_empty() { STEP + state.more.1 } else { state.more.1 };
    let olds = old.iter().take(shown_old).map(|entry| view_entry(s, entry));
    let more_old = more("more-old", old.len().saturating_sub(shown_old), |state| &mut state.more.1);
    let rule = || el().grow(1.0).h(size::LINE).fill(look.news);
    let left_off = row()
        .key("left-off")
        .w_full()
        .items_center()
        .gap(space::S)
        .py(space::XS)
        .child(rule())
        .child(rune::text("New since your last visit").font(text::SMALL).color(look.text).nowrap())
        .child(rule());
    let nothing = fitting.is_empty().then(|| bits::note(look, "Nothing found."));
    let list = col()
        .key("timeline")
        .role("list")
        .label("What happened")
        .w_full()
        .children(nothing)
        .children(news)
        .children(more_new)
        .children((line > 0 && !old.is_empty()).then_some(left_off))
        .children(olds)
        .children(more_old);
    Some(col().w_full().gap(space::M).child(summary).child(filters(s, &all)).child(list))
}

fn chip<H: ProjectsHost>(s: &H, key: String, words: &str, on: bool) -> El {
    let look = s.look();
    let words_el = rune::text(words.to_owned()).font(text::SMALL).color(if on { look.text } else { look.muted });
    let chip = bits::pressable(look, key, words)
        .a11y_selected(on)
        .h(bits::low(look, size::LOW))
        .px(space::S)
        .radius(corner::ROW)
        .child(words_el.nowrap());
    if on { look::main(look, chip) } else { chip.fill(look.raised) }
}

/// What narrows the list: the words, the projects, the kinds and who did it. A click on one that is on takes it off.
fn filters<H: ProjectsHost>(s: &H, all: &[Entry]) -> El {
    let look = s.look();
    let state = &s.projects().timeline;
    let field = rune::text_input(&state.query, text::SMALL)
        .key("timeline-query")
        .label("Search what happened")
        .placeholder("Search what happened", look.muted)
        .color(look.text)
        .caret(look.text, look.accent)
        .w(250.0)
        .h(bits::low(look, size::LOW))
        .align_y(Align::Center)
        .px(space::S)
        .radius(corner::ROW)
        .fill(look.sunken)
        .border(size::LINE, look.line)
        .on_edit(|s: &mut H| &mut s.projects_mut().timeline.query);
    let mut projects: Vec<&str> = all.iter().map(|entry| entry.project).collect();
    projects.sort_unstable();
    projects.dedup();
    let projects = projects.into_iter().map(|id| {
        let on = state.project.as_deref() == Some(id);
        let id = id.to_owned();
        chip(s, format!("of-{id}"), &project_name(s, &id), on).on_press(move |s: &mut H, _: &mut Tx| {
            s.projects_mut().timeline.project = (!on).then(|| id.clone());
        })
    });
    let kinds = KINDS.iter().map(|(kind, words)| {
        let on = state.kind == Some(*kind);
        chip(s, format!("kind-{words}"), words, on)
            .on_press(move |s: &mut H, _: &mut Tx| s.projects_mut().timeline.kind = (!on).then_some(*kind))
    });
    // An agent is picked by a click on its name in an entry, because there can be many.
    let who = state.who.as_ref().map(|author| {
        chip(s, "not-who".into(), &format!("{} ✕", who(s, author)), true)
            .on_press(|s: &mut H, _: &mut Tx| s.projects_mut().timeline.who = None)
    });
    row()
        .key("filters")
        .w_full()
        .flex_wrap()
        .gap(space::XS)
        .child(field)
        .children(projects)
        .children(kinds)
        .children(who)
}

fn project_name<H: ProjectsHost>(s: &H, id: &str) -> String {
    match s.store().records.get(id).map(|record| &record.content) {
        Some(Content::Project(project)) => home::name_of(s, project).to_owned(),
        _ => "A project".to_owned(),
    }
}

fn view_entry<H: ProjectsHost>(s: &H, entry: &Entry) -> El {
    let look = s.look();
    let last = entry.last();
    let how = entry.ends().filter(|_| entry.task.is_some()).unwrap_or(last);
    let title = entry.task.map_or(last.text.as_str(), |task| task.goal.as_str());
    let open = s.projects().timeline.unfolded.contains(&entry.key);
    let name = who(s, &last.who);
    let author = last.who.clone();
    let person = bits::pressable(look, format!("who-{}", entry.key), format!("Only {name}"))
        .help(format!("Show only what {name} did"))
        .child(rune::text(name.clone()).font(text::SMALL).color(look.tint(&name).name).nowrap())
        .on_press(move |s: &mut H, _: &mut Tx| s.projects_mut().timeline.who = Some(author.clone()));
    let key = entry.key.clone();
    let steps = (entry.events.len() > 1).then(|| {
        let words = count(entry.events.len(), "step", "steps");
        bits::pressable(look, format!("steps-{key}"), words.clone())
            .expanded(open)
            .px(space::XS)
            .gap(2.0)
            .child(bits::note(look, words))
            .child(bits::glyph(look, if open { &bits::DOWN } else { &bits::RIGHT }, size::ARROW))
            .on_press(move |s: &mut H, _: &mut Tx| {
                let unfolded = &mut s.projects_mut().timeline.unfolded;
                if !unfolded.remove(&key) {
                    unfolded.insert(key.clone());
                }
            })
    });
    let head = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .child(rune::text(title.to_owned()).font(text::NAME).color(look.text).truncate().shrink())
        .child(look::badge(look, &project_name(s, entry.project)))
        .child(spacer())
        .child(bits::note(look, bits::when(s.now(), last.at)).nowrap());
    // The task's name stands above, so the last thing that happened stands here.
    let told = entry.task.is_some().then_some(last.text.as_str());
    let why = last.why.as_ref().map(|why| format!("Why: {why}"));
    let told: Vec<String> = told.map(str::to_owned).into_iter().chain(why).collect();
    let told = bits::note(look, bits::flat(&told.join(" "))).truncate().shrink();
    let state = rune::text(word(how)).font(text::SMALL).color(color(s, how)).nowrap();
    let below = row().w_full().items_center().gap(space::S).child(state).child(person).child(told);
    // Always at the same place, whatever is told.
    let below = below.child(spacer()).children(steps);
    let mark = el().size(8.0, 8.0).radius(4.0).mt(6.0).shrink_by(0.0).fill(color(s, how));
    let words = col().grow(1.0).min_w(0.0).gap(2.0).child(head).child(below);
    let line = leads(s, last, format!("entry-{}", entry.key), title)
        .w_full()
        .items_start()
        .gap(space::M)
        .px(space::S)
        .py(space::XS)
        .child(mark)
        .child(words);
    let inside = open.then(|| {
        let steps = entry.events.iter().enumerate().map(|(at, event)| {
            let what = rune::text(word(event)).font(text::SMALL).color(color(s, event)).nowrap();
            let why = event.why.as_ref().map(|why| format!(" Why: {why}")).unwrap_or_default();
            let words = rune::text(format!("{}{why}", event.text)).font(text::SMALL).color(look.text).wrap();
            leads(s, event, format!("step-{}-{at}", entry.key), &event.text)
                .w_full()
                .items_start()
                .gap(space::S)
                .px(space::S)
                .py(space::XS)
                .child(bits::note(look, bits::clock(event.at)).w(42.0).shrink_by(0.0))
                .child(row().w(76.0).shrink_by(0.0).child(what))
                .child(words.grow(1.0).min_w(0.0))
        });
        col().w_full().pl(space::XL).children(steps)
    });
    let inside = col().w_full().clip_soft(0.0).animated_height_auto(open, motion::FOLD).children(inside);
    col().key(format!("of-task-{}", entry.key)).role("listitem").w_full().child(line).child(inside)
}

/// A row that leads to what the event is about.
fn leads<H: ProjectsHost>(s: &H, event: &Event, key: String, says: &str) -> El {
    let row = bits::pressable(s.look(), key, says);
    let address = match &event.leads_to {
        Some(LeadsTo::PullRequest(address)) => Some(address.clone()),
        _ => None,
    };
    let Some(place) = place_of(s, event) else { return row };
    row.on_press(move |s: &mut H, tx: &mut Tx| follow(s, place.clone(), address.as_deref(), tx))
}
