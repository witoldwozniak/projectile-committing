//! The strip of projects, the channels, the start screen with the timeline, the pages for usage and settings, search and
//! the command palette, and how the window is laid out. This crate belongs to the "Projects, channels and home" part of
//! docs/plan.md. `crates/app/src/parts/projects/` connects it to the window.
//!
//! What the user puts away, groups and moves is in [`kept`], which outlives the window.

mod asks;
mod background;
mod bits;
mod channels;
mod columns;
mod doing;
mod finder;
mod first;
mod general;
mod head;
mod home;
mod icons;
pub mod kept;
mod list;
mod menu;
mod moves;
mod next;
mod notes;
mod paths;
mod rename;
mod sample;
mod scenes;
mod settings;
mod settled;
mod steady;
mod strip;
mod task;
#[cfg(test)]
mod tests;
mod tidy;
mod timeline;
mod travel;
mod usage;
mod waits;
mod whence;
mod work;

use host::keys::{self, Shortcut};
use host::{Host, Place, Scene};
use look::{Ringed as _, motion, size};
use rune::{Cursor, El, Key, KeyEvent, Phase, Tx, col, el, row};
use types::{Command, Update, tracker};

pub use asks::{
    REPORT, Wanted, need_catalogs, ours as is_ours, removed as record_removed, sent as report_asked, stops_again,
    wanted as wanted_reports, without_record,
};
pub use channels::view as channels;
pub use columns::{BOTH, COLUMNS, alone, heading, is_in_display, one, swap, typing_in_display, view as columns};
pub use doing::{going_on, working};
pub use finder::{Mode, Offered, open as open_finder};
pub use general::{may_begin, may_begin_afresh, starts_as};
pub use head::{stops as head_stops, view as head};
pub use icons::{
    all_chosen as chosen_pictures, chose as chose_picture, found as found_icon, icon, show_chosen as show_picture,
};
pub use kept::PART;
pub use list::{add as add_project, undo as bring_back};
pub use moves::{Goes, Move, Part, Plan, Step, finish as finish_move, folder_note, looks_at};
pub use notes::{
    Choice, Chosen, Note, ask_on_home, asks as asks_in_a_note, choose, chosen as chosen_in_notes, not_passed_on,
    questions, questions_gone, show as show_note, take_back as take_back_note,
};
pub use scenes::scenes;
pub use settings::More as MoreSettings;
pub use settings::{delivered as delivered_versions, delivers, rest, rests};
pub use strip::view as strip;

use kept::Kept;

/// The width of the strip and of the channels, each with the line after it.
const STRIP: f32 = size::STRIP + size::LINE;
/// The least and the most that the list of the channels gets, and how far an arrow key moves its edge.
const CHANNELS: [f32; 2] = [200.0, 400.0];
const STEP: f32 = 10.0;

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
    rename: rename::State,
    finder: Option<finder::Finder>,
    paths: paths::Paths,
    /// The system's window for a folder is open.
    picks: bool,
    /// Where the user started Git, until the answer comes.
    gits: std::collections::HashMap<types::agents::Ticket, String>,
    timeline: timeline::State,
    usage: usage::State,
    versions: settings::Versions,
    settings: settings::Page,
    travel: travel::Travel,
    notes: notes::Notes,
    asks: asks::Asks,
    background: background::Shown,
    settled: settled::Settled,
    tidy: tidy::Tidy,
    steady: steady::Steady,
    tasks: task::Tasks,
    next: next::Next,
    missing: whence::Missing,
    /// Where a letter goes whose field was closed just then.
    nowhere: rune::TextEdit,
    pictures: icons::Pictures,
    /// The column in the center while the line is dragged.
    share: Option<f32>,
    /// How wide the user drags the list of the channels right now, and how wide it is.
    channels: Option<f32>,
    channels_wide: Wide,
    /// Less motion is asked for, by the system or by the setting. The window says so with each frame.
    still: std::cell::Cell<bool>,
    /// The channels don't stand beside a session: the window has no room for them, or the user hid them. It says how wide it is
    /// with each frame.
    narrow: std::cell::Cell<bool>,
    /// The user hid them, also where there is room.
    hidden: bool,
    /// In such a window, the channels lie over this session.
    channels_over: Option<Place>,
    /// The click on a channel that closed them.
    clicked: Option<channels::Clicked>,
    /// Until when chat and display are covered, on the window's clock.
    covered: Option<f64>,
    /// How far the strip and the channels are scrolled.
    strip_at: Option<bits::Scrolled>,
    channels_at: Option<bits::Scrolled>,
    /// How folders are, in a scene.
    folders: std::collections::HashMap<String, OnDisk>,
    /// The folders of projects with rules of their own for agents, in a scene.
    rules: Vec<String>,
    /// Something has the place of the text box, in a scene.
    no_text_box: bool,
    /// The user of a test is somewhere else.
    #[cfg(test)]
    away: bool,
    /// In a test, the lists of projects and conversations aren't here yet.
    #[cfg(test)]
    unlisted: bool,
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

    /// Whether less motion is asked for. The window says it with each frame, because only that knows.
    pub fn less_motion(&self, less: bool) {
        self.still.set(less);
    }

    /// `waker` is called when something is ready that was read beside the window.
    pub fn attach(&mut self, waker: rune::Waker) {
        self.pictures.attach(waker.clone());
        self.paths.attach(waker);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnDisk {
    /// Nobody looked yet, or nobody can: it may be on another computer.
    #[default]
    Unknown,
    There {
        git: bool,
    },
    Gone,
}

/// How wide the list of the channels is. The window says with each frame how much room there is.
struct Wide(std::cell::Cell<f32>);

impl Default for Wide {
    fn default() -> Wide {
        Wide(std::cell::Cell::new(size::CHANNELS))
    }
}

/// The window, as this part sees it.
pub trait ProjectsHost: Host {
    fn projects(&self) -> &State;
    fn projects_mut(&mut self) -> &mut State;

    /// Does what this key of the display does. The palette offers it too.
    fn press(&mut self, _key: Shortcut, _tx: &mut Tx) {}

    /// Whether the window has the focus, so that the user sees what is on it.
    fn focused(&self) -> bool;

    /// The sessions whose chats are on screen.
    fn on_screen(&self) -> Vec<String> {
        match self.place() {
            Place::Session(session) => vec![session],
            _ => Vec::new(),
        }
    }

    /// The sessions whose chats are open, also while something else is in front of them. Their threads stay out of the archive.
    fn open_chats(&self) -> Vec<String> {
        self.on_screen()
    }

    /// Whether the harness has said which projects and conversations there are.
    fn listed(&self) -> bool;

    /// Whether Home leads a new user to the first message. That takes a folder to pick and a terminal for the provider.
    fn begins_here(&self) -> bool {
        true
    }

    /// Whether the harness runs on the computer of the window, so that a folder that is picked here is there too.
    fn same_folders(&self) -> bool;

    /// Shows a duel, to choose in it or to help an attempt. The "Duel" part does it.
    fn open_duel(&mut self, duel: &str, tx: &mut Tx);

    /// Whether `session` is the main channel of its project, or will be once it begins: only the Coordinator answers there, and
    /// it can't be archived. `None`: nobody knows that the harness has a Coordinator. The "Text box" part says it.
    fn leads(&self, session: &str) -> Option<bool>;

    /// The conversations of the project in the folder `home` that the harness hasn't heard of and that hold something
    /// the person wrote, the latest first.
    fn written_in(&self, home: &str) -> Vec<&str>;

    /// The folder that a session works in which was opened here, also one that the harness hasn't heard of.
    fn folder(&self, session: &str) -> Option<&str>;

    /// What `session` itself is up to.
    fn state(&self, session: &str) -> types::State;

    /// What the conversation `root` and its threads are up to together.
    fn whole_state(&self, root: &str) -> types::State;

    /// Reads again what this part kept ([`kept::PART`]), with what another window kept since. `None`: there is nothing.
    fn again(&mut self) -> Option<serde_json::Value>;

    /// Lists the projects anew, after what the user decided about them changed: [`decided`] has it now.
    fn arrange(&mut self);

    /// Gives the project in the folder `home` the picture in `file`, or its own again. The window keeps a copy of it, and
    /// says so when it can't.
    fn take_picture(&mut self, home: &str, file: Option<&std::path::Path>);

    /// How the folder of a project or a conversation is, as far as it was looked at.
    fn folder_is(&self, _folder: &str) -> OnDisk {
        OnDisk::Unknown
    }

    /// The folders of the projects that have rules of their own for what agents may do.
    fn has_permissions(&self) -> Vec<String> {
        Vec::new()
    }

    /// Has what agents may do in a project hold in its new folder too, before any of them works there. `Ok(false)`: that is
    /// being saved, and [`finish_move`] is called afterwards. An error says why nothing may move.
    fn permissions_move(&mut self, _plan: &Plan) -> Result<bool, String> {
        Ok(true)
    }

    /// The project in the folder `old` is in `new` from now on: its record and its picture go with it, unless it `joins`
    /// another project there.
    fn folder_moved(&mut self, old: &str, new: &str, joins: bool);

    /// What the text box offers after a `/` in `session` right now, for the palette.
    fn commands(&self, session: &str) -> Vec<Offered>;

    /// Carries out the one with this [`Offered::id`], or puts it into the text box when more has to be written behind it.
    /// Since it was offered, the session may be gone, or something may have taken the text box's place.
    fn run_command(&mut self, session: &str, id: &str, tx: &mut Tx);

    /// Has the words of the search `query` marked in the message that opens next.
    fn marks(&mut self, query: &str);

    /// Whether the user has the work of the agents shown in the chat of `session`, beside the messages.
    fn shows_work(&self, session: &str) -> bool;

    fn show_work(&mut self, session: &str, shows: bool);

    /// Whether projects are summed up without a click. `None`: this window has no overview, so nothing is set there.
    fn sums_up(&self) -> Option<bool> {
        None
    }

    /// Changes that. It is kept with the overview and isn't a field of [`types::Settings`].
    fn sum_up(&mut self, _on: bool) {}

    /// Sections of other parts for the settings page.
    fn more_settings(&self) -> Vec<settings::More> {
        Vec::new()
    }

    /// What stands on top of "Versions" on the settings page, about the app itself.
    fn own_version(&self) -> Vec<El> {
        Vec::new()
    }

    /// What is on the page `place` that the settings lead to, in words, so that the search finds it there.
    fn stands_on(&self, _: &Place) -> String {
        String::new()
    }
}

/// How much waits for the user: as many as Home lists.
pub fn waiting<H: ProjectsHost>(s: &H) -> usize {
    waits::all(s).len()
}

/// Whether more may wait that nobody told of, so that the number is a least.
pub fn waiting_unsure<H: ProjectsHost>(s: &H) -> bool {
    waits::unsure(s)
}

/// Both in words, such as "2 or more need you". `None`: nothing waits, and that is sure.
pub fn waiting_words<H: ProjectsHost>(s: &H) -> Option<String> {
    match (waiting(s), waiting_unsure(s)) {
        (0, false) => None,
        (0, true) => Some("something may need you".to_owned()),
        (1, false) => Some("1 needs you".to_owned()),
        (n, false) => Some(format!("{n} need you")),
        (n, true) => Some(format!("{n} or more need you")),
    }
}

/// The conversation that stands on top of the channels of the project in the folder `home`, and the others below it.
pub fn conversations<H: ProjectsHost>(s: &H, home: &str) -> (Option<String>, Vec<String>) {
    let found = channels::channels(s, home);
    (found.main, found.others)
}

/// What the user decided about the list of projects, for [`types::Projects::decide`].
pub fn decided<H: ProjectsHost>(s: &H) -> types::Decided {
    s.projects().kept().decided()
}

/// Changes what is kept for the next window.
fn keep<H: ProjectsHost>(s: &mut H, change: impl FnOnce(&mut Kept)) {
    let before = decided(s);
    write(s, change);
    if decided(s) != before {
        s.arrange();
    }
}

fn write<H: ProjectsHost>(s: &mut H, change: impl FnOnce(&mut Kept)) {
    if s.projects().read == Some(Err(())) {
        return change(&mut s.projects_mut().kept);
    }
    // What another window kept since comes first, so that the change is made to that and not to something old.
    let file = s.again();
    if let Some(fresh) = file.clone().and_then(|fresh| serde_json::from_value(fresh).ok()) {
        s.projects_mut().kept = fresh;
    }
    let state = s.projects_mut();
    let before = state.kept.clone();
    change(&mut state.kept);
    if state.kept == before {
        return;
    }
    let value = |kept: &Kept| serde_json::to_value(kept).expect("all keys are text");
    let mut kept = value(&state.kept);
    if let Some(file) = &file {
        kept::with_unknown(file, &value(&before), &mut kept);
    }
    s.keep(kept::PART, kept);
}

/// Takes in what was kept elsewhere since, such as the colors that the computer gave.
pub fn refresh<H: ProjectsHost>(s: &mut H) {
    keep(s, |_| {});
}

/// Whether a model provider is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    /// The harness hasn't said it yet.
    #[default]
    Unknown,
    Missing,
    Connected,
}

/// What other parts draw on the start screen, below what waits. What is going on stands above the projects, and what
/// was below them. What the tracker knows this part draws itself where a place is `None`. One that has nothing has no
/// heading either.
#[derive(Default)]
pub struct Places {
    /// A newer version of the app. It stands above everything, without a heading, and mostly there is none.
    pub update: Option<El>,
    /// Whether an AI provider is connected. It is the first of the first steps, and has no heading of its own.
    pub provider: Provider,
    /// The summary of all projects. The "Overview assistant" part fills it.
    pub overview: Option<El>,
    /// The button beside its heading.
    pub overview_action: Option<El>,
    /// Tasks that run, and the button that asks for a report. The "Tasks" part fills it.
    pub tasks: Option<El>,
    /// What happened while the user was away.
    pub timeline: Option<El>,
    /// What the projects last reported, the user's bookmarks and reminders.
    pub reports: Option<El>,
    /// Duels that run or wait for the choice, and which model wins how often.
    pub duels: Option<El>,
    pub bookmarks: Option<El>,
    pub reminders: Option<El>,
}

impl Places {
    /// Each place that has something, with its key and its heading, from top to bottom.
    pub fn filled(self) -> Vec<(&'static str, &'static str, El)> {
        let all = [
            ("overview", "Overview", self.overview),
            ("duels", "Duels", self.duels),
            ("tasks", "Tasks", self.tasks),
            ("reports", "Reports", self.reports),
            ("timeline", "What happened since you left", self.timeline),
            ("reminders", "Reminders", self.reminders),
            ("bookmarks", "Bookmarks", self.bookmarks),
        ];
        all.into_iter().filter_map(|(key, title, content)| Some((key, title, content?))).collect()
    }
}

/// The window shows something else now: see [`comes`]. It has to call this each time, once [`Host::place`] says where.
pub use travel::went;

/// Lets `page` come into sight from the side where its button lies on the strip. A conversation has [`messages_come`].
pub fn comes<H: ProjectsHost>(s: &H, page: El) -> El {
    motion::comes(page, travel::now(s).and_then(|travel| travel.from))
}

/// The same for the messages of a conversation. Only they glide: around them stands what the user aims at right away, such as
/// the text box, the buttons and the list of the channels, and nothing of that moves under the pointer.
pub fn messages_come<H: ProjectsHost>(s: &H, messages: El) -> El {
    match travel::now(s) {
        Some(travel) => motion::comes(messages, travel.from),
        None => messages,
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
    let leaves = s.projects().page == Page::Settings && place != Place::Settings;
    if leaves {
        settings::leave(s);
    }
    s.projects_mut().page = match place {
        Place::Usage => Page::Usage,
        Place::Settings => Page::Settings,
        _ => Page::Home,
    };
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
        Place::Project(home) | Place::New(home) | Place::Afresh(home) => Some(home),
        Place::Home
        | Place::Request(_)
        | Place::Usage
        | Place::Settings
        | Place::Setup(_)
        | Place::SetUp
        | Place::Accounts(_) => None,
    }
}

use open as home_open;

/// What a window that is `width` wide has beside [`side`]. Without room there for the chat and the display, the channels
/// fold, and a button in the heading lays them over the session. While a name is written in them they stay as they are.
pub fn beside<H: ProjectsHost>(s: &H, width: f32) -> f32 {
    let state = s.projects();
    let wish = state.channels.or(state.kept().channels).unwrap_or(size::CHANNELS).clamp(CHANNELS[0], CHANNELS[1]);
    let rest = width - STRIP - size::LINE;
    // The list gives way down to its least before it folds. How wide the user wants it doesn't count for that, or it would
    // fold under the pointer that drags it.
    let no_room = rest - CHANNELS[0] < BOTH;
    let narrow = if rename::holds_the_list(s) { state.narrow.get() } else { state.hidden || no_room };
    state.narrow.set(narrow);
    let wide = if no_room { wish } else { wish.min(rest - BOTH) };
    state.channels_wide.0.set(wide);
    if narrow { width - STRIP } else { rest - wide }
}

/// Hides the channels beside the session, or shows them again. Without room for them there, they come and go over it.
fn toggle_channels<H: ProjectsHost>(s: &mut H) {
    rename::ends_in_the_list(s);
    let place = s.place();
    let state = s.projects_mut();
    if state.hidden || !state.narrow.get() {
        state.hidden = !state.hidden;
        state.channels_over = None;
    } else {
        state.channels_over = if state.channels_over.as_ref() == Some(&place) { None } else { Some(place) };
    }
}

/// Whether the folded channels lie over the session. They go once another one is open.
fn channels_over<H: ProjectsHost>(s: &H) -> bool {
    let state = s.projects();
    state.narrow.get() && open(s).is_some() && state.channels_over.as_ref() == Some(&s.place())
}

/// The left of the window: the strip, and beside a session the channels. Menus, the palette and the notes hang on it, and
/// lie over the whole window.
pub fn side<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let mut side = row().h_full().shrink_by(0.0).child(strip::view(s)).child(look::line_down(look));
    if open(s).is_some() && !s.projects().narrow.get() {
        // Its ground is there at once, or it would lie over the strip while it glides. With a conversation all of it is.
        let list = col().key("channels-come").h_full().child(channels::view(s));
        let list = if travel::now(s).is_some() { list } else { motion::comes(list, Some(motion::From::Left)) };
        let ground = col().key("channels-side").h_full().shrink_by(0.0).fill(look.side).clip_x();
        side = side.child(ground.child(list)).child(look::line_down(look).child(edge::<H>(look)));
    }
    with_layers(s, side)
}

/// The edge of the list of the channels, which can be dragged. A double click brings back the width from the start.
fn edge<H: ProjectsHost>(look: &look::Look) -> El {
    el().key("channels-edge")
        .role("separator")
        .label("Resize the channels")
        .focusable(true)
        .ring(look)
        .pin(Some(-3.0), Some(0.0), None, Some(0.0))
        .w(7.0)
        .cursor(Cursor::ResizeColumn)
        .on_drag(|s: &mut H, drag, tx: &mut Tx| {
            match drag.phase {
                Phase::Down if drag.clicks == 2 => {
                    s.projects_mut().channels = None;
                    keep(s, |kept| kept.channels = None);
                }
                Phase::Down => drag.data = s.projects().channels_wide.0.get(),
                Phase::Move => {
                    s.projects_mut().channels = Some((drag.data + drag.dx).clamp(CHANNELS[0], CHANNELS[1]));
                }
                Phase::Up => {
                    if let Some(wide) = s.projects_mut().channels.take() {
                        keep(s, |kept| kept.channels = Some(wide));
                    }
                }
            }
            tx.instant();
        })
        .on_key(|s: &mut H, ev, tx: &mut Tx| {
            let by = match ev.key {
                Key::Left => -STEP,
                Key::Right => STEP,
                _ => return false,
            };
            let wide = (s.projects().channels_wide.0.get() + by).clamp(CHANNELS[0], CHANNELS[1]);
            keep(s, |kept| kept.channels = Some(wide));
            tx.instant();
            true
        })
}

/// Whether one of those is there, so that something of the window can be behind it.
pub fn covers<H: ProjectsHost>(s: &H) -> bool {
    is_open(s) || notes::on_screen(s).next().is_some()
}

/// Whether the folded channels, the palette or a menu is open, so that nobody reads or presses what is behind it. A note in
/// the corner leaves the rest as it was.
pub fn is_open<H: ProjectsHost>(s: &H) -> bool {
    channels_over(s) || s.projects().finder.is_some() || s.projects().menu.is_some() || task::is_open(s)
}

/// Whether the search or the palette is open. It has the keyboard then.
pub fn searches<H: ProjectsHost>(s: &H) -> bool {
    s.projects().finder.is_some()
}

/// The name of the layer over the whole window, for `overlay_target`. The window has to draw it.
pub const LAYER: &str = "over-the-window";

/// Hangs the menus, the palette and the notes on `on`, over the whole window.
pub fn with_layers<H: ProjectsHost>(s: &H, on: El) -> El {
    let over = [channels::over(s), task::layer(s), menu::view(s), finder::view(s), notes::view(s)];
    over.into_iter().flatten().fold(on, |on, layer| on.portal(LAYER, layer))
}

/// Whether the user can write in the thread `session`: its Worker asked them something, and its task waits for the answer.
/// They only answer there. Who works in it, and with what, is what its task gives.
pub fn answers<H: ProjectsHost>(s: &H, session: &str) -> bool {
    waits::answers(s, session).is_some()
}

/// What the Worker of the thread `session` asked. It stands above the text box while [`answers`] says that there is one.
pub fn asked_here<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    asks::asked_here(s, session)
}

/// The card of a Worker in `session` that is held back, for the time while something else has the text box's place. Above the
/// text box it is in [`asked_here`].
pub fn go_on<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    asks::go_on(s, session)
}

/// What the agent of `session` left running, in a line above the text box. `None`: nothing.
pub fn still_running<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    background::line(s, session)
}

/// What needs the user next, somewhere else, after they answered something in `session`. It stands above the text box for a
/// while and never takes the keyboard.
pub fn next_line<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    next::line(s, session)
}

/// What stands under a thread. Its Coordinator tells it what to do, so there is no text box.
pub fn thread_foot<H: ProjectsHost>(s: &H, session: &str) -> El {
    let look = s.look();
    let root = s.store().root(session).to_owned();
    // The one at the task ends its agent's run too.
    let stop = (s.store().works(session) && !head::stops(s, session)).then(|| {
        let session = session.to_owned();
        look::button(look, "stop-thread", "Stop").on_press(move |s: &mut H, _: &mut Tx| {
            s.send(Command::Stop { session: session.clone() });
        })
    });
    // On the display, it stands beside that conversation mostly.
    let open = s.place() == Place::Session(root.clone());
    let mut words = "You can write here only when this agent asks you something.".to_owned();
    if root != session && s.store().session(&root).is_some() {
        words += &format!(" Write to #{} instead.", s.name(&root));
    }
    let back = (root != session && !open && s.store().session(&root).is_some()).then(|| {
        look::button(look, "to-coordinator", "Open the channel")
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(root.clone()), tx))
    });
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
    settings::hear(s, update);
    asks::hear(s, update);
    background::hear(s, update);
    rename::hear(s, update);
    list::hear(s, update);
    tidy::hear(s, update);
    if let Update::Gone(session) = update {
        finder::gone(s, session);
    }
    if let Update::Projects(_) | Update::AllSessions = update {
        s.projects_mut().pictures.stale = true;
    }
    finder::stirred(s);
}

/// Whether `update` refuses something that this part asked by itself, or that a page shows in its place. Then the window
/// needn't say it too.
pub fn shows_itself<H: ProjectsHost>(s: &H, update: &Update) -> bool {
    matches!(update, Update::Refused { ticket, .. } if s.projects().usage.asked_for(*ticket) || s.projects().versions.asked_for(*ticket) || s.projects().gits.contains_key(ticket))
}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: ProjectsHost>(s: &mut H, update: &tracker::Update, _: &mut Tx) {
    asks::hear_tracker(s, update);
    task::hear_tracker(s, update);
    tidy::hear_tracker(s, update);
    finder::stirred(s);
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    travel::poll(s);
    let mut changed = false;
    if s.projects().read.is_none() {
        changed = true;
        read(s);
    }
    if !s.projects().narrow.get() {
        // They stand beside the session again, and must not come back over it by themselves.
        s.projects_mut().channels_over = None;
    }
    changed |= channels::poll(s, tx);
    changed |= general::poll(s, tx);
    changed |= icons::give_colors(s);
    changed |= icons::poll(s);
    changed |= timeline::poll(s, tx);
    changed |= columns::poll(s, tx);
    changed |= finder::poll(s, tx);
    usage::poll(s, tx);
    changed |= settings::poll(s, tx) | settings::poll_page(s, tx);
    changed |= asks::poll(s, tx);
    changed |= whence::poll(s, tx);
    changed |= task::poll(s);
    changed |= next::poll(s, tx);
    background::poll(s, tx);
    // Before what is opened counts as read: a thread stays in the list when it is opened there.
    changed |= tidy::poll(s, tx);
    changed |= read_threads(s);
    changed |= notes::poll(s, tx);
    changed |= steady::poll(s, tx);
    changed | settled::poll(s, tx)
}

/// Reads what an earlier window kept.
fn read<H: ProjectsHost>(s: &mut H) {
    let found = s.kept(kept::PART).cloned();
    let first = found.is_none();
    let kept = found.map(serde_json::from_value::<Kept>).transpose();
    let now = s.now();
    let state = s.projects_mut();
    match kept {
        Ok(kept) => {
            state.kept = kept.unwrap_or_default();
            timeline::mend(&mut state.kept.timeline, now);
            state.read = Some(Ok(()));
        }
        Err(problem) => {
            state.read = Some(Err(()));
            s.say(format!("The order of your projects can't be read, and isn't changed from now on: {problem}"));
        }
    }
    if first {
        keep(s, |kept| {
            kept.since = now;
            kept.colored = true;
            (kept.timeline.last, kept.timeline.line) = (now, now);
        });
    }
    s.arrange();
    // Until it hears this, the harness leaves the work alone that a restart cut off.
    let go_on = s.settings().go_on;
    s.send(Command::GoOnAfterRestart(go_on));
}

/// A thread that is on screen counts as read.
fn read_threads<H: ProjectsHost>(s: &mut H) -> bool {
    if !s.focused() {
        return false;
    }
    let threads = s.on_screen().into_iter().filter_map(|open| {
        let info = s.store().session(&open).filter(|info| info.parent.is_some() && doing::unread(s, info))?;
        Some((open, info.idle?))
    });
    let threads: Vec<(String, types::Time)> = threads.collect();
    if threads.is_empty() {
        return false;
    }
    keep(s, |kept| kept.read.extend(threads));
    true
}

/// A key that nothing with the focus took. Returns whether it did something. F6 isn't here: Rune goes with it through
/// everything whose role is `navigation`, `main` or `complementary`, and comes back to what had the keyboard there. At
/// first it goes to what has `El::landmark_entry`.
pub fn key<H: ProjectsHost>(s: &mut H, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let talks = matches!(s.place(), Place::Session(_));
    // What is behind the palette or a menu doesn't move.
    if task::is_open(s) {
        return false;
    }
    let covered = s.projects().finder.is_some() || s.projects().menu.is_some();
    let is = |keys: &[Shortcut]| keys.iter().any(|key| key.is(ev, tx));
    let (commands, searches) = (is(&[keys::PALETTE, keys::HELP, keys::COMMANDS]), is(&[keys::SEARCH, keys::GO_TO]));
    if covered && !commands && !searches {
        return false;
    }
    if commands {
        finder::open(s, Mode::Commands, tx);
    } else if keys::SEARCH.is(ev, tx) && s.place() == Place::Settings && !covered {
        settings::search(s, tx);
    } else if searches {
        finder::open(s, Mode::Search, tx);
    } else if keys::SETTINGS.is(ev, tx) {
        s.go(Place::Settings, tx);
    } else if keys::SWAP.is(ev, tx) && talks {
        columns::swap(s, tx);
    } else if keys::CHANNELS.is(ev, tx) && open(s).is_some() {
        toggle_channels(s);
    } else if ev.mods.alt && matches!(ev.key, Key::Up | Key::Down) && talks {
        next_channel(s, ev.key == Key::Up, tx);
    } else {
        // Nothing on the page has the keyboard, but it is what the user looks at.
        timeline::touch(s);
        return false;
    }
    true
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
