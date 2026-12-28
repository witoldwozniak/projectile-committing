//! The "Projects, channels and home" part: the taskbar, the start screen, the heading with its list of threads, and how
//! the canvas and the chat share the window.

mod heading;
mod home;

use std::collections::HashSet;

use opencode_ui::focus::FocusExt as _;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::popup::{Popup, PopupHost};
use opencode_ui::scroller::{Bar, scroller};
use opencode_ui::style::{DOT, DOT_BADGE, Dot, HEADER_H, busy_glyph, status_dot};
use project_icon::{Finish, Icons, Look, Palette, Style};
use projects::ProjectsHost;
use rune::{El, Icon, KeyEvent, Side, Tx, Waker, col, el, row};
use rune_kit::SplitPane;
use rune_knobs::Knobs;
use types::{State, Update, tracker};

use crate::app::{App, Page};
use crate::view::{button, troubles};

pub use heading::{foot as thread_foot, header as heading};
pub use home::view as home;

pub const BAR: f32 = 48.0;
const TILE: f32 = 36.0;
/// OpenCode's icons have no house.
static HOME: Icon = Icon {
    name: "home",
    view: 16.0,
    body: r#"<path d="M2.5 7L8 2.5L13.5 7V13.5H9.5V9.5H6.5V13.5H2.5V7Z" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

/// How much of the window the canvas gets until the person moves the divider.
const CANVAS_SHARE: f32 = 0.66;

pub struct Part {
    state: projects::State,
    /// The menu that is open. All of OpenCode's views open theirs here.
    pub popup: Popup<App>,
    icons: Icons,
    /// The canvas's share of the room it has with the chat.
    canvas_share: f32,
    /// Whether a window too narrow for both shows the canvas instead of the chat.
    pub canvas_first: bool,
}

impl Default for Part {
    fn default() -> Part {
        let state = projects::State::default();
        let (popup, icons) = (Popup::default(), Icons::default());
        Part { state, popup, icons, canvas_share: CANVAS_SHARE, canvas_first: false }
    }
}

impl Part {
    pub fn attach(&mut self, waker: &Waker) {
        self.icons.set_waker(waker.clone());
    }
}

impl ProjectsHost for App {
    fn projects(&self) -> &projects::State {
        &self.projects.state
    }
    fn projects_mut(&mut self) -> &mut projects::State {
        &mut self.projects.state
    }
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    ::projects::hear(s, update, tx);
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::projects::hear_tracker(s, update, tx);
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ::projects::key(s, ev, tx)
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    s.projects.icons.take_found() | ::projects::poll(s, tx)
}

pub fn set_scale(s: &App, scale: f32) {
    let icons = &s.projects.icons;
    icons.set_scale(scale);
    icons.set_look(Look::style(Style::Desktop));
    icons.set_finish(Finish::Dome);
}

// What goes on

/// The folder of the project that `session` belongs to. A thread belongs where its conversation does.
pub fn home_of_session<'a>(s: &'a App, session: &str) -> Option<&'a str> {
    let folder = || s.directory_of(session).map(|directory| s.store.projects.around(directory));
    s.store.home(session).or_else(folder)
}

/// How many sessions of the project in the folder `home` run and don't wait for the person.
pub fn working(s: &App, home: &str) -> usize {
    let running: HashSet<&str> = s.store.working().collect();
    running.into_iter().filter(|id| s.state(id) == State::Works && home_of_session(s, id) == Some(home)).count()
}

/// The conversations of the project in the folder `home` with their states, and those of its threads that work or wait,
/// and with the drafts. The most pressing come first, then the latest.
pub fn going_on<'a>(s: &'a App, home: &str) -> Vec<(&'a str, State)> {
    let ours = s.store.sessions().filter(|info| info.archived.is_none() && home_of_session(s, &info.id) == Some(home));
    let states = ours.map(|info| (info, s.state(&info.id)));
    let mut found: Vec<_> = states.filter(|(info, state)| info.parent.is_none() || *state <= State::Works).collect();
    found.sort_by_key(|(info, _)| (std::cmp::Reverse(info.active()), info.id.clone()));
    let drafts = s.drafts_in(home).into_iter().map(|draft| (&*draft.session, s.state(&draft.session)));
    let mut all: Vec<_> = drafts.chain(found.into_iter().map(|(info, state)| (&*info.id, state))).collect();
    all.sort_by_key(|(_, state)| *state);
    all
}

// How the window is laid out

/// A window with less room than this shows the canvas or the chat, not both.
const BOTH: f32 = 760.0;
/// The smallest the canvas and the chat get beside each other.
const SMALLEST: (f32, f32) = (360.0, 360.0);

/// The canvas in the middle and the chat on the right, or one of them when `room` is too narrow for both. `chat` is told
/// whether it stands alone.
pub fn columns(s: &App, p: &Pal, room: f32, chat: impl Fn(bool) -> El, canvas: impl Fn() -> El) -> El {
    if room < BOTH {
        return if s.projects.canvas_first { canvas_alone(s, p, canvas()) } else { chat(true) };
    }
    SplitPane::horizontal(s.projects.canvas_share, canvas(), chat(false))
        .key("talk")
        .min_sizes(SMALLEST.0, SMALLEST.1)
        .tab_stop(true)
        .label("Resize the canvas and the chat")
        .divider_color(p.border_muted)
        .on_change(|s: &mut App, share| s.projects.canvas_share = share)
        .on_double_press(|s: &mut App| s.projects.canvas_share = CANVAS_SHARE)
        .build(&kit(p))
}

fn canvas_alone(s: &App, p: &Pal, canvas: El) -> El {
    let back = button(p, "show-chat", "Show the chat", |s: &mut App, _: &mut Tx| s.projects.canvas_first = false);
    let heading = row().w_full().h(HEADER_H).shrink().items_center().px(12.0).child(back);
    let canvas = canvas.grow(1.0).min_h(0.0);
    col().key("talk").child(heading).child(canvas).children(troubles(s, p, s.chat_trouble()))
}

/// The taskbar: the start screen and one button per project.
pub fn taskbar(s: &App, p: &Pal) -> El {
    let start = s.page == Page::Start;
    let first = tile(p, "start", "Start screen", start, rune::icon(&HOME, 20.0).color(p.icon))
        .on_press(|s: &mut App, tx: &mut Tx| s.open_start(tx));
    let open = (!start).then(|| s.home());
    let projects = s.store.projects.order().iter().map(|home| {
        let waits = s.store.requests().iter().any(|request| s.store.home_of_request(request) == Some(home));
        let name = s.store.projects.name(home);
        let label = if waits { format!("{name}, waits for you") } else { name.to_owned() };
        let dot = waits.then(|| status_dot(p, Dot::Attention, DOT_BADGE).pin(None, Some(3.0), Some(3.0), None));
        let home = home.clone();
        tile(p, &format!("project-{home}"), &label, open == Some(&*home), icon(s, p, &home, 24.0))
            .children(dot)
            .on_press(move |s: &mut App, tx: &mut Tx| s.open_project(&home, tx))
    });
    let viewport = col().grow(1.0).min_h(0.0).w_full();
    let content = col().w_full().gap(4.0).items_center().children(projects);
    col()
        .key("taskbar")
        .role("navigation")
        .label("Projects")
        .w(BAR)
        .h_full()
        .shrink()
        .py(6.0)
        .gap(6.0)
        .items_center()
        .child(first)
        .child(el().w(24.0).h(1.0).fill(p.border_muted))
        .child(scroller("projects").bar(Bar::Hidden).hidden(viewport, content))
}

fn tile(p: &Pal, key: &str, label: &str, open: bool, picture: El) -> El {
    let tile = el()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .help_side(Side::Right)
        .focusable(true)
        .size(TILE, TILE)
        .radius(8.0)
        .center()
        .focus_inset(p)
        .a11y_selected(open)
        .child(picture);
    if open { tile.fill(p.pressed) } else { tile.hover(p.hover).press(p.pressed) }
}

/// What stands before a conversation's or thread's name.
pub fn state_mark(p: &Pal, state: State) -> El {
    let slot = el().size(16.0, 16.0).center();
    match state {
        State::Waits => slot.child(status_dot(p, Dot::Attention, DOT)),
        State::Works => slot.child(busy_glyph(&kit(p), 14.0)),
        State::Unsent | State::Failed => slot.child(status_dot(p, Dot::Failed, DOT)),
        State::NewReply => slot.child(status_dot(p, Dot::Unread, DOT)),
        State::Later | State::Draft | State::Idle => slot,
    }
}

pub fn state_words(state: State) -> &'static str {
    match state {
        State::Waits => "Waits for you",
        State::Unsent => "Not sent",
        State::Works => "Working",
        State::Failed => "Stopped with an error",
        State::NewReply => "New reply",
        State::Later => "Goes on later",
        State::Draft => "Draft",
        State::Idle => "Idle",
    }
}

/// The colors project icons are drawn in.
fn palette(p: &Pal) -> Palette {
    Palette {
        dark: p.dark,
        forced: p.forced,
        avatars: p.avatars,
        fg: p.avatar_fg,
        ink: p.text,
        bg: p.bg_base,
        tile: p.layer3,
        ring: if p.forced { p.q.border_strong } else { p.ring },
    }
}

/// The icon of the project in the folder `home`: its own image, or its first letter on a color.
pub fn icon(s: &App, p: &Pal, home: &str, size: f32) -> El {
    let mut project = match s.store.projects.at(home) {
        Some(project) => project_icon::Project {
            id: &project.id,
            name: &project.name,
            directory: &project.directory,
            image: project.picture.as_deref(),
            color: project.color.as_deref().unwrap_or_default(),
        },
        None => project_icon::Project::named(s.store.projects.name(home)),
    };
    if project.color.is_empty() {
        // The taskbar shows no names, so gray letters would look alike.
        project.color = letter_color(home);
    }
    s.projects.icons.view(&palette(p), project, size)
}

/// OpenCode's icon colors, without gray.
const COLORS: [&str; 8] = ["orange", "yellow", "cyan", "green", "red", "pink", "blue", "purple"];

/// The color of a project nobody chose one for. The same folder always gets the same one.
fn letter_color(home: &str) -> &'static str {
    let sum = home
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3));
    COLORS[(sum >> 32) as usize % COLORS.len()]
}

impl PopupHost for App {
    fn popup(&self) -> &Popup<App> {
        &self.projects.popup
    }
    fn popup_mut(&mut self) -> &mut Popup<App> {
        &mut self.projects.popup
    }
    fn knobs(&self) -> &Knobs {
        &self.conversation.knobs
    }
    fn clock(&self) -> f64 {
        self.clock
    }
    fn project_badge(&self, p: &Pal, home: &str) -> Option<El> {
        Some(icon(self, p, home, 16.0))
    }
}
