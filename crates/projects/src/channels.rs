//! The channels of the open project: the main one with its Coordinator on top and the others, the Workers' threads below, and
//! the archive. Threads that are done stand behind one line ([`crate::tidy`]). At the bottom is the user, with the limit that is
//! closest to running out.

use std::collections::{BTreeMap, HashMap};

use host::Place;
use look::{Mark, corner, motion, size, space, text};
use rune::{El, Key, ScrollSpec, Side, Tx, col, el, row};
use types::tracker::TaskState;
use types::{COORDINATOR, Session, State as Doing, ThreadsNote};

use crate::bits::Scrolled;
use crate::doing::{fresh, hides, is_rest, rests, runs_tool, state, was_put_away, words, working};
use crate::kept::Settled;
use crate::menu::{self, Of};
use crate::notes::{self, Note, Undo};
use crate::rename::{self, At};
use crate::tidy::{self, Stands};
use crate::{ProjectsHost, bits, home_open, keep, usage};

const CHANNELS: &str = "channels";
const WORKERS: &str = "workers";
const AWAY: &str = "away";
/// What the names of the lines for what is done begin with.
const DONE: &str = "done-";

/// The channels of a project, by their sessions.
#[derive(Debug, Default, PartialEq)]
pub struct Channels {
    pub main: Option<String>,
    /// The threads of the main one that aren't done.
    pub workers: Vec<String>,
    /// How many of these came while the pointer was on the list. They are the last ones, and stand below what is done until it
    /// leaves, so that nothing moves under it.
    pub late: usize,
    /// The other conversations. The threads of one that aren't done follow it.
    pub others: Vec<String>,
    /// The threads that are done, by their conversation.
    pub done: BTreeMap<String, Vec<String>>,
    /// Finished ones that are out of sight.
    pub away: Vec<String>,
}

impl Channels {
    fn done(&self, root: &str) -> &[String] {
        self.done.get(root).map(Vec::as_slice).unwrap_or_default()
    }

    /// Where each of them stands, in the order of the list.
    pub fn standing(&self) -> Vec<(String, Stands)> {
        let as_all = |all: &Vec<String>, stands| all.iter().map(|id| (id.clone(), stands)).collect::<Vec<_>>();
        let listed = [&self.others, &self.workers].map(|all| as_all(all, Stands::Listed));
        let done = self.done.values().map(|all| as_all(all, Stands::Done));
        listed.into_iter().chain(done).chain([as_all(&self.away, Stands::Away)]).flatten().collect()
    }
}

pub fn channels<H: ProjectsHost>(s: &H, home: &str) -> Channels {
    let store = s.store();
    let mut found = Channels::default();
    let mut conversations = store.conversations(home);
    // The latest that was started, not the latest that was used: the list must not jump around.
    conversations.sort_by_key(|info| {
        (info.agent.as_deref() != Some(COORDINATOR), std::cmp::Reverse(info.created), info.id.clone())
    });
    // One that nothing was sent from yet is there while it is open or holds something.
    let mut unheard: Vec<String> = s.written_in(home).into_iter().map(str::to_owned).collect();
    if let Place::Session(open) = s.place()
        && store.session(&open).is_none()
        && !unheard.contains(&open)
    {
        unheard.push(open);
    }
    let replaces = |id: &String| s.draft(id).is_some_and(|draft| draft.replaces && draft.directory == home);
    let coordinator = store.coordinator(home).map(|info| info.id.clone());
    // One that is about to take its place goes first. Without any, the one that begins in the place of a deleted one, and then
    // whatever is there.
    let main = unheard
        .iter()
        .find(|id| s.leads(id) == Some(true))
        .cloned()
        .or(coordinator)
        .or_else(|| unheard.iter().find(|id| replaces(id)).cloned())
        .or_else(|| conversations.iter().find(|info| !is_archived(s, info)).map(|info| info.id.clone()))
        .or_else(|| unheard.first().cloned());
    unheard.retain(|id| main.as_ref() != Some(id));
    let stand = |info: &Session, with_channel: bool| {
        let now = match state(s, &info.id) {
            state if hides(s, info, state) || with_channel && is_rest(state) => Stands::Away,
            state if tidy::is_done(s, info, state) && !tidy::has_reply(s, info) => Stands::Done,
            _ => Stands::Listed,
        };
        tidy::stands(s, home, &info.id, now)
    };
    let mut threads = threads(s);
    for info in &conversations {
        let is_main = main.as_ref() == Some(&info.id);
        // The threads of a channel that the user archived go with it.
        let archived = !is_main && is_archived(s, info);
        let threads = threads.remove(info.id.as_str()).unwrap_or_default();
        let threads: Vec<_> = threads.into_iter().map(|thread| (thread, stand(thread, archived))).collect();
        // One that is only quiet stays as long as one of its threads does, which stands below it.
        let leads = !archived && threads.iter().any(|(_, stands)| *stands != Stands::Away);
        let own = (!is_main).then(|| (*info, if leads { Stands::Listed } else { stand(info, false) }));
        for (one, stands) in own.into_iter().chain(threads) {
            let list = match stands {
                Stands::Away => &mut found.away,
                Stands::Done => found.done.entry(info.id.clone()).or_default(),
                Stands::Listed if is_main => &mut found.workers,
                Stands::Listed => &mut found.others,
            };
            list.push(one.id.clone());
        }
    }
    let order = |id: &String, stands| tidy::order(s, home, id, stands);
    found.workers.sort_by_cached_key(|id| (order(id, Stands::Listed), rank(s, id)));
    found.late = found.workers.iter().filter(|id| order(id, Stands::Listed) == tidy::LATE).count();
    found.done.values_mut().for_each(|done| done.sort_by_cached_key(|id| order(id, Stands::Done)));
    found.main = main;
    found.others.splice(0..0, unheard);
    found
}

/// Where a thread stands among the others: what needs the user first, then what failed, what is working, and what stopped.
fn rank<H: ProjectsHost>(s: &H, thread: &str) -> usize {
    let goes_on = || s.store().session(thread).and_then(|info| tidy::goes_on(s, info));
    match state(s, thread) {
        Doing::Waits => 0,
        Doing::Unsent => 1,
        Doing::Failed => 2,
        Doing::Works => 3,
        Doing::Later => 4,
        Doing::Idle if goes_on() == Some(TaskState::NeedsUser) => 0,
        Doing::Idle if goes_on() == Some(TaskState::Working) => 3,
        Doing::NewReply | Doing::Draft | Doing::Idle => 5,
    }
}

/// Whether the user archived `info`, and it still rests.
fn is_archived<H: ProjectsHost>(s: &H, info: &Session) -> bool {
    was_put_away(s, info) && rests(s, &info.id)
}

/// The threads of every conversation, by the conversation, the newest first.
pub fn threads<H: ProjectsHost>(s: &H) -> HashMap<&str, Vec<&Session>> {
    let store = s.store();
    let mut threads: HashMap<&str, Vec<&Session>> = HashMap::new();
    for info in store.sessions() {
        let root = store.root(&info.id);
        if root != info.id {
            threads.entry(root).or_default().push(info);
        }
    }
    threads.values_mut().for_each(|all| all.sort_by_key(|info| (std::cmp::Reverse(info.created), &info.id)));
    threads
}

/// Archives `session` because the user said so. A note says it and takes it back.
pub fn archive<H: ProjectsHost>(s: &mut H, session: &str, tx: &mut Tx) {
    let title = format!("#{} is in the archive", rename::name(s, session));
    archive_all(s, &[session.to_owned()], title, "It comes back when something happens in it.", tx);
}

/// The same for all threads of the channel `root` that are done. One that failed or was stopped can still go on.
fn archive_finished<H: ProjectsHost>(s: &mut H, root: &str, tx: &mut Tx) {
    let Some(home) = home_open(s) else { return };
    // While the list is held, one that works again can stand there still.
    let finished = channels(s, &home).done.remove(root).unwrap_or_default();
    let finished: Vec<String> = finished.into_iter().filter(|id| rests(s, id)).collect();
    if finished.is_empty() {
        return;
    }
    let count = bits::count(finished.len(), "finished thread is", "finished threads are");
    let words = "Each comes back when something happens in it.";
    archive_all(s, &finished, format!("{count} in the archive"), words, tx);
}

fn archive_all<H: ProjectsHost>(s: &mut H, sessions: &[String], title: String, words: &str, tx: &mut Tx) {
    let settled = &s.projects().kept().settled;
    let before = sessions.iter().map(|id| (id.clone(), settled.get(id).copied())).collect();
    put_all(s, sessions, true, tx);
    let note = Note {
        // Another archiving has a note of its own, so that each can be taken back.
        key: format!("archived-{}", sessions.join("-")),
        title,
        words: words.into(),
        mark: Mark::Quiet,
        opens: s.place(),
        choices: Vec::new(),
    };
    notes::show_with_undo(s, note, Undo::Archived(before));
}

/// Takes an archiving back. `before`: the sessions, each with what the user had done with it.
pub fn unarchive<H: ProjectsHost>(s: &mut H, before: &[(String, Option<Settled>)]) {
    keep(s, |kept| {
        for (session, before) in before {
            match before {
                Some(before) => kept.settled.insert(session.clone(), *before),
                None => kept.settled.remove(session),
            };
        }
    });
    tidy::release(s);
}

/// Puts `session` out of sight, or brings it back.
pub fn put<H: ProjectsHost>(s: &mut H, session: &str, away: bool, tx: &mut Tx) {
    put_all(s, &[session.to_owned()], away, tx);
}

fn put_all<H: ProjectsHost>(s: &mut H, sessions: &[String], away: bool, tx: &mut Tx) {
    let known = sessions.iter().filter_map(|id| Some((id.clone(), s.store().session(id)?.active())));
    let known: Vec<_> = known.collect();
    keep(s, |kept| {
        for (session, at) in &known {
            kept.settled.insert(session.clone(), Settled { away, at: *at });
            // Whoever puts it away has seen how it ended.
            kept.read.insert(session.clone(), *at);
        }
    });
    tidy::release(s);
    // Whoever puts away what is open wants to see something else.
    let Place::Session(open) = s.place() else { return };
    let root = s.store().root(&open).to_owned();
    if away && root != open && known.iter().any(|(session, _)| *session == open) {
        s.go(Place::Session(root), tx);
    }
}

/// Whether something waits or is new in the Workers' section, which it says while it is folded.
#[cfg(test)]
pub fn folded<H: ProjectsHost>(s: &H, home: &str) -> (bool, bool) {
    says(s, &channels(s, home).workers)
}

fn says<H: ProjectsHost>(s: &H, sessions: &[String]) -> (bool, bool) {
    (sessions.iter().any(|id| state(s, id) == Doing::Waits), sessions.iter().any(|id| fresh(s, id)))
}

/// The channels and threads that are unfolded, in the order of the list.
pub fn in_order<H: ProjectsHost>(s: &H, home: &str) -> Vec<String> {
    order(s, home, false)
}

/// Everything that has a row on screen, from top to bottom, for the keyboard: also what is only there because it is open.
pub fn on_screen<H: ProjectsHost>(s: &H, home: &str) -> Vec<String> {
    order(s, home, true)
}

fn order<H: ProjectsHost>(s: &H, home: &str, all: bool) -> Vec<String> {
    let found = channels(s, home);
    let sections = [CHANNELS, WORKERS, AWAY].map(|name| rows(s, &found, name, all));
    let threads = sections.into_iter().flatten().filter_map(|row| match row {
        Row::Session(id, _) => Some(id),
        Row::Done(..) => None,
    });
    threads.collect()
}

/// Whether the section is unfolded. What was put away and what is done start folded, the others don't.
fn is_open<H: ProjectsHost>(s: &H, name: &str) -> bool {
    (name == AWAY || name.starts_with(DONE)) == s.projects().kept().turned.contains(name)
}

fn turn<H: ProjectsHost>(s: &mut H, name: &str) {
    keep(s, |kept| {
        if !kept.turned.remove(name) {
            kept.turned.insert(name.to_owned());
        }
    });
}

/// The name of the line for what is done in the channel `root`.
fn done_in(root: &str) -> String {
    format!("{DONE}{root}")
}

/// Whether a thread that stands there has a row in sight.
pub fn shows<H: ProjectsHost>(s: &H, stands: Stands, id: &str) -> bool {
    match stands {
        Stands::Listed => true,
        Stands::Done => is_open(s, &done_in(s.store().root(id))),
        Stands::Away => is_open(s, AWAY),
    }
}

/// What stands below the heading of a section.
enum Row {
    /// A channel or a thread, and where it stands.
    Session(String, Stands),
    /// How many threads of this channel are done. A click opens them in place.
    Done(String, usize),
}

/// The rows of the section `name`, from top to bottom. `all`: also one that is only there because it is open.
fn rows<H: ProjectsHost>(s: &H, found: &Channels, name: &str, all: bool) -> Vec<Row> {
    let (open, here) = (is_open(s, name), s.place());
    // The open channel stays in sight, and the name that somebody writes doesn't go away with its row.
    let stays = |id: &str| all && (here == Place::Session(id.to_owned()) || rename::is_at(s, id, At::Channels));
    let listed = |id: &String| (open || stays(id)).then(|| Row::Session(id.clone(), Stands::Listed));
    let done = |root: &str| {
        let (threads, unfolds) = (found.done(root), open && is_open(s, &done_in(root)));
        let line = (open && !threads.is_empty()).then(|| Row::Done(root.to_owned(), threads.len()));
        let threads = threads.iter().filter(move |id| unfolds || stays(id));
        line.into_iter().chain(threads.map(|id| Row::Session(id.clone(), Stands::Done))).collect::<Vec<_>>()
    };
    match name {
        CHANNELS => {
            let mut all: Vec<Row> = found.main.iter().filter_map(listed).collect();
            for (at, id) in found.others.iter().enumerate() {
                all.extend(listed(id));
                // What is done in a channel stands below its other threads.
                let root = s.store().root(id);
                if found.others.get(at + 1).is_none_or(|next| s.store().root(next) != root) {
                    all.extend(done(root));
                }
            }
            all
        }
        WORKERS => {
            let main = found.main.as_deref().map(done).unwrap_or_default();
            let (here, late) = found.workers.split_at(found.workers.len() - found.late);
            here.iter().filter_map(listed).chain(main).chain(late.iter().filter_map(listed)).collect()
        }
        _ => {
            let away = found.away.iter().filter(|id| open || stays(id));
            away.map(|id| Row::Session(id.clone(), Stands::Away)).collect()
        }
    }
}

/// A click on the channel `session` of the folded list. Until `until`, on the window's clock, a second one there renames it.
pub struct Clicked {
    session: String,
    until: f64,
    /// Where it was in the window.
    at: [f32; 2],
}

/// How far from the first click the second one of two can be. Rune allows less.
const NEAR: f32 = 8.0;

/// Lets clicks through again where the channels were, once no second one belongs to the first any more. Returns whether it did.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let clock = s.clock();
    let Some(Clicked { until, .. }) = &s.projects().clicked else { return false };
    if *until > clock {
        tx.wake_after(std::time::Duration::from_secs_f64(*until - clock));
        return false;
    }
    s.projects_mut().clicked = None;
    true
}

/// What takes the second click of two where the channels just closed. Whatever is behind it wasn't meant. The name above the
/// chat becomes the field then, because the row is gone. A click elsewhere does what it always does.
fn second_click<H: ProjectsHost>(s: &H) -> Option<El> {
    s.projects().clicked.as_ref().map(|Clicked { session, at: [x, y], .. }| {
        let there =
            el().key("second-click").pin(Some(x - NEAR), Some(y - NEAR), None, None).size(2.0 * NEAR, 2.0 * NEAR);
        let session = session.clone();
        there.label(format!("Rename #{}", rename::name(s, &session))).on_press(move |s: &mut H, tx: &mut Tx| {
            s.projects_mut().clicked = None;
            rename::begin(s, &session, At::Heading, None, tx);
        })
    })
}

/// The channels over the session, in a window without room for them beside it.
pub fn over<H: ProjectsHost>(s: &H) -> Option<El> {
    if !crate::channels_over(s) {
        return second_click(s);
    }
    let close = |s: &mut H| s.projects_mut().channels_over = None;
    let list = view(s).transition(motion::arrive()).focus_return("show-channels").modal(true, close);
    // Over the strip too, because a click there only closes this.
    let behind = row().key("channels-behind").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).pl(crate::STRIP);
    Some(behind.fill(rune::Color::BLACK.alpha(0.5)).child(list).child(look::line_down(s.look())))
}

pub fn view<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let column = col()
        .key("channels")
        .role("navigation")
        .label("Channels")
        .w(s.projects().channels_wide.0.get())
        .h_full()
        .shrink_by(0.0)
        .fill(look.side);
    let Some(home) = home_open(s) else { return column };
    let name = s.store().projects.name(&home).to_owned();
    let heading = bits::pressable(look, "project-menu", format!("{name}: menu"))
        .radius(0.0)
        .h(size::HEADING)
        .w_full()
        .shrink_by(0.0)
        .px(space::L)
        .gap(space::XS)
        .child(rune::text(name).font(text::HEADING).color(look.text).truncate())
        .child(bits::glyph(look, &bits::DOWN, size::SMALL_SIGN))
        .children(s.settings().muted.contains(&home).then(|| {
            row().grow(1.0).justify_end().child(bits::glyph(look, &bits::SILENT, size::SMALL_SIGN)).help("Muted")
        }));
    let heading = menu::button::<H>(heading, Of::Project(home.clone()), "project-menu");
    let found = channels(s, &home);
    let main = found.main.as_deref();
    let mut lines = section(s, CHANNELS, "Channels", &found);
    let note = main.and_then(|root| s.store().threads_note(root)).map(|note| match note {
        ThreadsNote::Late => "The threads didn't load. Asking again.",
        ThreadsNote::Loading => "Loading the threads",
    });
    // Such as where each one works after the server started anew.
    let loads = s.store().is_loading(&home).then_some("Loading more conversations\u{2026}");
    lines.extend(loads.map(|words| Line { el: bits::group(look, words), height: look.row, waits: None }));
    lines.extend(section(s, WORKERS, "Threads", &found));
    lines.extend(note.map(|words| Line { el: bits::group(look, words), height: look.row, waits: None }));
    lines.extend(section(s, AWAY, "Archive", &found));
    // What waits, with the middle of its row, to point to it when it is out of sight.
    let mut top = space::S;
    let mut waits: Vec<(String, f32)> = Vec::new();
    let rows = lines.into_iter().map(|line| {
        top += line.height;
        waits.extend(line.waits.map(|key| (key, top - look.row / 2.0)));
        line.el
    });
    let rows: Vec<El> = rows.collect();
    let list = col()
        .key("channel-list")
        .focus_group()
        .w_full()
        .h_full()
        .padding(space::S)
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(|s: &mut H, at, _| s.projects_mut().channels_at = Some(Scrolled::of(at)))
        .motion(motion::ASIDE)
        .children(rows);
    let list = tidy::watch::<H>(list);
    let list = bits::with_edges::<H>(look, "channels", list, s.projects().channels_at, &waits);
    column.child(heading).child(look::line_across(look)).child(list).child(user(s, &home))
}

/// A row of the list, how tall it is, and its key when something waits there.
struct Line {
    el: El,
    height: f32,
    waits: Option<String>,
}

fn line<H: ProjectsHost>(s: &H, row: &Row, main: Option<&str>) -> Line {
    let (el, waits) = match row {
        Row::Session(id, stands) => {
            let waits = (state(s, id) == Doing::Waits).then(|| format!("channel-{id}"));
            (channel(s, id, main, *stands), waits)
        }
        Row::Done(root, count) => (done(s, root, *count, main), None),
    };
    Line { el: motion::unfolds(el), height: s.look().row, waits }
}

/// The one quiet line for all threads of the channel `root` that are done.
fn done<H: ProjectsHost>(s: &H, root: &str, count: usize, main: Option<&str>) -> El {
    let (look, name) = (s.look(), done_in(root));
    let open = is_open(s, &name);
    let words = format!("{count} done");
    let says = format!("{words}, {}", if count == 1 { "thread" } else { "threads" });
    let line = bits::pressable(look, name.clone(), says)
        .expanded(open)
        .h(look.row)
        .grow(1.0)
        .min_w(0.0)
        .pl(inset(main != Some(root)))
        .pr(space::S)
        .gap(space::S)
        .child(row().w(16.0).shrink_by(0.0).justify_center().child(fold(look, open)))
        .child(rune::text(words).font(text::SMALL).color(look.muted).truncate())
        .on_press(move |s: &mut H, _: &mut Tx| turn(s, &name));
    let archive = (count > 1).then(|| {
        let root = root.to_owned();
        let key = if main == Some(&*root) { "archive-finished".to_owned() } else { format!("archive-finished-{root}") };
        // A finger can't hover.
        let touch = look.row >= size::TOUCH;
        let button = if touch { bits::small } else { bits::aside };
        button(look, &key, "Archive all finished", &bits::ARCHIVE)
            .on_press(move |s: &mut H, tx: &mut Tx| archive_finished(s, &root, tx))
    });
    row()
        .key(format!("line-{root}"))
        .hover_group()
        .w_full()
        .h(look.row)
        .shrink_by(0.0)
        .items_center()
        .child(line)
        .children(archive)
}

/// Where a row begins. What belongs to another conversation than the one on top stands below that.
fn inset(inner: bool) -> f32 {
    if inner { space::XL } else { space::S }
}

/// The arrow of something that folds.
fn fold(look: &look::Look, open: bool) -> El {
    bits::glyph(look, if open { &bits::DOWN } else { &bits::RIGHT }, size::ARROW)
}

/// A heading that folds what is below it, and the rows. Nothing at all when there are none.
fn section<H: ProjectsHost>(s: &H, name: &'static str, words: &str, found: &Channels) -> Vec<Line> {
    let main = found.main.as_deref();
    let (sessions, done) = match name {
        CHANNELS => (found.main.iter().chain(&found.others).cloned().collect(), &[][..]),
        WORKERS => (found.workers.clone(), main.map(|main| found.done(main)).unwrap_or_default()),
        _ => (found.away.clone(), &[][..]),
    };
    if sessions.is_empty() && done.is_empty() {
        return Vec::new();
    }
    let look = s.look();
    let open = is_open(s, name);
    let words = if name == AWAY { format!("{words} — {}", sessions.len()) } else { words.to_owned() };
    // What is folded still says that something in it is new, and the open channel stays in sight.
    let (waits, news) = if open { (false, false) } else { says(s, &sessions) };
    let key = format!("section-{name}");
    let label = if waits { format!("{words}, needs you") } else { words.clone() };
    let pressed = bits::pressable(look, key.clone(), label)
        .expanded(open)
        .h(look.row)
        .grow(1.0)
        .min_w(0.0)
        .px(space::S)
        .gap(space::XS)
        .child(rune::text(words).font(text::SMALL).color(if news { look.text } else { look.muted }))
        .child(fold(look, open))
        .children(waits.then(rune::spacer))
        .children(waits.then(|| look::mark(look, Mark::Waits, "needs you")))
        .on_press(move |s: &mut H, _: &mut Tx| turn(s, name));
    let rows = rows(s, found, name, true).into_iter().map(|row| line(s, &row, main));
    let new = (name == CHANNELS).then(|| {
        look::icon_button(look, "new-channel", "New channel", &bits::PLUS).on_press(|s: &mut H, tx: &mut Tx| {
            if let Some(home) = home_open(s) {
                s.projects_mut().channels_over = None;
                s.go(Place::New(home), tx);
            }
        })
    });
    let heading = row().key(format!("head-{name}")).w_full().h(look.row).mt(space::S).shrink_by(0.0).items_center();
    let heading = heading.child(pressed).children(new);
    let heading = Line { el: heading, height: look.row + space::S, waits: waits.then_some(key) };
    std::iter::once(heading).chain(rows).collect()
}

/// `main` is the conversation on top.
fn channel<H: ProjectsHost>(s: &H, id: &str, main: Option<&str>, stands: Stands) -> El {
    let look = s.look();
    let (name, doing) = (rename::name(s, id), state(s, id));
    let here = s.place() == Place::Session(id.to_owned());
    // The reply is on screen already.
    let (mark, words) = if here && doing == Doing::NewReply { (Mark::Quiet, "") } else { words(s, id) };
    let (away, info) = (stands == Stands::Away, s.store().session(id));
    let is_done = info.is_some_and(|info| tidy::is_done(s, info, doing) && !tidy::has_reply(s, info));
    let news = !here && fresh(s, id);
    let color = if here || news { look.text } else { look.muted };
    let root = s.store().family.parent(id).is_none();
    let inner = !root && main != Some(s.store().root(id));
    let says = [name.as_str(), words].join(", ");
    let key = format!("channel-{id}");
    let laid = |row: El| row.w_full().h(look.row).shrink_by(0.0).gap(space::S).pl(inset(inner)).pr(space::S);
    if let Some(field) = rename::field(s, id, At::Channels) {
        let row = laid(row().key(format!("renaming-{id}")).items_center().radius(corner::ROW).fill(look.selected));
        return row.child(sign(s, id, doing, look.text)).child(field);
    }
    let row = laid(bits::pressable(look, key.clone(), says.trim_end_matches(", ")))
        .a11y_selected(here)
        .hover_group()
        .children(news.then(|| {
            let dot = el().w(3.0).h(space::S).corners([0.0, 3.0, 3.0, 0.0]).fill(look.text);
            dot.absolute(-space::S, (look.row - space::S) / 2.0)
        }))
        .child(sign(s, id, doing, color))
        .child(
            rune::text(name.clone())
                .font(text::BODY)
                .color(color)
                .truncate()
                .help_when_truncated(name)
                .grow(1.0)
                .min_w(0.0),
        );
    // The line above says it already for all of them.
    let words = if stands == Stands::Done && is_done { "" } else { words };
    let mark = if words.is_empty() { Mark::Quiet } else { mark };
    let ends = look::mark(look, mark, words);
    let ends = match doing {
        Doing::Waits => ends.key(format!("waits-{id}")).sequence(motion::waits()),
        _ => ends,
    };
    // A finished thread has a button in the word's place while the pointer is on its row. The open one has it beside the
    // word all the time, because a finger can't hover.
    let row = if rests(s, id) && info.is_some() && (away || !root) {
        let (says, glyph) = if away { ("Restore", &bits::RESTORE) } else { ("Archive", &bits::ARCHIVE) };
        let session = id.to_owned();
        let key = format!("put-{id}");
        let button = if here { bits::small(look, &key, says, glyph) } else { bits::aside(look, &key, says, glyph) };
        let button = button.focus_group_item(false).on_press(move |s: &mut H, tx: &mut Tx| {
            if away { put(s, &session, false, tx) } else { archive(s, &session, tx) }
        });
        if here {
            row.child(ends).child(button)
        } else {
            let ends = ends.group_opacity(1.0, 0.0);
            row.child(el().h_full().items_center().child(ends).child(row_end(button)).min_w(size::LOW))
        }
    } else {
        row.child(ends)
    };
    let row = if here { row.fill(look.selected).landmark_entry() } else { row };
    let (session, renamed, from) = (id.to_owned(), id.to_owned(), key.clone());
    let row = row.on_key(move |s: &mut H, pressed, tx: &mut Tx| {
        let begins = pressed.key == Key::Function(2);
        if begins {
            rename::begin(s, &renamed, At::Channels, Some(from.clone()), tx);
        }
        begins
    });
    menu::opens::<H>(row, Of::Channel(id.to_owned()), key, Side::Bottom).on_press(move |s: &mut H, tx: &mut Tx| {
        // The first click of two has opened it, and gave the keyboard to its text box, which would get it again.
        if tx.press_clicks() == 2 {
            return rename::begin(s, &session, At::Channels, None, tx);
        }
        // Also when it is the open one: whoever chose it wants to see it.
        if let Some(point) = tx.press_point().filter(|_| crate::channels_over(s)) {
            let until = s.clock() + tx.double_click_interval();
            let at = [point.window_x, point.window_y];
            s.projects_mut().clicked = Some(Clicked { session: session.clone(), until, at });
        }
        s.projects_mut().channels_over = None;
        s.go(Place::Session(session.clone()), tx);
    })
}

fn row_end(button: El) -> El {
    row().pin(None, Some(0.0), Some(0.0), Some(0.0)).items_center().child(button)
}

/// What stands before a channel's name. It moves while the agent works: dots while a tool runs, a breath while it thinks.
/// The movement says so, and no color.
fn sign<H: ProjectsHost>(s: &H, id: &str, doing: Doing, color: rune::Color) -> El {
    let look = s.look();
    let place = row().size(16.0, 22.0).shrink_by(0.0).center().gap(2.0);
    if doing == Doing::Works && runs_tool(s, id) {
        let dots =
            (0..3).map(|at| el().size(3.0, 3.0).radius(1.5).fill(look.state(Mark::Works)).looping(motion::runs(at)));
        return place.children(dots);
    }
    let hash = rune::text("#").font(text::BODY);
    if doing == Doing::Works {
        place.child(hash.color(look.state(Mark::Works)).looping(motion::THINKS))
    } else {
        place.child(hash.color(color))
    }
}

/// The user: how many agents work, the sounds, and the limit that is closest to running out.
fn user<H: ProjectsHost>(s: &H, home: &str) -> El {
    let look = s.look();
    let working = working(s, home);
    let words = match working {
        0 => "No agent is working".to_owned(),
        1 => "1 agent working".to_owned(),
        n => format!("{n} agents working"),
    };
    let who = col()
        .grow(1.0)
        .min_w(0.0)
        .child(rune::text("You").font(text::NAME).color(look.text))
        .child(bits::note(look, words).truncate());
    let on = s.settings().sounds;
    let (says, glyph) = if on { ("Turn the sounds off", &bits::SOUND) } else { ("Turn the sounds on", &bits::SILENT) };
    let sounds = look::icon_button(look, "sounds", says, glyph).on_press(|s: &mut H, _: &mut Tx| {
        let mut settings = s.settings().clone();
        settings.sounds = !settings.sounds;
        s.change_settings(settings);
    });
    let you = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .child(look::picture(look, "You", size::PICTURE))
        .child(who)
        .child(sounds);
    let panel = col()
        .key("user")
        .w_full()
        .padding(space::S)
        .gap(space::S)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(you)
        .children(usage::closest(s));
    row().w_full().shrink_by(0.0).padding(space::S).child(panel)
}
