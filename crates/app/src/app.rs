//! The window as a whole: which page and which session is open, and what goes between the harness and the parts. What a
//! part draws and does is in `parts/`.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write as _;
use std::time::{Duration, Instant};

use host::{Beside, Host, Insert, Place};
use look::Look;
use opencode::Opencode;
use rune::{KeyEvent, Tx, Waker};
use serde_json::Value;
use text_box::{Draft, Known};
use types::tracker::Tracker;
use types::{
    Agents, Blind, Colors, Command, Deleted, Item, Request, Session, Settings, State, Store, Ticket, Time, Update,
};

use crate::back;
use crate::closing;
use crate::crash;
use crate::kept::Kept;
use crate::keyboard::{self, Keyboard};
use crate::launch::{Conversation, Launch};
use crate::parts::{
    approvals, conversation, display, overview, pointing, projects, text_box as text_box_part, tools, voice,
};
use crate::setting_up;
use crate::team::{self, Team};
use crate::unsaved::{self, Answered, Unsaved};
use crate::updating;

/// What the program is called.
pub const NAME: &str = "Projectile Committing";

/// How long a window that closes waits for the last changes to be saved.
const LAST_WAIT: Duration = Duration::from_secs(2);
/// Where they are kept when that isn't enough.
const UNSAVED: &str = "tracker";
/// So many messages stay above the last one. Whoever leaves more than that open doesn't read them.
const EARLIER: usize = 4;
/// Seconds until what couldn't be written is tried again.
const WRITES_AGAIN: f64 = 10.0;
/// How many seconds the tracker may be away before the person is told. After a crash it is back sooner.
const TRACKER_AWAY: f64 = 3.0;
/// What fills the window beside the taskbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Start,
    Talk,
    /// What agents have to work with.
    Setup,
    /// What the app needs from this computer.
    SetUp,
    /// The accounts at services with models.
    Accounts,
}

/// For what goes wrong when there is no window any more to say it in. Whoever listened may be gone too, and `eprintln!`
/// would end the program then, before everything is saved.
pub fn last_words(words: &str) {
    writeln!(std::io::stderr(), "{words}").ok();
}

/// Whether the tracker is there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tracked {
    There,
    /// Since then, by [`App::clock`]. It may be back in a moment.
    Away(f64),
    /// For so long that the person is told.
    Missed,
}

/// A session that was deleted, with what the store knew of it.
struct Gone {
    session: String,
    /// `None`: nobody told what it was.
    known: Option<Known>,
}

/// So many letters of a conversation's name stand in a line about it.
const NAMED: usize = 24;
/// The end of the line about a chat that was deleted while somebody wrote in it.
const GOES_HERE: &str = " What you type now goes in here.";

pub struct App {
    /// Whatever runs the agents. It is named here and in `launch.rs` only, and by OpenCode's own views in `parts/`.
    pub agents: Opencode,
    tracker: Box<dyn Tracker>,
    unsaved: Unsaved,
    /// Everything that both said.
    pub store: Store,
    /// Hides whose the attempts of a duel are, before anything comes into the store.
    pub blind: Blind,
    pub look: Look,
    /// The settings, and what the parts keep for the next window.
    pub kept: Kept,
    /// When to try again to write it.
    writes_again: f64,
    /// What each part keeps. The largest are in boxes, because a test that moves the window a few times has room for 2 MB.
    pub conversation: conversation::Part,
    pub text_box: text_box_part::Part,
    pub approvals: approvals::Part,
    pub keyboard: Keyboard,
    pub projects: Box<projects::Part>,
    pub overview: ::overview::State,
    /// How much larger everything is drawn than the desktop says otherwise.
    pub larger: f32,
    pub display: Box<display::Part>,
    pub pointing: pointing::Part,
    pub tools: tools::Part,
    pub duels: ::duel::State,
    /// Copies of what no file has, for when the window crashes.
    pub crash: crash::Copies,
    pub voice: voice::Part,
    pub pages: look::Pages,
    /// The window's clock at the last frame, and when that was. Without a change nothing is drawn, and it stands still.
    pub frame: (f64, Instant),
    tracker_there: Tracked,
    pub team: Option<Team>,
    /// When it was looked at the last time, by [`Self::clock`].
    team_looked: f64,
    pub page: Page,
    /// The session that's on screen, or was last. It always has a draft.
    open: String,
    /// The session that was last open in each project, by the project's folder.
    last: HashMap<String, String>,
    /// The folder the window was started in. Its project is always shown.
    directory: String,
    /// [`Launch::by_chance`].
    by_chance: bool,
    /// The projects weren't listed yet.
    starts: bool,
    /// The folders that the person opened in this window, which are projects before anything was said there.
    opened: Vec<String>,
    /// The last thing that went wrong outside a conversation.
    pub problem: Option<String>,
    /// What was said before that and nobody closed, the newest first. A message says why something is lost or didn't work, and
    /// another one soon after it doesn't mean that it was read.
    pub earlier: Vec<String>,
    /// When one was closed last.
    closed: Option<f64>,
    /// Something was said that may not be drawn yet.
    said: bool,
    /// The title that the window has.
    titled: String,
    pub missing: crate::missing::Part,
    /// Why agents can't push or merge yet.
    pub no_github: Option<String>,
    pub back: back::Back,
    pub setting_up: setting_up::Part,
    pub updating: updating::Part,
    /// The window closes so that the app starts anew.
    pub restarting: bool,
    /// The person can see the window. The system says so when it changes.
    pub focused: bool,
    /// Whether all projects and all conversations were listed once.
    pub lists: (bool, bool),
    /// Whether the newest conversations are here, which is enough to show projects.
    newest: bool,
    /// How often the projects were put in order.
    #[cfg(test)]
    arranged: usize,
    /// Sessions that were deleted, and what was said, that the window has yet to act on. The store knows of both.
    gone: Vec<Gone>,
    /// By the folder of a project that was moved: where to, and its conversations that the server doesn't know yet. When the
    /// move was a mistake, they are looked for in another project.
    went: HashMap<String, (String, Vec<String>)>,
    news: Vec<Update>,
    /// The sessions with words of the user that the server's list left out, and that it was asked for since the connection.
    looked_up: HashSet<String>,
    /// What to show in place of the open conversation, which was deleted.
    instead: Option<String>,
    pub waker: Option<Waker>,
    /// Since when the window waits to close: `closing.rs`.
    pub closing: Option<Instant>,
    /// What closing the window would end in terminals.
    pub leaves: Option<closing::Leaves>,
    /// The title of what it asks or says then, and since when that is on screen.
    pub asks: Cell<Option<(&'static str, Instant)>>,
    /// The menu of the other mouse button on text: `right_click.rs`.
    pub right_click: Option<rune::PopupMenuRequest>,
    /// Changes to messages that wait, each with its session. For each, the adapter takes messages out of the queue and puts them back.
    pub requeues: HashMap<Ticket, String>,
    /// What was asked of the harness, for a test that answers it.
    #[cfg(test)]
    asked: Vec<(Ticket, Command)>,
}

pub fn now_ms() -> Time {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.expect("the clock is before 1970").as_millis() as Time
}

fn colors(settings: &Settings) -> Look {
    match settings.colors {
        Colors::Dark => Look::dark(),
        Colors::Lighter => Look::lighter(),
    }
}

impl App {
    pub fn new(launch: Launch) -> App {
        let mut kept = launch.kept;
        let problem = kept.problem.take();
        let page = if launch.start { Page::Start } else { Page::Talk };
        let mut agents = launch.agents;
        let (id, begun) = match launch.conversation {
            Conversation::Open(id) => (id, true),
            Conversation::New(id) => (id, false),
        };
        let open = Command::Open { session: id.clone(), directory: launch.directory.clone() };
        let mut blind = Blind::default();
        blind.asked(agents.send(open.clone()), &open);
        if begun {
            agents.send(Command::LookUp { session: id.clone() });
        }
        let mut app = App {
            agents,
            tracker: launch.tracker,
            unsaved: Unsaved::default(),
            store: Store::default(),
            blind,
            look: colors(kept.settings()),
            tools: tools::Part::new(kept.folder()),
            kept,
            writes_again: 0.0,
            conversation: conversation::Part::default(),
            text_box: text_box_part::Part::default(),
            approvals: approvals::Part::default(),
            keyboard: Keyboard::default(),
            projects: Box::default(),
            overview: ::overview::State::default(),
            larger: 1.0,
            display: Box::default(),
            duels: ::duel::State::default(),
            pointing: pointing::Part::default(),
            crash: crash::Copies::default(),
            voice: voice::Part::default(),
            pages: look::Pages::default(),
            frame: (0.0, Instant::now()),
            tracker_there: Tracked::There,
            missing: crate::missing::Part::default(),
            no_github: None,
            back: back::Back::default(),
            setting_up: setting_up::Part::default(),
            updating: updating::Part::default(),
            restarting: false,
            team: None,
            team_looked: f64::NEG_INFINITY,
            page,
            open: id.clone(),
            last: HashMap::new(),
            directory: launch.directory.clone(),
            by_chance: launch.by_chance,
            starts: true,
            opened: Vec::new(),
            problem,
            earlier: Vec::new(),
            closed: None,
            said: false,
            titled: String::new(),
            focused: false,
            lists: (false, false),
            newest: false,
            #[cfg(test)]
            arranged: 0,
            gone: Vec::new(),
            went: Default::default(),
            looked_up: HashSet::new(),
            news: Vec::new(),
            instead: None,
            waker: None,
            closing: None,
            leaves: None,
            asks: Cell::default(),
            right_click: None,
            #[cfg(test)]
            asked: Vec::new(),
            requeues: HashMap::new(),
        };
        let home = std::env::home_dir().filter(|_| app.agents.is_here());
        app.store.projects.at_home_in(home.and_then(|home| home.into_os_string().into_string().ok()));
        // First, because in a conversation that is open already a draft brings no picks along.
        text_box::restore(&mut app);
        if app.text_box.state.draft(&id).is_none() {
            app.text_box.state.insert(Draft::new(id, launch.directory));
        }
        let draft = app.writing_mut();
        draft.edit.focused = page == Page::Talk;
        if begun {
            draft.begin();
        }
        app.take_in();
        app
    }

    pub fn connect(&mut self, waker: Waker) {
        // Rune calls it again after each change that `bun dev/hot.ts` puts into the window.
        if self.waker.is_some() {
            return;
        }
        self.agents.connect(waker.clone());
        self.tracker.connect(waker.clone());
        self.save_what_was_left();
        match delivery::files::data() {
            Ok(folder) => self.projects.delivery.connect(folder, projects::delivery::PATIENCE, waker.clone()),
            Err(problem) => self.say(problem),
        }
        self.projects.look_after_folders(&waker);
        self.attach(waker);
        pointing::connect(self);
    }

    /// Takes over what the last window couldn't save. It is sent when the tracker is there, and stays in the file until
    /// then.
    fn save_what_was_left(&mut self) {
        match self.kept.part(UNSAVED).map_or(Ok(Vec::new()), unsaved::kept) {
            Ok(changes) => self.unsaved.take_over(changes),
            Err(problem) => self.say(problem),
        }
    }

    /// Takes in what became of the window's own changes.
    fn answered(&mut self, update: &types::tracker::Update) {
        if let types::tracker::Update::All(_) = update {
            self.unsaved.send_left(|change| self.tracker.send(change));
        }
        let offline = self.store.records.offline.is_some();
        let told = match self.unsaved.heard(update, offline) {
            None => return,
            Some(Answered::New(told)) => told,
            Some(Answered::Kept(told)) => {
                self.keep(UNSAVED, self.unsaved.still_kept());
                told
            }
        };
        if let Some(told) = told.filter(|_| !projects::says_itself(self, update)) {
            self.says(told);
        }
    }

    /// The team that opened this window, and what went wrong while it started that doesn't keep it from working.
    pub fn opened_by(&mut self, team: Option<Team>, says: Option<String>) {
        self.team = team;
        if let Some(says) = says {
            self.says(says);
        }
    }

    /// The person comes to the window, or leaves it.
    pub fn looks(&mut self, focused: bool) {
        self.focused = focused;
        voice::looks(self, focused);
        if focused {
            // They may come from another one that they closed.
            text_box::restore(self);
            // Or from one that is open, where they changed the settings, or the order of the projects. A file that can't be
            // read now can't be written either, and that is said with the next change.
            let goes_on = self.kept.settings().go_on;
            self.kept.settings_again().ok();
            // This window's own adapter goes on after a restart, or doesn't.
            if self.kept.settings().go_on != goes_on {
                host::Host::send(self, Command::GoOnAfterRestart(!goes_on));
            }
            self.look = colors(self.kept.settings());
            ::projects::refresh(self);
            // They may have run a command in a terminal.
            if self.page == Page::SetUp {
                setup::check(self);
            }
        }
    }

    /// The window closes. Keeps the drafts, waits a moment for the tracker and for files, and keeps what isn't
    /// saved then for the next window.
    pub fn quit(&mut self) {
        voice::quit(self);
        display::end(self);
        // The next window wouldn't have the last change of this one, and there may be nothing else to write.
        self.kept.put_right().unwrap_or_else(|problem| last_words(&problem));
        // First, because it waits for nobody. Whatever comes of it, the changes for the tracker have their turn.
        let before = self.problem.take();
        for session in self.requeues.values().cloned().collect::<HashSet<_>>() {
            text_box::keep_queue(self, &session);
        }
        text_box::save(self);
        if let Some(problem) = std::mem::replace(&mut self.problem, before) {
            last_words(&format!("What you wrote and didn't send may be lost. {problem}"));
        }
        let (start, tx) = (Instant::now(), &mut Tx::default());
        display::quit(self, tx);
        // The person waited already, or didn't want to.
        let longest = if self.closing.is_some() { Duration::ZERO } else { LAST_WAIT };
        while (self.unsaved.waits() || !display::saving(self).is_empty()) && start.elapsed() < longest {
            if !display::saving(self).is_empty() {
                self.take_in();
                std::mem::take(&mut self.news).iter().for_each(|update| display::hear(self, update, tx));
                display::quit(self, tx);
            }
            for update in self.tracker.poll() {
                self.unsaved.heard_at_the_end(&update);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let left = self.unsaved.to_keep();
        let written = self.kept.part(UNSAVED).unwrap_or(&Value::Null);
        // One that can't be read stays when there is nothing to put in its place: nobody else has it.
        let unreadable = left.is_null() && unsaved::kept(written).is_err();
        if *written != left
            && !unreadable
            && let Err(problem) = self.kept.keep(UNSAVED, left)
        {
            last_words(&format!(
                "Your last changes to tasks, replies and reactions couldn't be saved and are lost. {problem}"
            ));
        }
        let mut all = display::keeps_all(self);
        for (part, left) in display::to_keep(self) {
            if let Err(problem) = self.kept.keep(part, left) {
                last_words(&format!("What you typed in a file isn't where the next window looks first. {problem}"));
                all = false;
            }
        }
        updating::quit(self);
        self.kept.problem.take().into_iter().for_each(|mended| last_words(&mended));
        crash::end(self, all);
    }

    /// Whether the tracker still has to answer something.
    pub fn tracker_waits(&self) -> bool {
        self.unsaved.waits()
    }

    pub fn attach(&mut self, waker: Waker) {
        self.projects.attach(&waker);
        if let Some(team) = &mut self.team {
            team.listen(waker.clone());
        }
        self.waker = Some(waker);
    }

    pub fn waker(&self) -> Waker {
        self.waker.clone().expect("connected in setup")
    }

    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.frame = (now, Instant::now());
        let mut changed = self.listen(tx);
        changed |= self.miss_tracker(tx) | self.miss_team(tx);
        changed |= projects::poll(self, tx) | overview::poll(self, tx);
        self.leave_deleted(tx);
        projects::side_in_front(self, tx);
        changed |= display::poll(self, tx) | tools::poll(self, tx);
        ::duel::poll(self, tx);
        changed |= crash::poll(self, tx) | self.write_again(tx);
        changed |= setting_up::poll(self);
        changed |= updating::poll(self, tx);
        changed |= pointing::poll(self, tx);
        self.mark_viewed();
        changed |= closing::poll(self, tx);
        // Before the text box, which it gives words to.
        changed |= voice::poll(self, tx);
        let (cards, swapped) = approvals::poll(self, tx);
        changed |= cards | conversation::poll(self, tx) | text_box_part::poll(self, tx);
        // Last, because each of them can give the keyboard to something.
        changed |= keyboard::poll(self, &swapped, tx) | keyboard::link(self, tx);
        // No part has to remember that it said something.
        changed |= std::mem::take(&mut self.said);
        if changed {
            self.entitle(tx);
        }
        changed
    }

    /// A key that nothing with the focus took, and no menu. What isn't on screen doesn't get it.
    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if voice::key(self, ev, tx) || crate::keys::everywhere(self, ev, tx) || keyboard::key(self, ev, tx) {
            return true;
        }
        let talks = self.page == Page::Talk;
        let taken = talks
            && (approvals::key(self, ev, tx)
                || text_box_part::key(self, ev, tx)
                || conversation::key(self, ev, tx)
                || display::key(self, ev, tx));
        if taken || projects::key(self, ev, tx) || back::key(self, ev, tx) || crate::keys::otherwise(self, ev, tx) {
            return true;
        }
        let is_lost = talks && approvals::types_words(ev);
        if is_lost {
            self.keyboard.loses_letter();
        }
        // The window is drawn again only for a key that did something, and now it says that.
        is_lost
    }

    // What is heard

    /// Takes in what the harness and the tracker said, and lets each part act on it. Returns whether there was anything.
    fn listen(&mut self, tx: &mut Tx) -> bool {
        self.take_in();
        let mut changed = self.hear_news(tx);
        self.look_up();
        let heard = self.tracker.poll().into_iter().map(|update| self.blind.hear_tracker(update));
        let (told, said): (Vec<_>, Vec<_>) = heard.unzip();
        // The parts hear of it before the next frame.
        for update in said.into_iter().flatten() {
            self.know(update);
            self.waker.iter().for_each(|wake| wake());
        }
        for command in self.blind.commands() {
            self.ask(command);
        }
        for update in told.into_iter().flatten() {
            changed = true;
            self.store.records.apply(update.clone());
            self.answered(&update);
            conversation::hear_tracker(self, &update, tx);
            text_box_part::hear_tracker(self, &update, tx);
            approvals::hear_tracker(self, &update, tx);
            projects::hear_tracker(self, &update, tx);
            overview::hear_tracker(self, &update, tx);
            display::hear_tracker(self, &update, tx);
            voice::hear_tracker(self, &update, tx);
            ::tools::hear_tracker(self, &update, tx);
            ::duel::hear_tracker(self, &update);
        }
        changed
    }

    /// Lets each part act on what the harness said. Returns whether there was anything.
    fn hear_news(&mut self, tx: &mut Tx) -> bool {
        let news = std::mem::take(&mut self.news);
        let changed = !news.is_empty();
        let is_session = |at: usize| matches!(news.get(at), Some(Update::Session(_)));
        for (at, update) in news.iter().enumerate() {
            // The store knows all of them already. There can be thousands in a row, and each looks at all of them.
            let amid = at > 0 && is_session(at - 1) && is_session(at + 1);
            if matches!(update, Update::Gone(_)) || is_session(at) && !amid {
                self.arrange();
            }
            // Messages that nobody read come back just before this, and move with the rest.
            if let Update::Gone(session) = update
                && let Some(at) = self.gone.iter().position(|gone| gone.session == *session)
            {
                let gone = self.gone.remove(at);
                self.deleted(gone, tx);
            }
            self.hear(update, tx);
        }
        // Closing the window heard the news of these already. That of any other came in just now, and is heard next time.
        let is_next = |gone: &Gone| self.news.contains(&Update::Gone(gone.session.clone()));
        let (next, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.gone).into_iter().partition(is_next);
        self.gone = next;
        left.into_iter().for_each(|gone| self.deleted(gone, tx));
        if news.iter().any(|update| matches!(update, Update::Session(_) | Update::Projects(_))) {
            self.note_known();
        }
        changed
    }

    /// Looks after the team while nothing is heard of its server. Returns whether there is something new to draw.
    fn miss_team(&mut self, tx: &mut Tx) -> bool {
        let Some(team) = self.team.as_mut().filter(|team| self.store.offline.is_some() || team.trouble().is_some())
        else {
            return false;
        };
        let left = self.team_looked + team::LOOK - self.frame.0;
        if left > 0.0 {
            tx.wake_after(Duration::from_secs_f64(left));
            return false;
        }
        self.team_looked = self.frame.0;
        tx.wake_after(Duration::from_secs_f64(team::LOOK));
        team.look()
    }

    /// Says that the tracker is away when it has been for a while. Returns whether there is something new to draw.
    fn miss_tracker(&mut self, tx: &mut Tx) -> bool {
        if self.store.records.offline.is_none() {
            // What it told is drawn already.
            self.tracker_there = Tracked::There;
            return false;
        }
        let since = match self.tracker_there {
            Tracked::There => self.frame.0,
            Tracked::Away(since) => since,
            Tracked::Missed => return false,
        };
        let left = since + TRACKER_AWAY - self.frame.0;
        if left <= 0.0 {
            self.tracker_there = Tracked::Missed;
            return true;
        }
        self.tracker_there = Tracked::Away(since);
        // Nothing else may happen until then.
        tx.wake_after(Duration::from_secs_f64(left));
        false
    }

    /// The store knows of everything at once, and the window acts on it when it draws next.
    fn take_in(&mut self) {
        let heard: Vec<Update> = self.agents.poll().into_iter().flat_map(|update| self.blind.hear(update)).collect();
        heard.into_iter().for_each(|update| self.know(update));
    }

    fn know(&mut self, update: Update) {
        // The question came from a time when nobody was in this new conversation. Now somebody writes there again, or their
        // first message is on its way. When it's left once more, it is asked for once more.
        if let Update::Gone(session) = &update
            && let Some(draft) = self.text_box.state.draft(session)
            && self.is_new(draft)
            && (*session == self.open || draft.sending())
        {
            self.looked_up.remove(session);
            return;
        }
        // A draft of the last window can be for a conversation that isn't on the server's list.
        if let Update::Gone(session) = &update
            && (self.store.session(session).is_some() || self.has_words_for(session))
            && !self.gone.iter().any(|gone| gone.session == *session)
        {
            // The store lets go of it.
            self.gone.push(Gone { session: session.clone(), known: self.known(session) });
        }
        if matches!(update, Update::Connected) {
            self.looked_up.clear();
        }
        self.store.apply(update.clone());
        self.news.push(update);
    }

    /// Whether the user wrote something for `session`, which the harness had, and nobody received it.
    fn has_words_for(&self, session: &str) -> bool {
        self.text_box.state.draft(session).is_some_and(Draft::has_begun)
            || ::display::commented(self).iter().any(|(commented, _)| commented == session)
    }

    /// What has to be known of `session` for the time when it is gone.
    fn known(&self, session: &str) -> Option<Known> {
        let Some(info) = self.store.session(session) else {
            return self.text_box.state.draft(session).and_then(Draft::known).cloned();
        };
        let title = Some(info.title.trim().to_owned()).filter(|title| !title.is_empty());
        // While it isn't known in which clone it works, only its own folder is sure to be the right one.
        let home = self.store.home(session).unwrap_or(&info.directory);
        // A conversation can work in a folder of its project. A thread's worktree goes with its task.
        let stays = info.parent.is_none() && self.store.projects.around(&info.directory) == home;
        let folder = if stays { info.directory.clone() } else { home.to_owned() };
        Some(Known { name: title, folder })
    }

    /// Has the drafts keep that, because a conversation can be deleted while no window is open.
    fn note_known(&mut self) {
        // Until the projects are known, a worktree looks like one.
        if !self.lists.0 {
            return;
        }
        self.mend_clones();
        let begun = self.text_box.state.drafts().filter(|draft| draft.has_begun());
        let sessions: Vec<String> = begun.map(|draft| draft.session.clone()).collect();
        for session in sessions.iter().filter(|session| self.store.session(session).is_some()) {
            let known = self.known(session).expect("the store has it");
            self.text_box.state.draft_mut(session).expect("it was just there").know(known);
        }
    }

    /// For an earlier version a clone of a repository was the first one that the server knew, and that is what a draft
    /// noted for its conversation in another one. When such a conversation is gone, its words would go to an agent that works
    /// in the wrong folder. A worktree that belongs to a task has a file in place of the folder `.git`.
    fn mend_clones(&mut self) {
        if !self.agents.is_here() {
            return;
        }
        let is_clone = |draft: &&Draft| {
            let Some(known) = draft.known().filter(|known| known.folder != draft.directory) else { return false };
            let own = std::path::Path::new(&draft.directory);
            let checkout = || own.ancestors().find(|above| above.join(".git").exists());
            self.store.session(&draft.session).is_none()
                && checkout()
                    .is_some_and(|above| above.join(".git").is_dir() && above != std::path::Path::new(&known.folder))
        };
        let clones: Vec<String> =
            self.text_box.state.drafts().filter(is_clone).map(|draft| draft.session.clone()).collect();
        for session in clones {
            let draft = self.text_box.state.draft_mut(&session).expect("it was just there");
            let (folder, name) = (draft.directory.clone(), draft.known().and_then(|known| known.name.clone()));
            draft.know(Known { name, folder });
        }
    }

    /// Asks the server for each conversation with words of the user that it didn't list: it may have been deleted while no
    /// window was open. Until it answers, nothing moves. It never heard of a new one before its first message, so the open
    /// one isn't asked for. When somebody leaves that one, only a comment in it wouldn't be listed anywhere, and the answer
    /// moves the comment into a message that is.
    fn look_up(&mut self) {
        if !self.lists.1 || self.store.offline.is_some() {
            return;
        }
        let begun = self.text_box.state.drafts().filter(|draft| draft.has_begun() && !draft.is_empty());
        let new = |id: &String| *id == self.open && self.is_new(self.writing());
        let commented = ::display::commented(self).into_iter().map(|(session, _)| session).filter(|id| !new(id));
        let unknown = |id: &String| self.store.session(id).is_none() && !self.store.is_gone(id);
        let asks = begun.map(|draft| draft.session.clone()).chain(commented).filter(unknown);
        let asks: BTreeSet<String> = asks.filter(|session| !self.looked_up.contains(session)).collect();
        for session in asks {
            self.looked_up.insert(session.clone());
            self.ask(Command::LookUp { session });
        }
    }

    fn hear(&mut self, update: &Update, tx: &mut Tx) {
        if let Update::Done(ticket) | Update::Refused { ticket, .. } = update {
            self.requeues.remove(ticket);
        }
        match update {
            Update::Problem(problem) => self.says(problem.clone()),
            // What a part shows in its place isn't said twice, and doesn't push out what is said already.
            Update::Refused { .. }
                if projects::shows_itself(self, update)
                    || overview::shows_itself(self, update)
                    || conversation::shows_itself(self, update)
                    || ::duel::shows_itself(self, update)
                    || approvals::shows_itself(self, update)
                    || display::shows_itself(self, update)
                    || voice::shows_itself(self, update)
                    || text_box::shows_itself(self, update)
                    || closing::shows_itself(self, update) => {}
            Update::Refused { why, .. } => self.says(why.words().to_owned()),
            Update::Projects(_) => {
                self.lists.0 = true;
                self.arrange();
            }
            Update::NewestSessions => {
                self.newest = true;
                self.arrange();
            }
            Update::AllSessions => {
                self.lists.1 = true;
                self.arrange();
            }
            Update::Session(info) => {
                // It can be moved to another folder, by the person or by an agent.
                if let Some(draft) = self.text_box.state.draft_mut(&info.id)
                    && draft.directory != info.directory
                {
                    draft.directory.clone_from(&info.directory);
                    self.ask(Command::Catalog { directory: info.directory.clone() });
                }
            }
            _ => {}
        }
        if projects::is_ours(self, update) {
            return projects::hear(self, update, tx);
        }
        conversation::hear(self, update, tx);
        text_box_part::hear(self, update, tx);
        approvals::hear(self, update, tx);
        projects::hear(self, update, tx);
        overview::hear(self, update, tx);
        display::hear(self, update, tx);
        tools::hear(self, update, tx);
        ::duel::hear(self, update);
        voice::hear(self, update, tx);
        closing::hear(self, update);
    }

    // What is open

    /// What the person writes in the open session. Each session that was opened has a draft, most of them empty.
    pub fn writing(&self) -> &Draft {
        self.text_box.state.draft(&self.open).expect("the open session has a draft")
    }

    pub fn writing_mut(&mut self) -> &mut Draft {
        self.text_box.state.draft_mut(&self.open).expect("the open session has a draft")
    }

    /// The open session.
    pub fn here(&self) -> &str {
        &self.open
    }

    /// The open conversation as the harness last described it. `None` until its first message created it.
    pub fn info(&self) -> Option<&Session> {
        self.store.session(&self.open)
    }

    /// The folder that a session which was opened works in.
    pub fn directory_of(&self, session: &str) -> Option<&str> {
        self.text_box.state.draft(session).map(|draft| &*draft.directory)
    }

    /// The folder of the open conversation's project.
    pub fn home(&self) -> &str {
        self.home_of(self.writing())
    }

    fn home_of<'a>(&'a self, draft: &'a Draft) -> &'a str {
        match self.store.session(&draft.session) {
            Some(session) if !self.store.projects.is_placed(session) => &session.directory,
            Some(session) => self.store.projects.home(session),
            None => draft.known().map_or_else(
                || self.store.projects.around(&draft.directory),
                |known| self.store.projects.around(&known.folder),
            ),
        }
    }

    /// Shows the conversation or thread `session`, as it was left. Says so when it can't: it may have been deleted since
    /// the person last saw it, and an agent can name a thread that the harness hasn't described yet.
    pub fn open(&mut self, session: &str, tx: &mut Tx) {
        if !self.has_draft(session) {
            let why = if self.store.is_gone(session) {
                "This conversation or thread was deleted."
            } else {
                "This conversation or thread is still loading. Try again in a moment."
            };
            self.says(why.into());
            return;
        }
        self.bring(session.to_owned(), tx);
    }

    /// Whether the open conversation takes messages from the person. A thread takes them from its coordinator only, until it
    /// asks the person something.
    pub fn writes(&self) -> bool {
        self.writes_in(&self.open)
    }

    /// The same for the conversation or thread `session`.
    pub fn writes_in(&self, session: &str) -> bool {
        self.store.family.parent(session).is_none() || ::projects::answers(self, session)
    }

    /// Where words for `session` go: there, or to the nearest one above it that has a text box.
    pub fn takes_words_for<'a>(&'a self, session: &'a str) -> &'a str {
        let mut at = session;
        while !self.writes_in(at) {
            at = self.store.family.parent(at).expect("only a thread has no text box");
        }
        at
    }

    /// The sessions whose chat is on screen: the open one first, then those on the display. A narrow window that shows the
    /// display doesn't draw the open one.
    pub fn chats(&self) -> Vec<String> {
        if self.page != Page::Talk {
            return Vec::new();
        }
        let main = (!self.display.alone.get()).then(|| self.open.clone());
        main.into_iter().chain(display::chats(self)).collect()
    }

    /// The session whose chat gets the keys that nothing with the focus takes: a chat on the display while the keyboard is
    /// in it, and otherwise the main one.
    pub fn talks_in(&self) -> &str {
        self.display.keyboard.as_deref().filter(|session| *session != self.open).unwrap_or(&self.open)
    }

    /// Has a draft for `session`, which the harness has, so that it can be drawn with its text box.
    fn has_draft(&mut self, session: &str) -> bool {
        if self.text_box.state.draft(session).is_some() {
            return true;
        }
        let Some(info) = self.store.session(session) else { return false };
        let mut draft = Draft::new(session.to_owned(), info.directory.clone());
        draft.begin();
        self.text_box.state.insert(draft);
        self.note_known();
        true
    }

    /// Shows `session` in a chat on the display: its messages are read, and what is written there has a place.
    pub fn open_beside(&mut self, session: &str) -> bool {
        if !self.has_draft(session) {
            return false;
        }
        let directory = self.directory_of(session).expect("it has a draft").to_owned();
        // For the lists of its text box.
        if self.store.catalog(&directory).is_none() {
            self.ask(Command::Catalog { directory: directory.clone() });
        }
        self.ask(Command::Open { session: session.to_owned(), directory });
        true
    }

    /// Starts a conversation in the project in the folder `home`. The harness hears of it with its first message.
    pub fn open_new(&mut self, home: String, tx: &mut Tx) {
        if !self.opened.contains(&home) {
            self.opened.push(home.clone());
            self.arrange();
        }
        let blank = self.blank(|draft| self.home_of(draft) == home);
        self.open_blank(blank, home, tx);
    }

    /// Starts the project's main channel again. The one that is there stays it until the first message is sent.
    fn open_afresh(&mut self, home: String, tx: &mut Tx) {
        let fits = |draft: &&Draft| draft.is_afresh() && self.is_blank(draft) && self.home_of(draft) == home;
        let blank = self.text_box.state.drafts().find(fits).map(|draft| draft.session.clone());
        let id = blank.unwrap_or_else(|| self.start(Draft::new(self.agents.session_id(), home).afresh()));
        self.bring(id, tx);
    }

    /// Starts a conversation in `directory` itself, not elsewhere in its project.
    fn open_new_in(&mut self, directory: String, tx: &mut Tx) {
        let blank = self.blank(|draft| draft.directory == directory);
        self.open_blank(blank, directory, tx);
    }

    /// One that nothing was sent from yet is as good as new, and may hold text. One with a message that wasn't sent
    /// isn't: the person asked for another.
    fn blank(&self, fits: impl Fn(&Draft) -> bool) -> Option<String> {
        let blank = |draft: &&Draft| self.is_blank(draft) && !draft.is_afresh() && fits(draft);
        self.text_box.state.drafts().filter(blank).map(|draft| &draft.session).min().cloned()
    }

    fn is_blank(&self, draft: &Draft) -> bool {
        self.is_new(draft) && !draft.sending() && !draft.unsent()
    }

    fn open_blank(&mut self, blank: Option<String>, directory: String, tx: &mut Tx) {
        let id = blank.unwrap_or_else(|| self.start_draft(directory));
        self.bring(id, tx);
    }

    /// A new conversation in the project in the folder `home`, or one that nothing was sent from yet, by the id it will have.
    pub fn new_in(&mut self, home: &str) -> String {
        let blank = self.blank(|draft| self.home_of(draft) == home);
        blank.unwrap_or_else(|| self.start_draft(home.to_owned()))
    }

    /// Makes room for a new conversation. Returns the id it will have.
    fn start_draft(&mut self, directory: String) -> String {
        let id = self.agents.session_id();
        self.start(Draft::new(id, directory))
    }

    /// The same, with something in it.
    fn start(&mut self, draft: Draft) -> String {
        let (id, directory) = (draft.session.clone(), draft.directory.clone());
        self.text_box.state.insert(draft);
        self.ask(Command::Open { session: id.clone(), directory });
        id
    }

    /// Whether the harness never heard of its conversation. Its list may not be here yet.
    fn is_new(&self, draft: &Draft) -> bool {
        self.store.session(&draft.session).is_none() && !draft.has_begun()
    }

    /// Whether it has to be listed itself, because its conversation isn't. The server leaves out archived and old ones, and
    /// what was written in one must not be out of sight.
    fn is_draft(&self, draft: &Draft) -> bool {
        let unlisted = match self.store.session(&draft.session) {
            Some(session) => session.archived.is_some(),
            None => self.lists.1,
        };
        (self.is_new(draft) || unlisted) && draft.summary().words.is_some()
    }

    /// The conversations of the project in the folder `home` that the harness hasn't heard of or didn't list, and that hold
    /// something the person wrote, the latest first.
    pub fn drafts_in(&self, home: &str) -> Vec<&Draft> {
        let ours = |draft: &&Draft| self.is_draft(draft) && self.home_of(draft) == home;
        let mut found: Vec<&Draft> = self.text_box.state.drafts().filter(ours).collect();
        // A later one's id comes first in the alphabet.
        found.sort_by_key(|draft| &draft.session);
        found
    }

    /// The project in the folder `old` is in `new` from now on.
    pub fn project_moved(&mut self, old: &str, new: &str) {
        for opened in self.opened.iter_mut().chain([&mut self.directory]).filter(|opened| *opened == old) {
            new.clone_into(opened);
        }
        if let Some(last) = self.last.remove(old) {
            self.last.insert(new.to_owned(), last);
        }
        // What wasn't sent yet begins in the new folder.
        let before = self.went.remove(old);
        let is_back = |draft: &Draft| {
            before.as_ref().is_some_and(|(to, all)| draft.directory == *to && all.contains(&draft.session))
        };
        let ours = |draft: &&Draft| draft.directory == old || is_back(draft);
        let unheard = self.text_box.state.drafts().filter(ours).filter(|draft| self.is_new(draft));
        let unheard: Vec<String> = unheard.map(|draft| draft.session.clone()).collect();
        self.went.insert(old.to_owned(), (new.to_owned(), unheard.clone()));
        for session in unheard {
            self.text_box.state.draft_mut(&session).expect("it was just there").directory = new.to_owned();
            self.ask(Command::Open { session, directory: new.to_owned() });
        }
    }

    /// Shows a project: the conversation that was last open in it, otherwise its latest one, otherwise one that only holds
    /// what the person wrote, otherwise a new one.
    pub fn open_project(&mut self, home: &str, tx: &mut Tx) {
        // At first the server may not have said in which clone of a repository it works.
        let is_here = |id: &&String| match self.text_box.state.draft(id) {
            Some(draft) => self.home_of(draft) == home,
            None => self.store.home(id) == Some(home),
        };
        let last = self.last.get(home).filter(|id| self.can_open(id)).filter(is_here);
        let latest = || self.store.conversations(home).first().map(|session| session.id.clone());
        let written = || self.drafts_in(home).first().map(|draft| draft.session.clone());
        match last.cloned().or_else(latest).or_else(written) {
            Some(session) => self.open(&session, tx),
            None => self.open_new(home.to_owned(), tx),
        }
    }

    pub fn can_open(&self, session: &str) -> bool {
        self.text_box.state.draft(session).is_some() || self.store.session(session).is_some()
    }

    pub fn open_start(&mut self, tx: &mut Tx) {
        self.page = Page::Start;
        self.writing_mut().edit.focused = false;
        self.moved(tx);
    }

    /// Shows what agents have to work with in the project in the folder `home`, or in all of them.
    fn open_setup(&mut self, home: Option<String>, tx: &mut Tx) {
        self.page = Page::Setup;
        self.tools.home = home;
        self.writing_mut().edit.focused = false;
        self.moved(tx);
    }

    /// Shows what the app needs from this computer.
    fn open_set_up(&mut self, tx: &mut Tx) {
        self.page = Page::SetUp;
        self.writing_mut().edit.focused = false;
        self.moved(tx);
        setup::check(self);
    }

    /// Shows the accounts at services with models, with a way in at `service`.
    fn open_accounts(&mut self, service: Option<&str>, tx: &mut Tx) {
        self.page = Page::Accounts;
        self.writing_mut().edit.focused = false;
        ::tools::accounts::open(self, service);
        self.moved(tx);
    }

    /// Puts `session` on screen.
    fn bring(&mut self, session: String, tx: &mut Tx) {
        self.page = Page::Talk;
        let before = self.writing().directory.clone();
        let left = self.writing_mut();
        left.edit.focused = false;
        left.notice = None;
        self.open = session;
        // The search stays over it, when what was open was deleted.
        let (instead, writes) = (self.keyboard.instead, self.writes() && !::projects::searches(self));
        let writes = writes && !instead;
        self.writing_mut().edit.focused = writes;
        if !self.keyboard.by_itself {
            keyboard::goes_on(self);
        }
        // Whoever goes somewhere writes there next, and not in a chat on the display.
        self.display.keyboard = None;
        let (home, directory) = (self.home().to_owned(), self.writing().directory.clone());
        self.last.insert(home, self.open.clone());
        if directory != before {
            text_box_part::moved(self);
        }
        display::read(self);
        self.ask(Command::Open { session: self.open.clone(), directory });
        // One that is archived or old isn't on the server's list, and may have been deleted since the draft was written.
        if self.writing().has_begun() && self.info().is_none() {
            self.ask(Command::LookUp { session: self.open.clone() });
        }
        self.moved(tx);
        let here = self.talks_in().to_owned();
        if !instead && !::projects::searches(self) && !keyboard::to_card(self, &here, tx) && writes {
            text_box::focus(&self.open, tx);
        }
    }

    /// Lets go of the session `session`, which the harness no longer has. What the person wrote in it and nobody
    /// received moves into a new conversation.
    fn deleted(&mut self, Gone { session, known }: Gone, tx: &mut Tx) {
        let session = &*session;
        let folder = known.as_ref().map(|known| known.folder.clone()).unwrap_or_else(|| self.folder_for(session));
        // It was never on the server, so nobody deleted it.
        let new = known.is_none() && self.text_box.state.draft(session).is_some_and(|draft| self.is_new(draft));
        let comments = display::forget(self, session);
        // Comments that another window left are here before their conversation is opened.
        if !comments.is_empty() && self.text_box.state.draft(session).is_none() {
            self.text_box.state.insert(Draft::new(session.to_owned(), folder.clone()));
        }
        if !comments.is_empty() {
            self.says_still(::display::still_unfinished);
        }
        for comment in comments {
            text_box::insert(self, session, comment, tx);
        }
        pointing::forget(self, session);
        self.last.retain(|_, last| last != session);
        let was = Deleted { name: known.and_then(|known| known.name) };
        let Some(draft) = self.text_box.state.draft(session) else { return };
        // One whose first message was refused never began for the user. Why it was refused is told, and nothing else.
        let began = !new && !draft.never_began();
        let was = began.then_some(was);
        let (mut moved, open) = (draft.moved_to(self.agents.session_id(), folder, was), self.open == session);
        let empty = moved.is_empty();
        // In a thread the person may have written an answer.
        let writes = self.store.family.parent(session).is_none();
        let instead = (!empty || writes && open).then(|| {
            // Otherwise the text box says where the words come from.
            moved.notice = (empty && began).then(|| "The conversation was deleted. This is a new one.".into());
            self.start(moved)
        });
        if open {
            // The rest needs the window, see `leave_deleted`. A thread makes way for the conversation it came from.
            let root = self.store.root(session).to_owned();
            let home = (root != session && self.can_open(&root)).then_some(root);
            let directory = self.writing().directory.clone();
            self.instead = instead.or(home).or_else(|| Some(self.start_draft(directory)));
        } else {
            if keyboard::writes_beside(self, session) {
                self.say_deleted(instead.as_deref());
            }
            self.let_go(session);
        }
    }

    /// Says that the chat on the display in which somebody writes was deleted. `instead` has their words, if there were any.
    fn say_deleted(&mut self, instead: Option<&str>) {
        let kept = instead.map(|new| {
            let name = host::Host::name(self, new);
            let mut short: String = name.chars().take(NAMED).collect();
            if short.len() < name.len() {
                short.truncate(short.trim_end().len());
                short.push('…');
            }
            format!(" Your words there are in \u{201c}{short}\u{201d}.")
        });
        let kept = format!("The chat on the display was deleted.{}", kept.unwrap_or_default());
        let line = if self.writes() { format!("{kept}{GOES_HERE}") } else { kept };
        host::Host::say(self, line);
    }

    /// The folder for the words of a conversation that nobody knows any more: its own when that is in a project, otherwise
    /// the one that the window was started in. It may have been the worktree of a task.
    fn folder_for(&self, session: &str) -> String {
        let commented = || ::display::commented(self).into_iter().find(|(one, _)| one == session)?.1;
        let own = self.directory_of(session).map(str::to_owned).or_else(commented);
        let projects = &self.store.projects;
        own.filter(|own| projects.at(projects.around(own)).is_some()).unwrap_or_else(|| self.directory.clone())
    }

    fn let_go(&mut self, session: &str) {
        self.text_box.state.remove(session);
        self.ask(Command::Close { session: session.to_owned() });
    }

    /// Shows something else when the open conversation was deleted.
    fn leave_deleted(&mut self, tx: &mut Tx) {
        let Some(instead) = self.instead.take() else { return };
        let gone = self.open.clone();
        let in_display = keyboard::is_in_display(self);
        keyboard::surprises(self, tx);
        if self.page != Page::Talk {
            // Nobody looked at it, so its project opens on whatever is the latest there.
            let kept = self.text_box.state.draft(&instead).is_some();
            self.open = if kept { instead } else { self.start_draft(self.writing().directory.clone()) };
        } else {
            // It may have been deleted at the same time.
            let found = self.can_open(&instead);
            let instead = if found { instead } else { self.start_draft(self.writing().directory.clone()) };
            (self.keyboard.instead, self.keyboard.by_itself) = (in_display, true);
            self.open(&instead, tx);
            self.keyboard.by_itself = false;
            if std::mem::take(&mut self.keyboard.instead) {
                keyboard::goes_nowhere(self, tx);
            }
            if self.store.family.parent(&gone).is_some() {
                self.says("This thread was deleted.".into());
            }
        }
        self.let_go(&gone);
    }

    /// Something else is under the pointer now, so a click on its way isn't meant for it.
    fn moved(&mut self, tx: &mut Tx) {
        // It was true where they were.
        self.says_still(|_, line| Some(line.strip_suffix(GOES_HERE).map_or(line.clone(), str::to_owned)));
        if (self.page != Page::Talk || !self.writes()) && !::projects::searches(self) {
            tx.blur();
        }
        tx.instant();
        ::projects::went(self);
        self.entitle(tx);
    }

    fn entitle(&mut self, tx: &mut Tx) {
        let title = self.title();
        if self.titled != title {
            tx.set_title(title.clone());
            self.titled = title;
        }
    }

    /// The window's title. The number in front is how much waits for the user, for whoever sees it in a list of windows.
    pub fn title(&self) -> String {
        let page = match self.page {
            Page::Start => NAME.to_owned(),
            Page::Setup => format!("Environment - {NAME}"),
            Page::SetUp => format!("Set up - {NAME}"),
            Page::Accounts => format!("AI providers - {NAME}"),
            Page::Talk => format!("{} - {NAME}", self.store.projects.name(self.home())),
        };
        match ::projects::waiting(self) {
            0 => page,
            waiting => format!("({waiting}) {page}"),
        }
    }

    /// Shows the conversation or thread that waits for an answer to `request`.
    pub fn open_request(&mut self, request: &str, tx: &mut Tx) {
        let Some(Request { session, directory, .. }) = self.store.request(request).cloned() else { return };
        if let Some(session) = session {
            return self.open(&session, tx);
        }
        let directory = directory.unwrap_or_else(|| self.directory.clone());
        let latest = self.store.all_conversations().into_iter().find(|session| session.directory == directory);
        match latest.map(|session| session.id.clone()) {
            Some(session) => self.open(&session, tx),
            None => self.open_new_in(directory, tx),
        }
        // It belongs to no conversation, so it stands above the text box and not in its place.
        let here = self.here().to_owned();
        ::approvals::open(self, &here, request);
    }

    // What there is to show

    pub fn state(&self, session: &str) -> State {
        self.store.state(session, self.draft(session).as_ref())
    }

    /// What the conversation `root` and its threads are up to together.
    pub fn whole_state(&self, root: &str) -> State {
        self.store.whole_state(root, self.draft(root).as_ref())
    }

    /// Why the tracker isn't there, once that lasts so long that the person is told.
    pub fn tracker_away(&self) -> Option<&str> {
        self.store.records.offline.as_deref().filter(|_| self.tracker_there == Tracked::Missed)
    }

    #[cfg(test)]
    pub fn loses_the_tracker(&mut self, why: &str) {
        self.store.records.offline = Some(why.into());
        self.tracker_there = Tracked::Missed;
    }

    pub fn team_ended(&self) -> bool {
        self.team.as_ref().is_some_and(|team| team.trouble().is_some())
    }

    /// Whether a team started this window, and still runs.
    pub fn has_team(&self) -> bool {
        self.team.is_some() && !self.team_ended()
    }

    /// Whether the team ends once this window is closed. The one that it asks answers at once, or the window waits a moment.
    pub fn ends_the_team(&self) -> bool {
        self.team.as_ref().is_some_and(Team::ends_with_the_window)
    }

    /// Everything to say about the harness and the window as a whole, but for what [`crate::missing`] says.
    pub fn trouble(&self) -> Vec<String> {
        // Everything else that is wrong then comes from that.
        if let Some(ended) = self.team.as_ref().and_then(Team::trouble) {
            return std::iter::once(ended.into()).chain(crash::trouble(self)).collect();
        }
        let delivery = projects::delivery::trouble(self, self.tracker_away().is_some());
        let offline = self.store.offline.iter().filter(|_| !projects::delivery::knows_why(self));
        let harness = offline.chain(&self.store.trouble).cloned();
        harness
            .chain(delivery)
            .chain(self.tools.trouble())
            .chain(crash::trouble(self))
            .chain(self.unwritten())
            .collect()
    }

    /// Says `words` until the person closes them or sends a message. What was said before stays above them.
    pub fn says(&mut self, words: String) {
        self.earlier.retain(|earlier| *earlier != words);
        if let Some(before) = self.problem.replace(words).filter(|before| self.problem.as_ref() != Some(before)) {
            self.earlier.insert(0, before);
            self.earlier.truncate(EARLIER);
        }
    }

    /// Takes back what was said last. What was said before that is the last again.
    pub fn unsays(&mut self) {
        self.problem = if self.earlier.is_empty() { None } else { Some(self.earlier.remove(0)) };
    }

    /// Keeps of all that is said what is `still` so.
    fn says_still(&mut self, still: impl Fn(&App, String) -> Option<String>) {
        let all: Vec<String> = self.problem.take().into_iter().chain(std::mem::take(&mut self.earlier)).collect();
        let mut left = all.into_iter().filter_map(|said| still(self, said));
        let (last, earlier) = (left.next(), left.collect());
        (self.problem, self.earlier) = (last, earlier);
    }

    /// The person closes the message `at`, where 0 is the last one. The next one moves to where that stood, so a second click
    /// at once isn't meant for it.
    pub fn closes(&mut self, at: usize) {
        let now = self.clock();
        if self.closed.is_some_and(|closed| now < closed + ::look::motion::TOO_SOON.as_secs_f64()) {
            return;
        }
        self.closed = Some(now);
        match at.checked_sub(1) {
            None => self.unsays(),
            Some(at) if at < self.earlier.len() => _ = self.earlier.remove(at),
            Some(_) => {}
        }
    }

    /// Why settings and the like aren't kept, for as long as that is so.
    fn unwritten(&self) -> Option<String> {
        let why = self.kept.failed()?;
        Some(format!(
            "What you change in the settings and in the window isn't kept for the next time now. {why}. The app tries again by itself."
        ))
    }

    /// Tries now and then to write what couldn't be written. Returns whether there is something else to say.
    fn write_again(&mut self, tx: &mut Tx) -> bool {
        // The text box tries by itself, and what it said about that isn't so any more.
        let works = text_box::unkept(&self.text_box.state).is_none();
        let before = self.earlier.len() + self.problem.iter().len();
        if works {
            self.says_still(|_, said| Some(said).filter(|said| !said.starts_with(text_box::UNKEPT)));
        }
        let over = self.earlier.len() + self.problem.iter().len() < before;
        let before = self.kept.failed().is_some();
        if before {
            let left = self.writes_again - self.clock();
            if left > 0.0 {
                tx.wake_after(Duration::from_secs_f64(left));
                return over;
            }
            self.kept.again_what_failed();
            self.writes_again = self.clock() + WRITES_AGAIN;
            tx.wake_after(Duration::from_secs_f64(WRITES_AGAIN));
        }
        self.say_mended() || over || before != self.kept.failed().is_some()
    }

    /// Says when a file was broken and had to be put aside.
    fn say_mended(&mut self) -> bool {
        let mended = self.kept.problem.take();
        let any = mended.is_some();
        mended.into_iter().for_each(|mended| self.say(mended));
        any
    }

    /// Everything to say above the text box.
    pub fn chat_trouble(&self) -> Vec<String> {
        let window = self.trouble().into_iter().chain(self.text_box.problem.clone()).chain(display::trouble(self));
        window.chain(self.trouble_in(&self.open)).collect()
    }

    /// The part of that which is about `session` alone. It also stands in a chat on the display.
    pub fn trouble_in(&self, session: &str) -> Vec<String> {
        let draft = self.text_box.state.draft(session);
        // Before the messages are here, the timeline says why they aren't.
        let missing = self.store.talk(session).filter(|talk| talk.loaded).and_then(|talk| talk.problem.clone());
        let written = draft.into_iter().flat_map(|draft| [draft.problem.clone(), draft.notice.clone()]);
        let unanswered = draft.into_iter().flat_map(|draft| {
            self.store.unanswered_in(session, &draft.directory, draft.pick.agent.is_some()).iter().cloned()
        });
        unanswered.chain(missing).chain(written.flatten()).chain(approvals::trouble(self, session)).collect()
    }

    /// Whether the person named the folder that the window was started in. The installed app starts each window in its own
    /// copy, which is no project unless somebody works on it.
    fn names_folder(&self) -> bool {
        !self.by_chance && self.team.is_none()
    }

    /// Puts the projects in order. That waits for the newest conversations: the order stays as it is after that, and a
    /// project with older ones only comes behind the others.
    pub fn arrange(&mut self) {
        if !self.lists.0 || !(self.lists.1 || self.newest) {
            return;
        }
        #[cfg(test)]
        {
            self.arranged += 1;
        }
        // Who starts the app in the folder of a project wants to see it, also one that they took off the list before.
        if std::mem::take(&mut self.starts) && self.names_folder() {
            let around = self.store.projects.around(&self.directory).to_owned();
            projects::bring_back(self, &around);
        }
        let shown = |draft: &&Draft| self.store.session(&draft.session).is_some() || self.is_draft(draft);
        let drafts = self.text_box.state.drafts().filter(shown).map(|draft| self.home_of(draft).to_owned());
        let around = self.store.projects.around(&self.directory).to_owned();
        let drafts = drafts.chain(self.opened.iter().cloned());
        let mut open: HashSet<String> = drafts.collect();
        // Named or not, it is a project once the person opened it here or wrote in it.
        let meant = open.remove(&around) || self.names_folder();
        let mut open: Vec<String> = open.into_iter().collect();
        open.sort_unstable();
        if meant {
            open.insert(0, around);
        }
        self.store.projects.decide(projects::decided(self));
        self.store.arrange(&open);
    }

    /// Tells the harness which latest replies the person has on screen.
    fn mark_viewed(&mut self) {
        // Every app on the server shares what was read, so a window in the background must not say it was.
        if !self.focused {
            return;
        }
        for session in self.chats() {
            let loaded = self.store.talk(&session).is_some_and(|talk| talk.loaded);
            let info = self.store.session(&session).filter(|info| info.parent.is_none() && info.unread());
            let Some(info) = info.filter(|_| loaded && !self.store.works(&session)) else { continue };
            let until = info.idle.expect("an unread reply ended at some time");
            self.ask(Command::Viewed { session, until });
        }
    }

    // What the person does

    /// Asks the harness for something. What that changes at once is in the store right after.
    pub fn ask(&mut self, command: Command) -> Ticket {
        #[cfg(test)]
        let asked = command.clone();
        let ticket = self.agents.send(command.clone());
        if let Command::Rewrite { session, .. } | Command::Order { session, .. } = &command {
            self.requeues.insert(ticket, session.clone());
        }
        let more = self.blind.asked(ticket, &command);
        let more: Vec<Ticket> = more.into_iter().map(|command| self.agents.send(command)).collect();
        self.blind.parts(ticket, more);
        #[cfg(test)]
        self.asked.push((ticket, asked));
        self.take_in();
        // The rest is heard before the next frame.
        self.waker.iter().for_each(|wake| wake());
        ticket
    }
}

impl Host for App {
    fn look(&self) -> &Look {
        &self.look
    }
    fn pages(&self) -> &look::Pages {
        &self.pages
    }
    fn may_begin(&mut self, session: &str, tx: &mut Tx) -> bool {
        ::projects::may_begin(self, session, tx)
    }
    fn starts_as(&self, session: &str) -> Option<String> {
        ::projects::starts_as(self, session, ::text_box::begins_another(self, session))
    }
    fn store(&self) -> &Store {
        &self.store
    }
    fn drafts(&self) -> Vec<types::Draft> {
        self.text_box.state.drafts().map(Draft::summary).collect()
    }
    fn draft(&self, session: &str) -> Option<types::Draft> {
        self.text_box.state.draft(session).map(Draft::summary)
    }
    fn place(&self) -> Place {
        match self.page {
            Page::Start => projects::start_page(self),
            Page::Talk => Place::Session(self.open.clone()),
            Page::Setup => Place::Setup(self.tools.home.clone()),
            Page::SetUp => Place::SetUp,
            Page::Accounts => Place::Accounts(None),
        }
    }
    fn settings(&self) -> &Settings {
        self.kept.settings()
    }
    fn kept(&self, part: &str) -> Option<&Value> {
        self.kept.part(part)
    }
    /// Also right between two frames, such as at a click after nothing was drawn for a while.
    fn clock(&self) -> f64 {
        let (at, since) = self.frame;
        at + since.elapsed().as_secs_f64()
    }
    fn now(&self) -> Time {
        now_ms()
    }
    fn send(&mut self, command: Command) -> Ticket {
        self.ask(command)
    }
    fn save(&mut self, change: types::tracker::Change) -> Ticket {
        let ticket = self.tracker.send(change.clone());
        self.unsaved.sent(ticket, change);
        ticket
    }
    fn change_settings(&mut self, settings: Settings) {
        // What can't be written stands above the text box for as long as that is so, and is tried again.
        self.said |= self.kept.change_settings(settings).is_err();
        self.look = colors(self.kept.settings());
        self.say_mended();
    }
    fn keep(&mut self, part: &str, what: Value) {
        self.said |= self.kept.keep(part, what).is_err();
        self.say_mended();
    }
    fn message_id(&self) -> String {
        self.agents.message_id()
    }
    fn go(&mut self, place: Place, tx: &mut Tx) {
        back::goes(self, &place);
        // Whoever goes to a conversation wants to see it, also in a window with room for the chat or the display only.
        self.projects.canvas_first = false;
        match place {
            Place::Home | Place::Usage | Place::Settings => {
                projects::turn_to(self, place);
                self.open_start(tx);
            }
            Place::Project(home) => self.open_project(&home, tx),
            Place::New(home) => self.open_new(home, tx),
            Place::Afresh(home) => {
                if ::projects::may_begin_afresh(self, &home, tx) {
                    self.open_afresh(home, tx);
                }
            }
            // OpenCode's message view can't be told to scroll to one.
            Place::Session(session) => self.open(&session, tx),
            Place::Message(message) => {
                self.open(&message.session, tx);
                ::conversation::seek(self, &message);
            }
            Place::Request(request) => self.open_request(&request, tx),
            Place::Setup(home) => self.open_setup(home, tx),
            Place::SetUp => self.open_set_up(tx),
            Place::Accounts(service) => self.open_accounts(service.as_deref(), tx),
        }
    }
    fn show(&mut self, item: Item, how: Beside, tx: &mut Tx) {
        display::show(self, item, how, tx);
    }
    /// A thread mostly has no text box. Then it goes where it can be sent, with the thread's name in front.
    fn insert(&mut self, session: &str, insert: Insert, tx: &mut Tx) {
        // What was written in the open one is in the new one already, which comes with the next frame.
        let instead = self.instead.clone().filter(|_| session == self.open);
        let session = instead.as_deref().unwrap_or(session);
        let to = self.takes_words_for(session).to_owned();
        // It may not be known yet. Under the thread it stays in sight at least.
        if to == session || !self.has_draft(&to) {
            return text_box::insert(self, session, insert, tx);
        }
        text_box::insert_about(self, &to, session, insert, tx);
    }
    fn take_out(&mut self, session: &str, inserted: &Insert) {
        let instead = self.instead.clone().filter(|_| session == self.open);
        text_box::take_out(self, instead.as_deref().unwrap_or(session), inserted);
    }
    fn follow(&mut self, session: &str, link: &str, in_file: Option<&str>, other: bool, tx: &mut Tx) {
        display::follow(self, session, link, in_file, other, tx);
    }
    fn say(&mut self, problem: String) {
        self.says(problem);
        self.said = true;
    }
    fn focused_link(&self) -> Option<(&str, &str)> {
        self.keyboard.link()
    }
}

#[cfg(test)]
mod random;
#[cfg(test)]
pub mod tests;
