//! The "Projects, channels and home" part: the strip, the channels, the pages without a session, the heading of the chat,
//! and how the chat and the display share the window. All of it is drawn by the crate `projects`.

use std::collections::HashSet;

use look::space;
use projects::{MoreSettings, Offered, OnDisk, Places, Plan, ProjectsHost, Provider, Wanted};
use rune::{El, KeyEvent, Tx, Waker, col};
use text_box::commands::{self, Own, What};
use types::agents::When;
use types::{Agents as _, Command, Prompt, State, Update, tracker};

pub mod delivery;
mod folders;
mod icons;
mod pictures;
mod records;

use host::Host as _;

use crate::app::{App, Page};
use crate::view::troubles;

pub use ::projects::{bring_back, decided};
#[cfg(test)]
pub use ::projects::{going_on, working};
pub use ::projects::{is_ours, page as start_page, shows_itself, turn_to};

#[derive(Default)]
pub struct Part {
    /// Boxed, because it is large and the window's state is moved as one piece.
    state: Box<projects::State>,
    /// Whether a window too narrow for both shows the display instead of the chat.
    pub canvas_first: bool,
    /// The user wants only one of the two, also where there is room for both.
    single: bool,
    /// Whether there is room for both, whichever is there.
    roomy: std::cell::Cell<bool>,
    /// Whether the display beside the chat was open when that was known last. What isn't known yet looks as before.
    open: std::cell::Cell<bool>,
    /// The conversation that is open, and whether its display was at the last frame.
    opened: Option<(String, bool)>,
    icons: icons::Files,
    folders: folders::Folders,
    pictures: pictures::Pictures,
    pub delivery: delivery::Link,
    records: records::Records,
    /// The projects whose catalogs were asked for since the server was reached.
    catalogs: HashSet<String>,
    /// Something came or changed, so a catalog may be missing.
    look_for_tasks: bool,
    /// The threads on screen that have a text box, because they asked something.
    answers: Vec<String>,
}

impl Part {
    pub fn attach(&mut self, waker: &Waker) {
        self.state.attach(waker.clone());
        self.icons.attach(waker.clone());
    }

    /// Looks at the folders of projects from now on. The answers come whenever the disk has them, so a test only does it when
    /// it is about that.
    pub fn look_after_folders(&mut self, waker: &Waker) {
        self.folders.attach(waker.clone());
    }
}

impl ProjectsHost for App {
    fn marks(&mut self, query: &str) {
        ::conversation::marks(self, query);
    }
    fn shows_work(&self, session: &str) -> bool {
        ::conversation::shows_work(self, session)
    }
    fn show_work(&mut self, session: &str, shows: bool) {
        ::conversation::show_work(self, session, shows);
    }
    fn projects(&self) -> &projects::State {
        &self.projects.state
    }
    fn projects_mut(&mut self) -> &mut projects::State {
        &mut self.projects.state
    }
    fn press(&mut self, key: host::keys::Shortcut, tx: &mut Tx) {
        crate::keys::on_display(self, key, tx);
    }
    fn focused(&self) -> bool {
        self.focused
    }
    fn on_screen(&self) -> Vec<String> {
        self.chats()
    }
    fn open_chats(&self) -> Vec<String> {
        // A narrow window can show only the display, and the chat is open behind it.
        let here = (self.page == Page::Talk).then(|| self.here().to_owned());
        here.into_iter().chain(super::display::chats(self)).collect()
    }
    fn listed(&self) -> bool {
        self.lists == (true, true)
    }
    fn open_duel(&mut self, duel: &str, tx: &mut Tx) {
        ::duel::open(self, duel, tx);
    }
    fn same_folders(&self) -> bool {
        self.agents.is_here()
    }
    fn leads(&self, session: &str) -> Option<bool> {
        ::text_box::leads(self, session)
    }
    fn written_in(&self, home: &str) -> Vec<&str> {
        self.drafts_in(home).into_iter().map(|draft| &*draft.session).collect()
    }
    fn folder(&self, session: &str) -> Option<&str> {
        self.directory_of(session)
    }
    fn state(&self, session: &str) -> State {
        App::state(self, session)
    }
    fn whole_state(&self, root: &str) -> State {
        App::whole_state(self, root)
    }
    fn again(&mut self) -> Option<serde_json::Value> {
        // What can't be read now can't be written either, and that says so.
        self.kept.again(projects::PART).ok().flatten()
    }
    fn commands(&self, session: &str) -> Vec<Offered> {
        if self.text_box.state.draft(session).is_none() {
            return Vec::new();
        }
        let covered = if super::approvals::waits(self, session) {
            Some("Answer what waits here first.")
        } else {
            (self.voice.state.session() == Some(session))
                .then_some("Choose “Switch to typing” first: voice is on here.")
        };
        // A thread gets its work from its Coordinator and has no text box, so only what needs none is left.
        let writes = self.store.family.parent(session).is_none();
        let fits = |what: &What| writes || matches!(what, What::Own(Own::Stop | Own::Compact | Own::Fork));
        let all = commands::all(self, session).into_iter().filter(|one| fits(&one.what));
        let offered = all.map(|one| {
            let says = match one.what {
                What::Own(_) => one.says,
                What::Shortcut(_) => format!("{} ({})", one.says, one.from),
            };
            let why_not = covered.filter(|_| in_text_box(&one.what)).map(str::to_owned);
            Offered { id: id_of(&one.what), name: one.name, says, why_not }
        });
        offered.collect()
    }
    fn run_command(&mut self, session: &str, id: &str, tx: &mut Tx) {
        if self.text_box.state.draft(session).is_none() {
            return self.say("This conversation or thread was deleted.".into());
        }
        let offered = self.commands(session).into_iter().find(|one| one.id == id);
        if let Some(why) = offered.and_then(|one| one.why_not) {
            return self.say(why);
        }
        // It was there when the palette opened.
        let Some(one) = commands::all(self, session).into_iter().find(|one| id_of(&one.what) == id) else {
            return self.say("This command can't do anything here any more.".into());
        };
        if in_text_box(&one.what) {
            // A window that is too narrow for both may show the display.
            self.projects.canvas_first = false;
        }
        commands::run(self, session, &one.what, tx);
    }
    fn more_settings(&self) -> Vec<MoreSettings> {
        let voice = MoreSettings {
            key: "voice",
            title: "Voice",
            about: "",
            words: super::voice::words(self),
            within: None,
            content: super::voice::settings(self),
        };
        // A line among what agents work with, which leads to the page.
        let computer = MoreSettings {
            key: "set-up",
            title: "Set up",
            about: "What the app needs from this computer, and what is missing.",
            words: format!("install installed programs {}", ::setup::words(self)),
            within: Some("agents"),
            content: crate::setting_up::setting(self),
        };
        vec![voice, computer]
    }
    fn stands_on(&self, place: &host::Place) -> String {
        match place {
            host::Place::Accounts(_) => ::tools::accounts::names(self),
            host::Place::Setup(_) => ::tools::words(self),
            _ => String::new(),
        }
    }
    fn arrange(&mut self) {
        App::arrange(self);
    }
    fn folder_is(&self, folder: &str) -> OnDisk {
        self.projects.folders.known(folder)
    }
    fn has_permissions(&self) -> Vec<String> {
        super::tools::projects_with_setups(self)
    }
    fn permissions_move(&mut self, plan: &Plan) -> Result<bool, String> {
        super::tools::project_moves(self, plan)
    }
    fn folder_moved(&mut self, old: &str, new: &str, joins: bool) {
        self.project_moved(old, new);
        // Nothing of it left the old folder.
        if joins || old == new {
            return;
        }
        pictures::moved(self, old, new);
        records::moved(self, old, new);
    }
    fn take_picture(&mut self, home: &str, file: Option<&std::path::Path>) {
        pictures::take(self, home, file);
    }
    fn sums_up(&self) -> Option<bool> {
        Some(super::overview::by_itself(self))
    }
    fn sum_up(&mut self, on: bool) {
        super::overview::sum_up_by_itself(self, on);
    }
    fn own_version(&self) -> Vec<El> {
        updates::lines(self)
    }
}

/// Whether the command goes on in the text box, or in a list above it.
fn in_text_box(what: &What) -> bool {
    match what {
        What::Own(Own::Usage | Own::Compact | Own::Clear | Own::Fork | Own::Stop) => false,
        What::Own(Own::Task | Own::Remind | Own::Model | Own::Effort | Own::Rewind | Own::Open) => true,
        What::Shortcut(_) => true,
    }
}

fn id_of(what: &What) -> String {
    match what {
        What::Own(own) => format!("own {}", own.name()),
        What::Shortcut(id) => format!("shortcut {id}"),
    }
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    if matches!(update, Update::Connected) {
        s.projects.catalogs.clear();
    }
    // Which projects have a coordinator is known only once their conversations are.
    let known = matches!(update, Update::Session(_) | Update::Projects(_) | Update::AllSessions | Update::Connected);
    s.projects.look_for_tasks |= known;
    ::projects::hear(s, update, tx);
}

/// Whether `update` refuses something that needs no words above the page: this part shows it, or tries it again.
pub fn says_itself(s: &App, update: &tracker::Update) -> bool {
    records::says_itself(s, update) || projects::stops_again(s, update)
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    s.projects.look_for_tasks = true;
    records::hear_tracker(s, update);
    ::projects::hear_tracker(s, update, tx);
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ::projects::key(s, ev, tx)
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    follow_display(s, tx);
    let homes = s.store.projects.order().to_vec();
    s.projects.icons.look_in(&homes);
    for (home, bytes) in s.projects.icons.found() {
        projects::found_icon(s, &home, bytes);
    }
    pictures::poll(s);
    records::poll(s);
    if std::mem::take(&mut s.projects.look_for_tasks) {
        for directory in projects::need_catalogs(s) {
            if s.projects.catalogs.insert(directory.clone()) {
                s.send(Command::Catalog { directory });
            }
        }
    }
    for wanted in projects::wanted_reports(s) {
        ask_for_a_report(s, wanted);
    }
    let changed = delivery::poll(s, tx);
    let ours = ::projects::poll(s, tx);
    // Such as a task that nobody took in time, which can be started again.
    s.projects.look_for_tasks |= ours;
    let looked = folders::poll(s);
    changed | ours | looked | swap(s, tx)
}

/// Follows which threads on screen have a text box, which comes with a question and goes with its answer.
fn swap(s: &mut App, tx: &mut Tx) -> bool {
    let chats = s.chats();
    let now: Vec<String> = chats.iter().filter(|session| projects::answers(s, session)).cloned().collect();
    if now == s.projects.answers {
        return false;
    }
    let before = std::mem::replace(&mut s.projects.answers, now);
    // Whoever opens it gets the keyboard there. One that comes by itself takes it from nobody, and one that goes lets it go.
    for gone in before {
        if s.projects.answers.contains(&gone) {
            continue;
        }
        // Nobody could end that any more.
        text_box::dictation::finish(s, &gone);
        let Some(draft) = s.text_box.state.draft_mut(&gone) else { continue };
        if chats.contains(&gone) && std::mem::take(&mut draft.edit.focused) {
            tx.blur();
        }
    }
    true
}

/// Runs the command that lets the Coordinator write a report, after what it does now.
pub fn ask_for_a_report(s: &mut App, wanted: Wanted) {
    let Wanted { home, session } = wanted;
    let directory = s.store.session(&session).map_or_else(|| home.clone(), |info| info.directory.clone());
    // The conversation may not have been opened in this window yet.
    s.send(Command::Open { session: session.clone(), directory });
    let shortcut = Some(format!("command:{}", projects::REPORT));
    let prompt = Prompt { id: s.agents.message_id(), shortcut, ..Prompt::default() };
    projects::report_asked(s, &home, prompt.id.clone());
    s.send(Command::Send { session, prompt, when: When::Queued });
}

/// Whether less motion is asked for, by the system or by the setting.
pub fn less_motion(s: &App, less: bool) {
    s.projects.state.less_motion(less);
}

/// The strip of projects, and beside a session its channels.
pub fn taskbar(s: &App) -> El {
    ::projects::side(s)
}

fn provider(s: &App) -> Provider {
    match ::text_box::has_provider(s, s.here()) {
        Some(true) => Provider::Connected,
        Some(false) => Provider::Missing,
        None => Provider::Unknown,
    }
}

/// Home, or the page for usage or settings, under what went wrong.
pub fn home(s: &App, places: Places) -> El {
    let places = Places { provider: provider(s), ..places };
    let page = ::projects::view_page(s, places).grow(1.0).min_h(0.0);
    // Below the page: what goes wrong is said in the first seconds too, and would push away what the user is about to click.
    // Each is a page of its own, though they stand in the same place.
    let key = match s.place() {
        host::Place::Usage => "start-usage",
        host::Place::Settings => "start-settings",
        _ => "start",
    };
    col().key(key).child(page).children(troubles(s, s.trouble()))
}

/// Whether the display has something to show beside the chat, or the user opened it. An empty one leaves its room to the chat.
fn is_open(s: &App) -> bool {
    if let Some(open) = ::display::is_open(s, s.here()) {
        s.projects.open.set(open);
    }
    s.projects.open.get()
}

/// Lets the display glide in also when an agent opens it, and not only when the user does. Runs before each frame.
fn follow_display(s: &mut App, tx: &mut Tx) {
    let now = (s.here().to_owned(), is_open(s));
    let before = s.projects.opened.replace(now.clone());
    if before.is_some_and(|before| before.0 == now.0 && before.1 != now.1) {
        tx.animated();
    }
}

/// The chat and the display, or one of them when `room` is too narrow for both. `chat` is told whether it stands alone.
pub fn columns(s: &App, room: f32, chat: impl Fn(bool) -> El, display: impl Fn() -> El) -> El {
    s.projects.roomy.set(room >= ::projects::BOTH);
    // In both layouts, or it would lose the keyboard.
    let display =
        |heading: Option<El>| col().key("display-side").children(heading).child(display().grow(1.0).min_h(0.0));
    if shows_both(s, room) {
        return ::projects::columns(s, room, chat(false), display(None));
    }
    if shows_chat(s, room) {
        return ::projects::one(s, chat(true), false);
    }
    let heading = ::projects::alone(s, s.here(), to_chat);
    let display = display(Some(heading)).children(troubles(s, s.chat_trouble()));
    ::projects::one(s, display, true)
}

/// The button that was pressed goes with its side. Whatever has the keyboard then must not be a button of the strip, where a
/// space would open the settings: whoever goes back to the chat writes there.
fn to_chat(s: &mut App, tx: &mut Tx) {
    (s.projects.canvas_first, s.projects.single) = (false, false);
    let session = s.here().to_owned();
    ::display::leave(s, &session);
    to_text_box(s, tx);
}

fn to_text_box(s: &mut App, tx: &mut Tx) {
    s.display.keyboard = None;
    if s.writes() {
        s.writing_mut().edit.focused = true;
    } else {
        tx.focus_when_shown("show-display", false);
    }
}

fn to_display(s: &mut App, tx: &mut Tx) {
    (s.projects.canvas_first, s.projects.single) = (true, false);
    // Also while nothing is on it. It stays when the window gets room for both.
    let session = s.here().to_owned();
    ::display::open_empty(s, &session);
    tx.focus_when_shown("show-chat", false);
}

/// Something came to the display for the user. If they had hidden it, it stands beside the chat again.
pub fn brings_display(s: &mut App) {
    s.projects.single &= s.projects.canvas_first;
    s.projects.canvas_first = true;
}

/// The buttons at the right end of the display's tabs, while the chat stands beside it.
pub fn corner(s: &App) -> Vec<El> {
    let look = s.look();
    let both = s.display.window.get().is_some_and(|[width, _]| shows_both(s, ::projects::beside(s, width)));
    let alone = |display: bool| {
        move |s: &mut App, tx: &mut Tx| {
            (s.projects.single, s.projects.canvas_first) = (true, display);
            if !display {
                // One with nothing for the user is closed then. The next thing opens it by itself.
                let session = s.here().to_owned();
                ::display::leave(s, &session);
                s.projects.single = is_open(s);
                to_text_box(s, tx);
            }
        }
    };
    let whole = look::icon_button(
        look,
        "display-whole",
        "Give the display all the room",
        &rune_theme_opencode::icons::OUTLINE_MAXIMIZE,
    );
    let hide =
        look::icon_button(look, "display-hide", "Hide the display", &rune_theme_opencode::icons::CHEVRON_DOUBLE_RIGHT);
    if both { vec![whole.on_press(alone(true)), hide.on_press(alone(false))] } else { Vec::new() }
}

/// Whether both have room, and the user wants both.
fn shows_both(s: &App, room: f32) -> bool {
    room >= ::projects::BOTH && !s.projects.single && is_open(s)
}

/// Whether the chat has all the room because nothing is on the display.
fn is_closed(s: &App, room: f32) -> bool {
    room >= ::projects::BOTH && !s.projects.single && !is_open(s)
}

/// While both columns are there, the one with the keyboard is the one that stays when the window gets too narrow for both.
/// Otherwise what is typed then would go nowhere.
pub fn side_in_front(s: &mut App, tx: &Tx) {
    let both = s.display.window.get().is_some_and(|[width, _]| shows_both(s, ::projects::beside(s, width)));
    if let Some(display) = ::projects::typing_in_display(tx).filter(|_| both && s.page == Page::Talk) {
        s.projects.canvas_first = display;
    }
}

/// Whether the chat is on screen beside a session, or only the display. `room` is what [`columns`] gets.
pub fn shows_chat(s: &App, room: f32) -> bool {
    shows_both(s, room) || is_closed(s, room) || !s.projects.canvas_first
}

/// The same for the display.
pub fn shows_display(s: &App, room: f32) -> bool {
    shows_both(s, room) || s.projects.canvas_first && !is_closed(s, room)
}

/// Whether the display is on screen in the window as it was drawn last, when a conversation is open.
pub fn has_display(s: &App) -> bool {
    s.display.window.get().is_some_and(|[width, _]| shows_display(s, ::projects::beside(s, width)))
}

/// `alone`: the display isn't beside the chat.
pub fn heading(s: &App, alone: bool) -> El {
    ::projects::heading(s, s.here(), alone.then_some(to_display as fn(&mut App, &mut Tx)), s.projects.roomy.get())
}

/// What stands under a thread that has no text box: what was written there and not sent, and where its work comes from.
pub fn thread_foot(s: &App, session: &str) -> El {
    let left = text_box::left(s, session).map(|left| col().w_full().px(space::S).pt(space::S).child(left));
    col().w_full().children(left).child(::projects::thread_foot(s, session))
}
