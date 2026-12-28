//! The strip of projects, the channels, the start screen with the timeline, the pages for usage and settings, search and
//! the command palette, and how the window is laid out. This crate belongs to the "Projects, channels and home" part of
//! docs/plan.md. `crates/app/src/parts/projects/` connects it to the window.
//!
//! What the user puts away, groups and moves is in [`kept`], which outlives the window.

mod bits;
mod channels;
mod columns;
mod doing;
mod finder;
mod home;
mod kept;
mod menu;
mod notes;
mod sample;
mod scenes;
mod settings;
mod strip;
#[cfg(test)]
mod tests;
mod timeline;
mod usage;

use host::{Host, Place, Scene};
use look::size;
use rune::{El, Key, KeyEvent, Tx, row};
use types::{Command, Update, tracker};

pub use columns::{BOTH, heading, swap, view as columns};
pub use doing::{going_on, working};
pub use finder::{Mode, open as open_finder};
pub use scenes::scenes;

use kept::Kept;

/// The width of the strip and the channels together, with the lines after them.
pub const SIDE: f32 = size::STRIP + size::CHANNELS + 2.0 * size::LINE;

/// What this part itself keeps.
#[derive(Default)]
pub struct State {
    kept: Kept,
    /// Whether `kept` was read. An unreadable one is left alone: `Err`.
    read: Option<Result<(), ()>>,
    /// Which of the pages without a session is open.
    page: Page,
    drag: Option<strip::Drag>,
    menu: Option<menu::Menu>,
    finder: Option<finder::Finder>,
    timeline: timeline::State,
    usage: usage::State,
    notes: Vec<notes::Note>,
    seen: notes::Seen,
    /// Something was heard that can be worth a note.
    stirred: bool,
    /// When the clock itself can bring news.
    look_again: types::Time,
    /// The column in the center while the line is dragged.
    share: Option<f32>,
    focused: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Home,
    Usage,
    Settings,
}

impl State {
    fn kept(&self) -> &Kept {
        &self.kept
    }
}

/// The window, as this part sees it.
pub trait ProjectsHost: Host {
    fn projects(&self) -> &State;
    fn projects_mut(&mut self) -> &mut State;

    /// Whether the window has the focus, so that the user sees what is on it.
    fn focused(&self) -> bool;

    /// The conversations of the project in the folder `home` that the harness hasn't heard of and that hold something
    /// the person wrote, the latest first.
    fn written_in(&self, home: &str) -> Vec<&str>;

    /// The folder that a session works in which was opened here, also one that the harness hasn't heard of.
    fn folder(&self, session: &str) -> Option<&str>;

    /// What `session` itself is up to.
    fn state(&self, session: &str) -> types::State;

    /// What the conversation `root` and its threads are up to together.
    fn whole_state(&self, root: &str) -> types::State;

    /// Gives the keyboard to the text box of the open session, or to what waits in its place.
    fn write_here(&mut self, tx: &mut Tx);
}

/// Changes what is kept for the next window.
fn keep<H: ProjectsHost>(s: &mut H, change: impl FnOnce(&mut Kept)) {
    let state = s.projects_mut();
    let before = state.kept.clone();
    change(&mut state.kept);
    if state.kept == before || state.read == Some(Err(())) {
        return;
    }
    let kept = serde_json::to_value(&state.kept).expect("all keys are text");
    s.keep(kept::PART, kept);
}

/// What other parts draw on the start screen, below what waits. What the tracker knows this part draws itself where a
/// place is `None`. One that has nothing has no heading either.
#[derive(Default)]
pub struct Places {
    /// The summary of all projects. The "Overview assistant" part fills it.
    pub overview: Option<El>,
    /// Tasks that run, and the button that asks for a report. The "Tasks" part fills it.
    pub tasks: Option<El>,
    /// What happened while the user was away.
    pub timeline: Option<El>,
    /// What the projects last reported, the user's bookmarks and reminders.
    pub reports: Option<El>,
    pub bookmarks: Option<El>,
    pub reminders: Option<El>,
}

impl Places {
    /// Each place that has something, with its key and its heading, from top to bottom.
    pub fn filled(self) -> Vec<(&'static str, &'static str, El)> {
        let all = [
            ("overview", "Overview", self.overview),
            ("timeline", "What happened", self.timeline),
            ("tasks", "Tasks", self.tasks),
            ("reports", "Reports", self.reports),
            ("reminders", "Reminders", self.reminders),
            ("bookmarks", "Bookmarks", self.bookmarks),
        ];
        all.into_iter().filter_map(|(key, title, content)| Some((key, title, content?))).collect()
    }
}

/// The page that is open when no session is: home, or the ones for usage and settings.
pub fn page<H: ProjectsHost>(s: &H) -> Place {
    match s.projects().page {
        Page::Home => Place::Home,
        Page::Usage => Place::Usage,
        Page::Settings => Place::Settings,
    }
}

/// Turns to the page `place`. The window calls it before it shows the start screen.
pub fn turn_to<H: ProjectsHost>(s: &mut H, place: Place) {
    s.projects_mut().page = match place {
        Place::Usage => Page::Usage,
        Place::Settings => Page::Settings,
        _ => Page::Home,
    };
    if place == Place::Settings && s.settings().look_for_updates {
        s.send(Command::Versions);
    }
    if place == Place::Usage {
        usage::ask(s);
    }
}

/// The open page.
pub fn view_page<H: ProjectsHost>(s: &H, places: Places) -> El {
    match s.projects().page {
        Page::Home => home::view(s, places),
        Page::Usage => usage::view(s),
        Page::Settings => settings::view(s),
    }
}

/// The project that is open, by its folder.
pub fn open<H: ProjectsHost>(s: &H) -> Option<String> {
    match s.place() {
        Place::Session(session) | Place::Message(tracker::MessageRef { session, .. }) => {
            doing::home_of(s, &session).map(str::to_owned)
        }
        Place::Project(home) | Place::New(home) => Some(home),
        Place::Home | Place::Request(_) | Place::Usage | Place::Settings => None,
    }
}

use open as home_open;

/// The left of the window: the strip, and beside a session the channels. Menus, the palette and the notes hang on it, and
/// lie over the whole window.
pub fn side<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let mut side = row().h_full().shrink_by(0.0).child(strip::view(s)).child(look::line_down(look));
    if open(s).is_some() {
        side = side.child(channels::view(s)).child(look::line_down(look));
    }
    let over = [menu::view(s), finder::view(s), notes::view(s)];
    over.into_iter().flatten().fold(side, |side, layer| side.portal("over-the-window", layer))
}

/// What stands under a thread. Its Coordinator tells it what to do, so there is no text box.
pub fn thread_foot<H: ProjectsHost>(s: &H, session: &str) -> El {
    let look = s.look();
    let root = s.store().root(session).to_owned();
    let stop = s.store().works(session).then(|| {
        let session = session.to_owned();
        look::button(look, "stop-thread", "Stop").on_press(move |s: &mut H, _: &mut Tx| {
            s.send(Command::Stop { session: session.clone() });
        })
    });
    let back = (root != session && s.store().session(&root).is_some()).then(|| {
        look::button(look, "to-coordinator", "Open the conversation")
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(root.clone()), tx))
    });
    let words = "This thread gets its work from the conversation that started it.";
    let bar = row()
        .key("thread-bar")
        .w_full()
        .min_h(44.0)
        .items_center()
        .gap(look::space::S)
        .px(look::space::M)
        .radius(look::corner::ROW)
        .fill(look.raised)
        .border(size::LINE, look.line)
        .child(bits::note(look, words).wrap().grow(1.0).min_w(0.0))
        .children(stop)
        .children(back);
    row().w_full().padding(look::space::S).child(bar)
}

/// Takes in what the store doesn't keep, such as the answer to a command of this part.
pub fn hear<H: ProjectsHost>(s: &mut H, update: &Update, _: &mut Tx) {
    usage::hear(s, update);
    let state = s.projects_mut();
    match update {
        Update::AllSessions => state.seen.listed = true,
        // These come with every word that an agent writes, and are no news.
        Update::Text { .. } | Update::Part { .. } | Update::Message { .. } => return,
        _ => {}
    }
    state.stirred = true;
}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: ProjectsHost>(s: &mut H, _: &tracker::Update, _: &mut Tx) {
    s.projects_mut().stirred = true;
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.projects().read.is_none() {
        changed = true;
        read(s);
    }
    let focused = s.focused();
    let state = s.projects_mut();
    // What came up in the background is looked at again when the user is back.
    state.stirred |= focused && !state.focused;
    state.focused = focused;
    changed |= timeline::poll(s);
    changed |= read_thread(s);
    changed | notes::poll(s, tx)
}

/// Reads what an earlier window kept.
fn read<H: ProjectsHost>(s: &mut H) {
    let found = s.kept(kept::PART).cloned();
    let first = found.is_none();
    let kept = found.map(serde_json::from_value::<Kept>).transpose();
    let now = s.now();
    let state = s.projects_mut();
    state.stirred = true;
    match kept {
        Ok(kept) => {
            state.kept = kept.unwrap_or_default();
            state.read = Some(Ok(()));
        }
        Err(problem) => {
            state.read = Some(Err(()));
            s.say(format!("The order of your projects can't be read, and isn't changed from now on: {problem}"));
        }
    }
    if first {
        keep(s, |kept| (kept.since, kept.looked) = (now, now));
    }
    // The harness goes on by itself unless it is told not to.
    if !s.settings().go_on {
        s.send(Command::GoOnAfterRestart(false));
    }
}

/// A thread that is on screen counts as read.
fn read_thread<H: ProjectsHost>(s: &mut H) -> bool {
    let Place::Session(open) = s.place() else { return false };
    let thread = s.store().session(&open).filter(|info| info.parent.is_some());
    let Some(idle) = thread.filter(|info| s.focused() && doing::unread(s, info)).and_then(|info| info.idle) else {
        return false;
    };
    keep(s, |kept| {
        kept.read.insert(open, idle);
    });
    true
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: ProjectsHost>(s: &mut H, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let talks = matches!(s.place(), Place::Session(_));
    if ev.is_command('k') {
        finder::open(s, Mode::Commands, tx);
    } else if ev.is_command('f') {
        finder::open(s, Mode::Search, tx);
    } else if ev.is_command(',') {
        s.go(Place::Settings, tx);
    } else if ev.is_command('\\') && talks {
        columns::swap(s);
    } else if ev.key == Key::Function(6) {
        next_area(s, ev.mods.shift, tx);
    } else if ev.mods.alt && matches!(ev.key, Key::Up | Key::Down) && talks {
        next_channel(s, ev.key == Key::Up, tx);
    } else {
        return false;
    }
    true
}

/// Gives the keyboard to the next area of the window, or with `back` to the one before.
fn next_area<H: ProjectsHost>(s: &mut H, back: bool, tx: &mut Tx) {
    let place = s.place();
    let areas: &[&str] = match &place {
        Place::Session(_) if s.projects().kept.swapped => &["strip", "channels", "display-column", "chat-column"],
        Place::Session(_) => &["strip", "channels", "chat-column", "display-column"],
        Place::Usage => &["strip", "usage"],
        Place::Settings => &["strip", "settings"],
        _ => &["strip", "home"],
    };
    let count = areas.len();
    let here = areas.iter().position(|area| tx.focus_within(area));
    let next = match here {
        Some(at) => (at + if back { count - 1 } else { 1 }) % count,
        // Without a focus the keyboard starts at the left, or at the right.
        None => {
            if back {
                count - 1
            } else {
                0
            }
        }
    };
    match (areas[next], &place) {
        ("strip", _) => {
            let open = open(s).filter(|home| {
                let shown = s.projects().kept().shown(s.store().projects.order());
                shown.iter().any(|spot| match spot {
                    kept::Spot::Project(project) => project == home,
                    kept::Spot::Folder(folder) => folder.open && folder.projects.contains(home),
                })
            });
            tx.focus(open.map_or("to-home".to_owned(), |home| format!("project-{home}")), true);
        }
        ("channels", Place::Session(open)) => tx.focus(format!("channel-{open}"), true),
        ("chat-column", _) => s.write_here(tx),
        (area, _) => tx.focus_next_in(area, true),
    }
}

/// Opens the channel below the open one, or above it.
fn next_channel<H: ProjectsHost>(s: &mut H, back: bool, tx: &mut Tx) {
    let (Some(home), Place::Session(open)) = (open(s), s.place()) else { return };
    let all = channels::in_order(s, &home);
    let at = all.iter().position(|id| *id == open);
    let next = match at {
        Some(at) if back => at.checked_sub(1),
        Some(at) => Some(at + 1),
        None => Some(0),
    };
    if let Some(next) = next.and_then(|at| all.get(at)) {
        s.go(Place::Session(next.clone()), tx);
    }
}
