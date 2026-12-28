//! What all agents did, on the home page. What belongs to one task is one entry. The newest stand on top, down to a line
//! where the user looked last, and what is older comes on request.

use std::collections::{BTreeMap, HashSet};

use host::Place;
use look::{corner, motion, size, space, text};
use rune::{Align, Color, El, TextEdit, Tx, col, el, row, spacer};
use types::Time;
use types::tracker::{Author, Content, Event, Happened, LeadsTo, Task};

use crate::bits::{self, count, matches};
use crate::{ProjectsHost, keep};

/// How many entries come at once.
const STEP: usize = 30;
/// Whoever is back within this time, in milliseconds, still finds the line where it was.
const BRIEF: Time = 5 * bits::MINUTE;

#[derive(Default)]
pub struct State {
    /// Where the line stands. `None` until the user looks.
    line: Option<Time>,
    /// The user has it on screen.
    looks: bool,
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
    fn ends(&self) -> Option<Happened> {
        let ends = |what: &Happened| {
            use Happened::{Failed, Finished, Merged, Started, Undone};
            matches!(what, Started | Finished | Failed | Merged | Undone)
        };
        self.events.iter().rev().map(|event| event.what).find(ends)
    }
}

/// Everything that happened, the newest first.
pub fn entries<H: ProjectsHost>(s: &H) -> Vec<Entry<'_>> {
    let records = &s.store().records;
    let mut all: BTreeMap<String, Entry> = BTreeMap::new();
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

/// "4 merged, 1 failed, 2 wait for you": how the tasks since `line` stand, and what waits now.
pub fn summary<H: ProjectsHost>(s: &H, entries: &[Entry], line: Time) -> String {
    let how =
        |wanted: Happened| entries.iter().filter(|entry| entry.at() > line && entry.ends() == Some(wanted)).count();
    let waits = s.store().requests().len() + s.store().used_up().len();
    let said = [
        (how(Happened::Merged), "merged"),
        (how(Happened::Finished), "finished"),
        (how(Happened::Failed), "failed"),
        (how(Happened::Undone), "taken back"),
        (how(Happened::Started), "still going"),
        (waits, if waits == 1 { "waits for you" } else { "wait for you" }),
    ];
    let said: Vec<String> = said.iter().filter(|(n, _)| *n > 0).map(|(n, words)| format!("{n} {words}")).collect();
    if said.is_empty() { "Nothing new since you looked".to_owned() } else { said.join(", ") }
}

/// Moves the line to where the user left off, when they come to look, and remembers when they go.
pub fn poll<H: ProjectsHost>(s: &mut H) -> bool {
    let looks = s.focused() && s.place() == Place::Home;
    if looks == s.projects().timeline.looks {
        return false;
    }
    let (now, before) = (s.now(), s.projects().kept().looked);
    let timeline = &mut s.projects_mut().timeline;
    timeline.looks = looks;
    let moves = looks && (timeline.line.is_none() || now - before > BRIEF);
    if moves {
        timeline.line = Some(before);
        timeline.more = (0, 0);
    }
    keep(s, |kept| kept.looked = now);
    moves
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

fn color<H: ProjectsHost>(s: &H, what: Happened) -> Color {
    let look = s.look();
    match what {
        Happened::Merged | Happened::Finished => look.done,
        Happened::Failed => look.failed,
        Happened::Asked => look.waits,
        Happened::Undone | Happened::Decided => look.link,
        Happened::Started | Happened::Wrote | Happened::Answered => look.muted,
    }
}

fn word(what: Happened) -> &'static str {
    match what {
        Happened::Started => "started",
        Happened::Finished => "finished",
        Happened::Failed => "failed",
        Happened::Merged => "merged",
        Happened::Undone => "taken back",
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
    let line = state.line.unwrap_or(s.projects().kept().looked);
    let summary = rune::text(summary(s, &all, line)).font(text::NAME).color(look.text).wrap();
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
        .child(rune::text("You left off here").font(text::SMALL).color(look.text).nowrap())
        .child(rule());
    let nothing = fitting.is_empty().then(|| bits::note(look, "Nothing fits."));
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
        .h(bits::low(look, 24.0))
        .px(space::S)
        .radius(corner::ROW)
        .child(words_el.nowrap());
    chip.fill(if on { look.accent } else { look.raised })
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
        .w(220.0)
        .h(bits::low(look, 24.0))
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
        Some(Content::Project(project)) => project.name.clone(),
        _ => "A project".to_owned(),
    }
}

fn view_entry<H: ProjectsHost>(s: &H, entry: &Entry) -> El {
    let look = s.look();
    let last = entry.last();
    let how = if entry.task.is_some() { entry.ends().unwrap_or(last.what) } else { last.what };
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
            .child(bits::glyph(look, if open { &bits::DOWN } else { &bits::RIGHT }, 12.0))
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
    let told = bits::note(look, told.join(" ")).truncate().shrink();
    let state = rune::text(word(how)).font(text::SMALL).color(color(s, how)).nowrap();
    let below = row().w_full().items_center().gap(space::S).child(state).child(person).child(told).children(steps);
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
            let what = rune::text(word(event.what)).font(text::SMALL).color(color(s, event.what)).nowrap();
            let why = event.why.as_ref().map(|why| format!(" Why: {why}")).unwrap_or_default();
            let words = rune::text(format!("{}{why}", event.text)).font(text::SMALL).color(look.text).wrap();
            leads(s, event, format!("step-{}-{at}", entry.key), &event.text)
                .w_full()
                .items_start()
                .gap(space::S)
                .px(space::S)
                .py(space::XS)
                .child(bits::note(look, bits::clock(event.at)).w(36.0).shrink_by(0.0))
                .child(row().w(64.0).shrink_by(0.0).child(what))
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
