//! The strip of projects, the channels, the start screen, and how the window is laid out. This crate belongs to the
//! "Projects, channels and home" part of docs/plan.md. What the window shows today is in `crates/app/src/parts/projects/`,
//! drawn with OpenCode's widgets. What is here is the shape that the new one gets, and the places on the start screen
//! that other parts fill ([`Places`]).

use host::{Host, Place, Scene};
use look::{Mark, corner, size, space, text};
use rune::{El, KeyEvent, Tx, col, el, row, spacer};
use types::{State as Doing, Update, tracker};

mod scenes;

pub use scenes::scenes;

/// What this part itself keeps: groups of projects, what was put away, which column has the keyboard.
#[derive(Default)]
pub struct State {}

/// The window, as this part sees it.
pub trait ProjectsHost: Host {
    fn projects(&self) -> &State;
    fn projects_mut(&mut self) -> &mut State;
}

/// What other parts draw on the start screen, below what waits. One that is `None` has no heading either.
#[derive(Default)]
pub struct Places {
    /// The summary of all projects. The "Overview assistant" part fills it.
    pub overview: Option<El>,
    /// Tasks that run, and the button that asks for a report. The "Tasks" part fills it.
    pub tasks: Option<El>,
    /// What happened while the user was away. This part fills it, and those below.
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
            ("tasks", "Tasks", self.tasks),
            ("timeline", "What happened", self.timeline),
            ("reports", "Reports", self.reports),
            ("bookmarks", "Bookmarks", self.bookmarks),
            ("reminders", "Reminders", self.reminders),
        ];
        all.into_iter().filter_map(|(key, title, content)| Some((key, title, content?))).collect()
    }
}

/// What stands in the columns beside the projects and channels.
pub struct Columns {
    pub chat: El,
    pub display: El,
}

/// The whole window: the strip, the channels, and beside them the start screen or `columns`.
pub fn window<H: ProjectsHost>(s: &H, columns: Columns, places: Places) -> El {
    let look = s.look();
    let beside = match s.place() {
        // The pages for usage, settings and setups aren't there yet.
        Place::Home | Place::Usage | Place::Settings | Place::Setup(_) => home(s, places).grow(1.0).min_w(0.0),
        _ => row()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .child(channels(s))
            .child(look::line_down(look))
            .child(columns.chat.grow(1.2).min_w(0.0).h_full())
            .child(look::line_down(look))
            .child(columns.display.grow(1.0).min_w(0.0).h_full()),
    };
    row().w_full().h_full().fill(look.chat).child(strip(s)).child(look::line_down(look)).child(beside)
}

/// The project that is open, by its folder.
pub fn open<H: ProjectsHost>(s: &H) -> Option<String> {
    match s.place() {
        Place::Session(session) => s.store().home(&session).map(str::to_owned),
        Place::Project(home) | Place::New(home) => Some(home),
        Place::Message(message) => s.store().home(&message.session).map(str::to_owned),
        Place::Home | Place::Request(_) | Place::Usage | Place::Settings | Place::Setup(_) => None,
    }
}

/// The strip of projects.
pub fn strip<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let open = open(s);
    let icons = s.store().projects.order().iter().map(|home| {
        let folder = home.clone();
        let here = open.as_ref() == Some(home);
        row()
            .key(format!("project-{home}"))
            .role("button")
            .label(s.store().projects.name(home).to_owned())
            .focusable(true)
            .a11y_selected(here)
            .w_full()
            .items_center()
            .child(el().w(3.0).h(if here { size::PROJECT } else { 0.0 }).fill(look.text))
            .child(spacer())
            .child(look::project(look, s.store().projects.name(home), size::PROJECT))
            .child(spacer())
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Project(folder.clone()), tx))
    });
    let start = look::button(look, "home", "⌂").on_press(|s: &mut H, tx: &mut Tx| s.go(Place::Home, tx));
    col()
        .key("strip")
        .role("navigation")
        .label("Projects")
        .w(size::STRIP)
        .h_full()
        .shrink_by(0.0)
        .items_center()
        .gap(space::S)
        .py(space::S)
        .fill(look.side)
        .child(start)
        .children(icons)
}

/// The channels of the open project: a conversation with its Coordinator, and one for each Worker's thread.
pub fn channels<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let Some(home) = open(s) else { return col().w(size::CHANNELS).h_full().fill(look.side) };
    let store = s.store();
    let conversations = store.conversations(&home);
    let all = conversations.into_iter().flat_map(|root| std::iter::once(root).chain(store.threads(&root.id)));
    let here = s.place();
    let rows = all.map(|session| {
        let id = session.id.clone();
        let (mark, words) = doing(store.state(&session.id, s.draft(&session.id).as_ref()));
        let row = row()
            .key(format!("channel-{id}"))
            .role("button")
            .label(format!("{}, {words}", s.name(&id)))
            .focusable(true)
            .w_full()
            .h(size::ROW)
            .items_center()
            .gap(space::S)
            .px(space::S)
            .radius(corner::ROW)
            .hover(look.selected)
            .child(rune::text("#").font(text::BODY).color(look.muted))
            .child(rune::text(s.name(&id)).font(text::BODY).color(look.text).truncate().grow(1.0).min_w(0.0))
            .child(look::mark(look, mark, words));
        let row = if here == Place::Session(id.clone()) { row.fill(look.selected) } else { row };
        row.on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(id.clone()), tx))
    });
    let heading = row()
        .h(size::HEADING)
        .w_full()
        .shrink_by(0.0)
        .items_center()
        .px(space::L)
        .child(rune::text(store.projects.name(&home).to_owned()).font(text::HEADING).color(look.text).truncate());
    col()
        .key("channels")
        .role("navigation")
        .label("Channels")
        .w(size::CHANNELS)
        .h_full()
        .shrink_by(0.0)
        .fill(look.side)
        .child(heading)
        .child(look::line_across(look))
        .child(col().w_full().padding(space::S).children(rows))
}

fn doing(state: Doing) -> (Mark, &'static str) {
    match state {
        Doing::Waits => (Mark::Waits, "waits for you"),
        Doing::Unsent => (Mark::Failed, "not sent"),
        Doing::Works => (Mark::Works, "works"),
        Doing::Failed => (Mark::Failed, "failed"),
        Doing::NewReply => (Mark::Done, "done"),
        Doing::Later => (Mark::Quiet, "goes on later"),
        Doing::Draft => (Mark::Quiet, "draft"),
        Doing::Idle => (Mark::Quiet, ""),
    }
}

/// The start screen: what waits, and the places that other parts fill.
pub fn home<H: ProjectsHost>(s: &H, places: Places) -> El {
    let look = s.look();
    let section = |key: &str, title: &str, content: El| {
        let title = rune::text(title.to_owned()).role("heading").font(text::TITLE).color(look.text);
        col().key(key.to_owned()).w_full().gap(space::S).child(title).child(content)
    };
    let waits = s.store().requests().iter().map(|request| {
        let id = request.id.clone();
        row()
            .key(format!("waits-{id}"))
            .role("button")
            .label(request.words())
            .focusable(true)
            .w_full()
            .padding(space::M)
            .radius(corner::ROW)
            .fill(look.raised)
            .hover(look.selected)
            .child(rune::text(request.words()).font(text::BODY).color(look.text).wrap_anywhere())
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Request(id.clone()), tx))
    });
    let waits = section("waits", "Waits for you", col().w_full().gap(space::XS).children(waits));
    let others = places.filled().into_iter().map(|(key, title, content)| section(key, title, content));
    col().key("home").role("main").w_full().h_full().padding(space::XL).gap(space::XL).child(waits).children(others)
}

/// Takes in what the store doesn't keep, such as the answer to a command of this part.
pub fn hear<H: ProjectsHost>(_: &mut H, _: &Update, _: &mut Tx) {}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: ProjectsHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ProjectsHost>(_: &mut H, _: &mut Tx) -> bool {
    false
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: ProjectsHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
