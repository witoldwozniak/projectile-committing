//! What is open on the phone, and what goes between the harness and the parts. It is much like `crates/app/src/app.rs`,
//! with one session at a time and a connection that comes and goes.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use host::{Beside, Host, Insert, Place};
use look::Look;
use projects::Wanted;
use rune::{KeyEvent, Tx, Waker};
use rune_core::time::Instant;
use serde_json::{Map, Value};
use text_box::Draft;
use types::agents::When;
use types::tracker::{self, Tracker};
use types::{
    Agents, Colors, Command, Deleted, Item, Prompt, Refusal, Settings, State, Store, Ticket, Time, Update, Waits,
};

use crate::known::Known;
use crate::link;

/// Keeps text on the phone by its name.
pub trait Keeper {
    fn read(&self, name: &str) -> Option<String>;
    /// Returns why it can't be kept.
    fn write(&mut self, name: &str, text: &str) -> Result<(), String>;
}

/// Forgets everything with the app, for scenes and tests. A clone is what another tab of the same browser has.
#[derive(Clone, Default)]
pub struct Memory(Rc<RefCell<BTreeMap<String, String>>>);

impl Keeper for Memory {
    fn read(&self, name: &str) -> Option<String> {
        self.0.borrow().get(name).cloned()
    }
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.0.borrow_mut().insert(name.to_owned(), text.to_owned());
        Ok(())
    }
}

/// The question of the program that delivers whether agents that write to each other a lot go on. Phones get no other of its
/// questions (`crates/phone-server/src/questions.rs`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Question {
    pub id: String,
    pub title: String,
    pub text: String,
    /// The conversation to look at.
    pub session: String,
}

/// What became of an answer to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Heard,
    /// Somebody answered it before.
    Late,
    Failed(String),
}

/// What only programs on the computer know, besides OpenCode and the tracker: the window gives each project its color, by
/// which people find it, and the program that delivers asks something.
pub trait Window {
    /// Asks for the colors. `waker` is called when they are there, and never when they can't be had.
    fn ask_for_colors(&mut self, waker: Waker);
    /// What came since: the place of each color in [`Look::tints`], by the project's folder.
    fn colors(&mut self) -> Option<BTreeMap<String, u8>>;
    /// Asks for the questions that are open.
    fn ask_for_questions(&mut self, waker: Waker);
    /// All that are open, when an answer came since. An empty one inside: they can't be had now.
    fn questions(&mut self) -> Option<Option<Vec<Question>>>;
    /// Answers the question `id` with one of [`GO_ON`] and [`STOP`].
    fn answer(&mut self, id: &str, answer: &str, waker: Waker);
    /// What became of the answers since.
    fn answered(&mut self) -> Vec<(String, Outcome)>;
}

pub const GO_ON: &str = "go_on";
pub const STOP: &str = "stop";
/// How often to ask for those questions while the app is open, in seconds. Agents take minutes to write that much.
const ASK_EVERY: f64 = 10.0;

/// The questions as the app knows them.
#[derive(Default)]
struct Asked {
    /// When to ask for them again.
    next: f64,
    /// Whether the last answer had them.
    known: bool,
    open: Vec<String>,
    /// Those that the user answered here. A list that was on its way then still has them.
    answered: Vec<String>,
}

/// Under which names the app keeps things.
const KNOWN: &str = "known";
const PARTS: &str = "parts";
/// How often what was heard is kept, when there was anything. A phone may end the app without a word.
const KEEP_EVERY: f64 = 10.0;
/// How long to wait for the harness to tell of a place, in seconds. A phone that was just unlocked is behind.
const AHEAD: f64 = 10.0;
/// What to say after that about a conversation. Only the harness can say that it is gone.
pub(crate) const NO_ANSWER: &str =
    "The computer hasn't answered about this conversation yet. It opens as soon as it does.";
/// How long to wait before asking again for the color of a project that the window has only just heard of, in seconds.
const GIVES: f64 = 5.0;
/// How often a note that says how long ago something was is drawn again.
const MINUTE: Duration = Duration::from_secs(30);

/// The column that is on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// What waits for the user, and what happened.
    #[default]
    Home,
    Projects,
    Chat,
}

/// What waits for the user, by the names of the notifications that tell of it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Waiting {
    /// What the names begin with of which all are known. The others may wait, although they aren't here.
    pub known: Vec<&'static str>,
    pub waits: Vec<String>,
    /// How much Home lists, also what no notification tells of. The number on the app's icon.
    pub all: usize,
}

pub struct App {
    agents: Box<dyn Agents>,
    tracker: Box<dyn Tracker>,
    keeper: Box<dyn Keeper>,
    /// Whose an attempt in a duel is stays hidden here too, until the user has chosen.
    blind: types::Blind,
    window: Option<Box<dyn Window>>,
    /// When to ask it for the colors, and whether to ask once more when one is missing.
    colors: (Option<f64>, bool),
    questions: Asked,
    /// What both said since the app was opened.
    pub(crate) heard: Store,
    /// What the phone knew before that, shown until the computer has told everything again.
    before: Option<Store>,
    /// When the computer was last heard.
    last: Option<Time>,
    /// Whether the connection was ever there, and whether all conversations were listed.
    connected: bool,
    listed: bool,
    /// Whether the newest conversations are here, which is enough to show projects.
    newest: bool,
    pub(crate) look: Look,
    settings: Settings,
    pages: look::Pages,
    parts: BTreeMap<String, Value>,
    conversation: conversation::State,
    text_box: text_box::State,
    approvals: approvals::State,
    projects: projects::State,
    display: display::State,
    pub(crate) tab: Tab,
    /// The project whose channels are listed.
    project: Option<String>,
    /// The session in the tab with the chat.
    open: Option<String>,
    /// Whether the session's display stands in the place of its chat.
    pub(crate) beside: bool,
    /// Where to go as soon as the harness has told of it, and since when it could have.
    ahead: Option<(Place, Option<f64>)>,
    /// Whether the user was told that the harness doesn't answer about that place.
    told_late: bool,
    /// The harness was asked for the messages of these.
    asked: HashSet<String>,
    /// And, since it last connected, for what can be picked in these folders.
    catalogs: HashSet<String>,
    pub(crate) problem: Option<String>,
    pub(crate) visible: bool,
    /// How much larger than usual everything is drawn, for people who set large text on their phone.
    pub(crate) scale: f32,
    clock: f64,
    /// When that was.
    polled: Instant,
    /// When what was heard was last kept, and whether there was more since.
    kept: (f64, bool),
    refused: u64,
    news: Vec<Update>,
    /// Sessions with words of the user that were deleted, until the words are somewhere else, and what was known of them.
    gone: Vec<(String, Option<text_box::Known>)>,
    waker: Option<Waker>,
}

pub(crate) fn now_ms() -> Time {
    let since = rune_core::time::system_now().duration_since(rune_core::time::UNIX_EPOCH);
    since.expect("the clock is before 1970").as_millis() as Time
}

fn look(settings: &Settings) -> Look {
    match settings.colors {
        Colors::Dark => Look::dark(),
        Colors::Lighter => Look::lighter(),
    }
    .for_touch()
}

impl App {
    /// `page` is the name of this page, and says whether the one with another name is open.
    pub fn new(
        agents: Box<dyn Agents>,
        tracker: Box<dyn Tracker>,
        settings: Settings,
        keeper: Box<dyn Keeper>,
        page: (String, fn(&str) -> bool),
    ) -> App {
        let known = keeper.read(KNOWN).and_then(|text| Known::read(&text));
        let last = known.as_ref().map(|known| known.at);
        let parts = keeper.read(PARTS).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        let mut app = App {
            agents,
            tracker,
            keeper,
            blind: types::Blind::default(),
            window: None,
            colors: (None, false),
            questions: Asked::default(),
            heard: Store::default(),
            before: known.map(Known::store),
            last,
            connected: false,
            listed: false,
            newest: false,
            look: look(&settings),
            settings,
            pages: look::Pages::default(),
            parts,
            conversation: conversation::State::default(),
            text_box: text_box::State::default().in_window(page.0, page.1),
            approvals: approvals::State::default(),
            projects: projects::State::default(),
            display: display::State::default(),
            tab: Tab::Home,
            project: None,
            open: None,
            beside: false,
            ahead: None,
            told_late: false,
            asked: HashSet::new(),
            catalogs: HashSet::new(),
            problem: None,
            visible: true,
            scale: 1.0,
            clock: 0.0,
            polled: Instant::now(),
            kept: (0.0, false),
            refused: u64::MAX,
            news: Vec::new(),
            gone: Vec::new(),
            waker: None,
        };
        // What the last page left behind. First, because in a conversation that is open already it brings no picks along.
        text_box::restore(&mut app);
        app
    }

    /// How much larger than usual to draw everything.
    pub fn enlarge(&mut self, scale: f32) {
        self.scale = scale.clamp(1.0, 2.0);
    }

    /// Without it, the phone gives the projects colors of its own, and has no question of the program that delivers.
    pub fn hear_from(&mut self, window: Box<dyn Window>) {
        self.window = Some(window);
    }

    pub fn connect(&mut self, waker: Waker) {
        self.agents.connect(waker.clone());
        self.agents.send(Command::Attend);
        self.tracker.connect(waker.clone());
        self.projects.attach(waker.clone());
        self.waker = Some(waker);
    }

    pub fn see(&mut self, visible: bool) {
        self.visible = visible;
        if visible {
            self.questions.next = 0.0;
            text_box::restore(self);
        } else {
            // The phone may end the page from now on, without a word.
            text_box::save(self);
            self.keep_known();
        }
    }

    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        (self.clock, self.polled) = (now, Instant::now());
        let mut changed = self.listen(tx);
        changed |= self.arrive(tx);
        self.mark_viewed();
        if self.kept.1 && now - self.kept.0 >= KEEP_EVERY {
            self.keep_known();
        } else if self.kept.1 {
            tx.wake_after(Duration::from_secs_f64(self.kept.0 + KEEP_EVERY - now));
        }
        if self.unreachable().is_some() {
            tx.wake_after(MINUTE);
            changed = true;
        }
        changed |= projects::poll(self, tx) | display::poll(self, tx);
        // After the projects have read what was kept, so that this isn't taken for all of it.
        changed |= self.take_colors(tx);
        changed |= self.take_questions(tx);
        if changed {
            // They tell whether the server can start tasks and write reports. Home offers both without a conversation.
            projects::need_catalogs(self).into_iter().for_each(|directory| self.offer(directory));
        }
        for wanted in projects::wanted_reports(self) {
            self.ask_for_a_report(wanted);
        }
        // A card that came while the phone was locked can't be answered by the touch that wakes it.
        let on_screen = approvals::OnScreen { sessions: self.on_screen(), focused: self.visible };
        let cards = approvals::poll(self, on_screen, tx);
        if !cards.swapped.is_empty() {
            // What was typed or pressed isn't meant for what stands there now.
            tx.blur();
        }
        changed |= cards.changed;
        changed | conversation::poll(self, tx) | text_box::poll(self, tx)
    }

    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        self.tab == Tab::Chat
            && (approvals::key(self, ev, tx)
                || text_box::key(self, ev, tx)
                || conversation::key(self, ev, tx)
                || display::key(self, ev, tx))
            || projects::key(self, ev, tx)
    }

    // What is heard

    fn listen(&mut self, tx: &mut Tx) -> bool {
        self.take_in();
        let news = std::mem::take(&mut self.news);
        let mut changed = !news.is_empty();
        let is_session = |at: usize| matches!(news.get(at), Some(Update::Session(_)));
        for (at, update) in news.iter().enumerate() {
            // The store knows all of them already. There can be thousands in a row, and each looks at all of them.
            let amid = at > 0 && is_session(at - 1) && is_session(at + 1);
            if (self.listed || self.newest) && is_session(at) && !amid {
                self.heard.arrange(&[]);
            }
            // Messages that nobody read come back just before this, and move with the rest.
            if let Update::Gone(session) = update
                && let Some(at) = self.gone.iter().position(|(gone, _)| gone == session)
            {
                let (_, known) = self.gone.remove(at);
                self.move_words(session, known, tx);
            }
            if !projects::shows_itself(self, update) {
                self.hear(update);
            }
            if projects::is_ours(self, update) {
                // Nobody wrote this message, so it doesn't come back into a text box.
                projects::hear(self, update, tx);
                continue;
            }
            conversation::hear(self, update, tx);
            text_box::hear(self, update, tx);
            approvals::hear(self, update, tx);
            projects::hear(self, update, tx);
            display::hear(self, update, tx);
        }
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
            if let tracker::Update::Refused { why, .. } = &update
                && !projects::stops_again(self, &update)
            {
                self.say(why.words().to_owned());
            }
            self.heard.records.apply(update.clone());
            conversation::hear_tracker(self, &update, tx);
            text_box::hear_tracker(self, &update, tx);
            approvals::hear_tracker(self, &update, tx);
            projects::hear_tracker(self, &update, tx);
            display::hear_tracker(self, &update, tx);
        }
        if changed {
            self.note_known();
        }
        self.kept.1 |= changed;
        changed
    }

    fn waker(&self) -> Waker {
        self.waker.clone().unwrap_or_else(|| std::sync::Arc::new(|| {}))
    }

    /// Asks for the questions of the program that delivers when it's time, and passes the user's answers on. Returns whether
    /// something changed.
    fn take_questions(&mut self, tx: &mut Tx) -> bool {
        let (waker, clock) = (self.waker(), self.clock);
        let Some(window) = &mut self.window else { return false };
        if self.visible {
            if clock >= self.questions.next {
                self.questions.next = clock + ASK_EVERY;
                window.ask_for_questions(waker.clone());
            }
            tx.wake_after(Duration::from_secs_f64(self.questions.next - clock));
        }
        let (came, answered) = (window.questions(), window.answered());
        let mut changed = came.is_some() || !answered.is_empty();
        for (id, what) in answered {
            match what {
                Outcome::Heard => {}
                Outcome::Late => self.say("This was answered already.".into()),
                Outcome::Failed(why) => {
                    projects::not_passed_on(self, &id);
                    self.say(why);
                    continue;
                }
            }
            projects::take_back_note(self, &id);
            self.questions.open.retain(|open| *open != id);
            self.questions.answered.push(id);
        }
        if let Some(came) = came {
            self.questions.known = came.is_some();
            // Without an answer they stay as they were: the line above says that the computer isn't there.
            came.into_iter().for_each(|all| self.show_questions(all));
        }
        for chosen in projects::chosen_in_notes(self) {
            changed = true;
            let window = self.window.as_mut().expect("it is there, as above");
            window.answer(&chosen.key, &chosen.choice, waker.clone());
        }
        changed
    }

    fn show_questions(&mut self, mut all: Vec<Question>) {
        all.retain(|question| !self.questions.answered.contains(&question.id));
        let gone = self.questions.open.extract_if(.., |open| !all.iter().any(|question| question.id == *open));
        for id in gone.collect::<Vec<_>>() {
            projects::take_back_note(self, &id);
        }
        for Question { id, title, text, session } in all {
            // One that is there keeps the answer that is on its way.
            if self.questions.open.contains(&id) {
                continue;
            }
            self.questions.open.push(id.clone());
            let choice = |id: &str, label: &str| projects::Choice { id: id.into(), label: label.into() };
            let choices = vec![choice(GO_ON, "Let them continue"), choice(STOP, "Stop them")];
            let opens = Place::Session(session);
            projects::ask_on_home(
                self,
                projects::Note { key: id, title, words: text, mark: look::Mark::Waits, opens, choices },
            );
        }
    }

    /// Asks for the colors of the projects when it's time, and takes them in. Returns whether one changed.
    fn take_colors(&mut self, tx: &mut Tx) -> bool {
        let Some(window) = &mut self.window else { return false };
        let came = window.colors();
        if let Some(colors) = &came {
            let projects = &self.heard.projects;
            let missing = |home: &String| {
                !colors.contains_key(home) && projects.at(home).is_none_or(|project| project.color.is_none())
            };
            if std::mem::take(&mut self.colors.1) && projects.order().iter().any(missing) {
                self.colors.0 = Some(self.clock + GIVES);
            }
        }
        match self.colors.0 {
            Some(at) if at <= self.clock => {
                self.colors.0 = None;
                window.ask_for_colors(self.waker.clone().unwrap_or_else(|| std::sync::Arc::new(|| {})));
            }
            Some(at) => tx.wake_after(Duration::from_secs_f64(at - self.clock)),
            None => {}
        }
        let Some(given) = came.filter(|colors| !colors.is_empty()) else { return false };
        let taken = text_box::TextBoxHost::take(self, projects::kept::PART, |strip| {
            let colors = strip.entry("colors").or_insert_with(|| Value::Object(Map::new()));
            let Value::Object(colors) = colors else { return false };
            let mut changed = false;
            for (home, color) in given {
                changed |= colors.insert(home, color.into()) != Some(color.into());
            }
            changed
        });
        match taken {
            Ok(true) => projects::refresh(self),
            Ok(false) => return false,
            Err(problem) => self.say(problem),
        }
        true
    }

    fn ask_for_colors(&mut self) {
        self.colors = (Some(self.clock), true);
    }

    fn take_in(&mut self) {
        for update in self.agents.poll() {
            // The time of the last word, not of the note that there are no more.
            if !matches!(update, Update::Offline(_) | Update::Refused { .. } | Update::Trouble(_)) {
                self.last = Some(now_ms());
            }
            // One whose first message was refused never was on the server. It stays open, with the words and the reason.
            if let Update::Gone(session) = &update {
                let was_there = self.was_there(session);
                if self.open.as_ref() == Some(session) && !was_there && !self.heard.is_gone(session) {
                    continue;
                }
                let commented = display::commented(self).iter().any(|(commented, _)| commented == session);
                if (was_there && self.text_box.draft(session).is_some()) || commented {
                    // The store lets go of it.
                    self.gone.push((session.clone(), self.known(session)));
                }
            }
            self.blind.hear(update).into_iter().for_each(|update| self.know(update));
        }
    }

    pub(crate) fn know(&mut self, update: Update) {
        self.heard.apply(update.clone());
        self.news.push(update);
    }

    fn ask(&mut self, command: Command) -> Ticket {
        let ticket = self.agents.send(command.clone());
        let more = self.blind.asked(ticket, &command);
        let more = more.into_iter().map(|command| self.agents.send(command)).collect::<Vec<_>>();
        self.blind.parts(ticket, more);
        ticket
    }

    /// Whether the harness had `session` once, as far as the phone knows.
    fn was_there(&self, session: &str) -> bool {
        let before = self.before.as_ref().is_some_and(|before| before.session(session).is_some());
        let begun = self.text_box.draft(session).is_some_and(Draft::has_begun);
        before || begun || self.heard.session(session).is_some()
    }

    /// What has to be known of `session` for the time when it is gone.
    fn known(&self, session: &str) -> Option<text_box::Known> {
        let stores = std::iter::once(&self.heard).chain(&self.before);
        let Some((store, info)) = stores.filter_map(|store| Some((store, store.session(session)?))).next() else {
            return self.text_box.draft(session).and_then(Draft::known).cloned();
        };
        let title = Some(info.title.trim().to_owned()).filter(|title| !title.is_empty());
        let home = store.home(session).unwrap_or(&info.directory);
        // A conversation can work in a folder of its project. A thread's worktree goes with its task.
        let stays = info.parent.is_none() && store.projects.around(&info.directory) == home;
        let folder = if stays { info.directory.clone() } else { home.to_owned() };
        Some(text_box::Known { name: title, folder })
    }

    /// Has the drafts keep that, because a conversation can be deleted while the phone is off.
    fn note_known(&mut self) {
        // Until the projects are known, a worktree looks like one.
        if !self.listed || self.heard.projects.order().is_empty() {
            return;
        }
        let begun = self.text_box.drafts().filter(|draft| draft.has_begun() || !draft.is_empty());
        let sessions: Vec<String> = begun.map(|draft| draft.session.clone()).collect();
        for session in sessions.iter().filter(|session| self.heard.session(session).is_some()) {
            let known = self.known(session).expect("the store has it");
            self.text_box.draft_mut(session).expect("it was just there").know(known);
        }
    }

    /// Moves what the user wrote in `session`, and nobody received, into a new conversation, because the harness no longer
    /// has that one. That goes on in its place when it is open.
    fn move_words(&mut self, session: &str, known: Option<text_box::Known>, tx: &mut Tx) {
        let own = self.text_box.draft(session).map(|draft| draft.directory.clone());
        let commented = || display::commented(self).into_iter().find(|(commented, _)| commented == session)?.1;
        let folder = known.as_ref().map(|known| known.folder.clone()).or(own).or_else(commented);
        let comments = display::forget(self, session);
        if !comments.is_empty() {
            self.problem = self.problem.take().and_then(|problem| display::still_unfinished(self, problem));
        }
        for comment in comments {
            if self.text_box.draft(session).is_none() {
                let folder = folder.clone().unwrap_or_default();
                self.text_box.insert(Draft::new(session.to_owned(), folder));
            }
            text_box::insert(self, session, comment, tx);
        }
        let Some(draft) = self.text_box.draft(session) else { return };
        // One whose first message was refused never began for the user. Why it was refused is told, and nothing else.
        let was = (!draft.never_began()).then(|| Deleted { name: known.and_then(|known| known.name) });
        let folder = folder.unwrap_or_else(|| draft.directory.clone());
        let moved = draft.moved_to(self.agents.session_id(), folder, was);
        if !moved.is_empty() {
            let (new, directory) = (moved.session.clone(), moved.directory.clone());
            self.text_box.insert(moved);
            self.begin(new.clone(), directory);
            if self.awaits(session) {
                self.ahead = Some((Place::Session(new), None));
            } else if self.open.as_deref() == Some(session) {
                (self.open, self.beside) = (Some(new), false);
            }
        }
        self.text_box.remove(session);
    }

    /// Prepares the harness for the new conversation `session` in `directory`. It hears of it with the first message.
    fn begin(&mut self, session: String, directory: String) {
        self.asked.insert(session.clone());
        self.ask(Command::Open { session, directory });
    }

    /// Asks for the open conversation when the harness's list doesn't have it. It can be old, or was deleted while the
    /// phone was off.
    fn look_up_open(&mut self) {
        let Some(open) = self.open.clone().filter(|_| self.listed) else { return };
        if self.heard.session(&open).is_none() && self.was_there(&open) {
            self.send(Command::LookUp { session: open });
        }
    }

    fn hear(&mut self, update: &Update) {
        match update {
            Update::Connected => {
                self.connected = true;
                self.ask_for_colors();
                self.catalogs.clear();
                if let Some(open) = self.open.clone() {
                    self.offer(self.directory(&open));
                }
            }
            Update::Problem(problem) => self.say(problem.clone()),
            Update::Refused { why, .. } => self.say(why.words().to_owned()),
            Update::Projects(_) => {
                self.ask_for_colors();
                self.heard.arrange(&[]);
            }
            Update::NewestSessions => {
                self.newest = true;
                self.heard.arrange(&[]);
            }
            Update::AllSessions => {
                self.listed = true;
                self.heard.arrange(&[]);
                self.look_up_open();
            }
            Update::Gone(session) if self.awaits(session) => {
                self.ahead = None;
                self.say("This conversation isn't there any more.".into());
            }
            Update::Gone(session) if self.open.as_ref() == Some(session) => {
                self.open = None;
                self.beside = false;
                self.say("This conversation or thread was deleted.".into());
            }
            _ => {}
        }
        if self.listed && self.heard.waits != Waits::Unknown {
            self.before = None;
        }
        // The harness has the open session now, so it can be asked for its messages.
        if let Some(open) = self.open.clone() {
            self.ask_for(&open);
        }
    }

    /// Whether the app wants to go to `session` and waits for the harness to tell of it.
    fn awaits(&self, session: &str) -> bool {
        self.ahead.as_ref().is_some_and(|(place, _)| match place {
            Place::Session(wanted) => wanted == session,
            Place::Message(message) => message.session == session,
            _ => false,
        })
    }

    /// Asks the harness for the messages of `session`, once. It has to know the session, or nothing would come.
    fn ask_for(&mut self, session: &str) {
        let Some(info) = self.heard.session(session) else { return };
        if self.asked.insert(session.to_owned()) {
            let directory = info.directory.clone();
            self.send(Command::Open { session: session.to_owned(), directory });
        }
    }

    /// Runs the command that lets the Coordinator write a report, after what it does now.
    fn ask_for_a_report(&mut self, Wanted { home, session }: Wanted) {
        self.ask_for(&session);
        let shortcut = Some(format!("command:{}", projects::REPORT));
        let prompt = Prompt { id: self.agents.message_id(), shortcut, ..Prompt::default() };
        projects::report_asked(self, &home, prompt.id.clone());
        self.send(Command::Send { session, prompt, when: When::Queued });
    }

    /// Asks which models and agents can be picked in `directory`.
    fn offer(&mut self, directory: String) {
        if self.connected && self.catalogs.insert(directory.clone()) {
            self.send(Command::Catalog { directory });
        }
    }

    /// Goes where a notification or the page's address led, once the harness has told of it.
    fn arrive(&mut self, tx: &mut Tx) -> bool {
        let Some((place, since)) = self.ahead.clone() else { return false };
        let here = match &place {
            Place::Session(session) => self.store().session(session).is_some(),
            Place::Message(message) => self.store().session(&message.session).is_some(),
            Place::Request(request) => self.store().request(request).is_some(),
            _ => true,
        };
        let session = match &place {
            Place::Session(session) => Some(session),
            Place::Message(message) => Some(&message.session),
            _ => None,
        };
        // The harness doesn't have a new conversation yet, and would say that it is gone.
        if let Some(draft) = session.filter(|_| !here).and_then(|session| self.text_box.draft(session)) {
            let (session, directory) = (draft.session.clone(), draft.directory.clone());
            self.ahead = None;
            self.bring(session, directory, tx);
            return true;
        }
        if here {
            self.ahead = None;
            self.problem.take_if(|problem| problem == NO_ANSWER);
            let late = since.is_some() && self.told_late;
            let writes = |draft: &Draft| !draft.is_empty();
            if late
                && self.tab == Tab::Chat
                && self.open.as_deref().and_then(|open| self.text_box.draft(open)).is_some_and(writes)
            {
                self.say("The conversation that you wanted to open is there now, under \"Projects\".".into());
            } else {
                self.go(place, tx);
            }
            return true;
        }
        if self.unreachable().is_some() || !self.listed || self.heard.waits != Waits::Known {
            self.ahead = Some((place, None));
            return false;
        }
        if let Some(session) = session.filter(|_| since.is_none()) {
            self.told_late = false;
            // One that is old or archived isn't on the harness's list.
            self.send(Command::LookUp { session: session.clone() });
        }
        let since = since.unwrap_or(self.clock);
        if self.clock - since < AHEAD {
            self.ahead = Some((place, Some(since)));
            tx.wake_after(Duration::from_secs(1));
            return false;
        }
        if session.is_some() {
            // The harness asks its server again. It is told once.
            let new = !std::mem::replace(&mut self.told_late, true);
            self.ahead = Some((place, Some(since)));
            if new {
                self.say(NO_ANSWER.into());
            }
            return new;
        }
        self.ahead = None;
        self.say("This was answered already.".into());
        true
    }

    fn keep_known(&mut self) {
        self.kept = (self.clock, false);
        // Before everything was told, there is less than what was kept.
        let (None, true, Some(at)) = (&self.before, self.listed, self.last) else { return };
        let Some(text) = Known::of(&self.heard, self.open.as_deref(), at).write() else { return };
        // The app works without it. It says so once it is opened without a connection.
        self.keeper.write(KNOWN, &text).unwrap_or(());
    }

    /// Takes in `update` as if the harness had said it.
    pub(crate) fn hear_for_scenes(&mut self, update: Update) {
        self.heard.apply(update);
    }

    // What is open

    /// Opens the place that `address` names, as soon as the harness has told of it.
    pub fn follow_address(&mut self, address: &str) {
        if let Some(place) = link::read(address) {
            self.ahead = Some((place, None));
        }
    }

    /// The address of what is open.
    pub fn address(&self) -> String {
        link::write(&self.ahead.as_ref().map_or_else(|| self.place(), |(place, _)| place.clone()))
    }

    pub(crate) fn session(&self) -> Option<&str> {
        self.open.as_deref()
    }

    pub(crate) fn turn_to(&mut self, tab: Tab, tx: &mut Tx) {
        self.tab = tab;
        self.beside = false;
        // Whoever goes somewhere doesn't wait for another place any more.
        self.ahead = None;
        self.problem.take_if(|problem| problem == NO_ANSWER);
        tx.blur();
    }

    /// Whether a file or something else stands over the app, in the display's dialog.
    fn reads(&self) -> bool {
        display::layer(self).is_some()
    }

    /// The conversation whose chat is on screen, with its folder. There is one at most.
    fn on_screen(&self) -> Vec<(String, String)> {
        let open = self.open.iter().filter(|_| self.tab == Tab::Chat && !self.beside && !self.reads());
        open.map(|open| (open.clone(), self.directory(open))).collect()
    }

    /// Whether `session` takes messages from the user. A thread takes them from its coordinator only.
    pub(crate) fn writes(&self, session: &str) -> bool {
        self.store().family.parent(session).is_none()
    }

    /// The folder that `session` works in, or will.
    pub(crate) fn directory(&self, session: &str) -> String {
        let info = self.store().session(session).map(|info| info.directory.clone());
        info.or_else(|| self.text_box.draft(session).map(|draft| draft.directory.clone())).unwrap_or_default()
    }

    fn bring(&mut self, session: String, directory: String, tx: &mut Tx) {
        if self.text_box.draft(&session).is_none() {
            let mut draft = Draft::new(session.clone(), directory.clone());
            // The harness had it before the user came here. So when it goes, its words say where they were, also when that
            // is heard before the answer to the last message: until then, nothing else says that it ever began. Only a
            // draft that is made now, as in the window on the computer: a new conversation has one already, and is on
            // the harness while its first message is on the way, although it never began when that is refused.
            if self.was_there(&session) {
                draft.begin();
            }
            self.text_box.insert(draft);
        }
        self.offer(directory);
        self.project = self.store().home(&session).map(str::to_owned).or(self.project.take());
        self.open = Some(session.clone());
        self.ask_for(&session);
        self.look_up_open();
        self.turn_to(Tab::Chat, tx);
    }

    fn open_session(&mut self, session: &str, tx: &mut Tx) {
        match self.store().session(session) {
            Some(info) => {
                let directory = info.directory.clone();
                self.bring(session.to_owned(), directory, tx);
            }
            // It is opened once the harness has told of it.
            None => self.ahead = Some((Place::Session(session.to_owned()), None)),
        }
    }

    /// Starts a conversation in the project in the folder `home`. The harness hears of it with its first message.
    /// `afresh`: it takes the place of the project's main channel then.
    fn open_new(&mut self, home: String, afresh: bool, tx: &mut Tx) {
        let blank = |draft: &&Draft| {
            let is_new = self.store().session(&draft.session).is_none();
            is_new && draft.directory == home && draft.is_afresh() == afresh
        };
        let session = self.text_box.drafts().find(blank).map(|draft| draft.session.clone());
        let session = session.unwrap_or_else(|| {
            let session = self.agents.session_id();
            self.begin(session.clone(), home.clone());
            if afresh {
                self.text_box.insert(Draft::new(session.clone(), home.clone()).afresh());
            }
            session
        });
        self.project = Some(home.clone());
        self.bring(session, home, tx);
    }

    fn open_request(&mut self, request: &str, tx: &mut Tx) {
        let Some(request) = self.store().request(request).cloned() else {
            return self.say("This was answered already.".into());
        };
        if let Some(session) = request.session {
            return self.open_session(&session, tx);
        }
        let directory = request.directory.unwrap_or_default();
        let latest = self.store().all_conversations().into_iter().find(|session| session.directory == directory);
        match latest.map(|session| session.id.clone()) {
            Some(session) => self.open_session(&session, tx),
            None => self.open_new(directory, false, tx),
        }
    }

    /// What stands above everything while the computer isn't there.
    pub(crate) fn unreachable(&self) -> Option<String> {
        if self.connected && self.heard.offline.is_none() && self.before.is_none() {
            return None;
        }
        let why = if self.heard.offline.is_some() {
            "No connection to the computer, or the app isn't running there."
        } else {
            "Connecting…"
        };
        let Some(last) = self.last else { return Some(why.to_owned()) };
        let ago = match (now_ms() - last).max(0) / 60_000 {
            0 => "less than a minute ago".to_owned(),
            1 => "a minute ago".to_owned(),
            minutes @ 2..120 => format!("{minutes} minutes ago"),
            minutes @ 120..2880 => format!("{} hours ago", minutes / 60),
            minutes => format!("{} days ago", minutes / 1440),
        };
        Some(format!("{why} This is from {ago}."))
    }

    /// What waits for the user, for the notifications about it. `None` while it isn't known.
    pub fn waiting(&self) -> Option<Waiting> {
        if self.before.is_some() || self.heard.offline.is_some() || self.heard.waits != Waits::Known {
            return None;
        }
        let requests = self.heard.requests().iter().map(|request| format!("request/{}", request.id));
        let mut all = Waiting { known: vec!["request/"], waits: requests.collect(), all: projects::waiting(self) };
        let records = &self.heard.records;
        if records.offline.is_none() && records.iter().next().is_some() {
            let duels = types::blind::waiting(&self.heard).into_iter();
            all.waits.extend(duels.map(|(duel, at)| types::blind::note_name(duel, at)));
            all.known.push("duel/");
            all.waits.extend(self.heard.questions().into_iter().map(|(event, ..)| types::question_name(event)));
            all.known.push("task/");
        }
        if self.questions.known {
            all.waits.extend(self.questions.open.iter().map(|id| format!("talk/{id}")));
            all.known.push("talk/");
        }
        Some(all)
    }

    /// Whether all was listed, and there is no project among it.
    pub(crate) fn has_no_projects(&self) -> bool {
        self.listed && self.before.is_none() && self.store().projects.order().is_empty()
    }

    pub(crate) fn trouble(&self) -> &[String] {
        &self.heard.trouble
    }

    /// What to say above the text box of `session`: why its message came back, why older messages are missing, and why the
    /// display may be out of date.
    pub(crate) fn chat_trouble(&self, session: &str) -> Vec<String> {
        // Before the messages are here, the list of them says why they aren't.
        let missing = self.heard.talk(session).filter(|talk| talk.loaded).and_then(|talk| talk.problem.clone());
        let draft = self.text_box.draft(session);
        let ours = draft.map(|draft| [draft.problem.clone(), draft.notice.clone()]).into_iter().flatten().flatten();
        let picked = draft.is_some_and(|draft| draft.pick.agent.is_some());
        let unanswered = self.heard.unanswered_in(session, &self.directory(session), picked).iter().cloned();
        unanswered.chain(missing).chain(ours).chain(display::trouble(self)).collect()
    }

    /// Tells the harness that the user has the latest reply of the open conversation on screen.
    fn mark_viewed(&mut self) {
        let Some(open) = self.open.clone().filter(|_| self.visible && self.tab == Tab::Chat) else { return };
        let loaded = self.heard.talk(&open).is_some_and(|talk| talk.loaded);
        if self.before.is_some() || !loaded || self.heard.offline.is_some() || self.heard.works(&open) {
            return;
        }
        let info = self.heard.session(&open).filter(|info| info.parent.is_none() && info.unread());
        let Some(until) = info.and_then(|info| info.idle) else { return };
        self.send(Command::Viewed { session: open, until });
    }

    /// Takes in what another tab of the same browser kept since.
    fn read_parts(&mut self) {
        if let Some(parts) = self.keeper.read(PARTS).and_then(|text| serde_json::from_str(&text).ok()) {
            self.parts = parts;
        }
    }

    fn write_parts(&mut self) -> Result<(), String> {
        let text = serde_json::to_string(&self.parts).expect("all keys are text");
        self.keeper.write(PARTS, &text)
    }

    /// Refuses `command` without asking anybody.
    fn refuse(&mut self, command: Command, why: Refusal) -> Ticket {
        self.refused -= 1;
        let ticket = Ticket(self.refused);
        if let Command::Send { session, prompt, .. } = command {
            let (message, text, files, why) = (prompt.id, prompt.text, prompt.files, why.clone());
            self.news.push(Update::NotSent { session, message, text, files, why });
        }
        self.news.push(Update::Refused { ticket, why });
        ticket
    }
}

const NO_TERMINALS: &str = "Terminals can't be used from the phone. Do it on the computer.";

/// Why the phone doesn't do it at all. The program on the computer refuses these calls too (`crates/phone-server`).
fn never(command: &Command) -> Option<&'static str> {
    match command {
        // It would ask the programs' makers, and the page loads nothing from elsewhere.
        Command::Versions => Some("New versions are looked for on the computer."),
        Command::Rewind { .. } | Command::UndoRewind { .. } => {
            Some("Going back in a conversation can change files. Do it on the computer.")
        }
        Command::StartGit { .. } => Some("Git can't be started from the phone. Do it on the computer."),
        Command::Write { .. } => Some("Files can't be changed from the phone. Do it on the computer."),
        Command::StartTerminal { .. } | Command::EndTerminal { .. } | Command::Running => Some(NO_TERMINALS),
        Command::Display { method, .. } if ["discard", "delete", "rename", "folder"].contains(&&**method) => {
            Some("Files can't be changed from the phone. Do it on the computer.")
        }
        Command::Display { method, input, .. } if method == "show" => match input["item"]["kind"].as_str() {
            Some("web") => Some("The browser on the display can't be used from the phone. Do it on the computer."),
            Some("terminal") => Some(NO_TERMINALS),
            _ => None,
        },
        _ => None,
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
        self.before.as_ref().unwrap_or(&self.heard)
    }
    fn drafts(&self) -> Vec<types::Draft> {
        self.text_box.drafts().map(Draft::summary).collect()
    }
    fn settings(&self) -> &Settings {
        &self.settings
    }
    fn kept(&self, part: &str) -> Option<&Value> {
        self.parts.get(part)
    }
    fn place(&self) -> Place {
        // Without a choice, the channels are those of the project that was last used.
        let project = self.project.as_ref().or_else(|| self.store().projects.order().first());
        match (self.tab, &self.open, project) {
            (Tab::Chat, Some(session), _) => Place::Session(session.clone()),
            (Tab::Projects, _, Some(project)) => Place::Project(project.clone()),
            _ => projects::page(self),
        }
    }
    fn clock(&self) -> f64 {
        // While nothing moves no frame is drawn, and then a finger comes from nowhere.
        self.clock + self.polled.elapsed().as_secs_f64()
    }
    fn now(&self) -> Time {
        now_ms()
    }
    fn send(&mut self, command: Command) -> Ticket {
        // Without a connection the adapter knows less than what is on screen, and would answer for things it never saw.
        let reads = matches!(
            command,
            Command::Open { .. } | Command::LookUp { .. } | Command::Close { .. } | Command::Catalog { .. }
        );
        let ticket = if let Command::GoOnAfterRestart(_) = command {
            // The programs on the computer see to it. What the phone knows of the settings can be old, and an old one
            // would stop or start work there.
            self.refused -= 1;
            self.news.push(Update::Done(Ticket(self.refused)));
            Ticket(self.refused)
        } else if let Some(why) = never(&command) {
            self.refuse(command, Refusal::NotSupported(why.into()))
        } else if self.before.is_some() && !reads {
            let why = "There is no connection to the computer yet. Try again when it is back.";
            self.refuse(command, Refusal::Failed(why.into()))
        } else {
            self.ask(command)
        };
        self.take_in();
        // The rest is heard before the next frame.
        self.waker.iter().for_each(|wake| wake());
        ticket
    }
    fn save(&mut self, change: tracker::Change) -> Ticket {
        self.tracker.send(change)
    }
    fn change_settings(&mut self, _: Settings) {
        self.say("The settings are changed on the computer.".into());
    }
    fn keep(&mut self, part: &str, what: Value) {
        self.read_parts();
        self.parts.insert(part.to_owned(), what);
        if let Err(problem) = self.write_parts() {
            self.say(problem);
        }
    }
    fn message_id(&self) -> String {
        self.agents.message_id()
    }
    fn go(&mut self, place: Place, tx: &mut Tx) {
        match place {
            Place::Home | Place::Usage | Place::Settings => {
                projects::turn_to(self, place);
                self.turn_to(Tab::Home, tx);
            }
            Place::Project(home) => {
                self.project = Some(home);
                self.turn_to(Tab::Projects, tx);
            }
            Place::New(home) => self.open_new(home, false, tx),
            Place::Afresh(home) => {
                if projects::may_begin_afresh(self, &home, tx) {
                    self.open_new(home, true, tx);
                }
            }
            Place::Session(session) => self.open_session(&session, tx),
            Place::Message(message) if self.store().session(&message.session).is_none() => {
                self.ahead = Some((Place::Message(message), None));
            }
            Place::Message(message) => {
                self.open_session(&message.session, tx);
                conversation::seek(self, &message);
            }
            Place::Request(request) => self.open_request(&request, tx),
            Place::Setup(_) => self.say("The page \"Environment\" is only on the computer.".into()),
            Place::SetUp => self.say("What the app needs is set up on the computer.".into()),
            Place::Accounts(_) => {
                self.say("AI providers are connected on the computer, on the page \"AI providers\".".into())
            }
        }
    }
    fn show(&mut self, item: Item, how: Beside, tx: &mut Tx) {
        match item {
            Item::Chat { session } => self.open_session(&session, tx),
            Item::Terminal { .. } => self.say("Terminals stay on the computer.".into()),
            Item::Web { address, .. } => display::DisplayHost::open_outside(self, &address, tx),
            item => {
                let Some(open) = self.open.clone() else { return };
                display::show(self, &open, item, how, tx);
            }
        }
    }
    fn insert(&mut self, session: &str, insert: Insert, tx: &mut Tx) {
        text_box::insert(self, session, insert, tx);
    }
    fn take_out(&mut self, session: &str, inserted: &Insert) {
        text_box::take_out(self, session, inserted);
    }
    fn follow(&mut self, session: &str, link: &str, in_file: Option<&str>, other: bool, tx: &mut Tx) {
        display::follow(self, session, link, in_file, other, tx);
    }
    fn say(&mut self, problem: String) {
        self.problem = Some(problem);
    }
}

impl conversation::ConversationHost for App {
    fn conversation(&self) -> &conversation::State {
        &self.conversation
    }
    fn conversation_mut(&mut self) -> &mut conversation::State {
        &mut self.conversation
    }
    fn waker(&self) -> Waker {
        text_box::TextBoxHost::waker(self)
    }
    fn tab_name(&self, item: &Item) -> String {
        display::name_of(item)
    }
    fn has_tab(&self, session: &str, item: &Item) -> bool {
        // The phone knows a display only once the user looked at it.
        let name = display::name_of(item);
        let canvas = self.display.canvases.get(session);
        canvas.is_some_and(|canvas| canvas.tabs().any(|tab| display::name_of(&tab.item) == name))
    }
}

impl text_box::TextBoxHost for App {
    fn show_large(&mut self, session: &str, at: usize, tx: &mut Tx) {
        display::show_drafted(self, session, at, tx);
    }
    fn knows_all(&self) -> bool {
        self.listed
    }
    fn text_box(&self) -> &text_box::State {
        &self.text_box
    }
    fn text_box_mut(&mut self) -> &mut text_box::State {
        &mut self.text_box
    }
    fn waker(&self) -> Waker {
        self.waker.clone().unwrap_or_else(|| std::sync::Arc::new(|| {}))
    }
    fn take<T>(&mut self, part: &str, change: impl FnOnce(&mut Map<String, Value>) -> T) -> Result<T, String> {
        // No other tab runs between the two, because the browser's storage is read and written at once.
        self.read_parts();
        let before = self.parts.get(part).cloned();
        let mut entries = match before.clone() {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(entries)) => entries,
            Some(_) => return Err(format!("What the phone kept for \"{part}\" can't be read.")),
        };
        let taken = change(&mut entries);
        let after = Value::Object(entries);
        if before.as_ref() == Some(&after) {
            return Ok(taken);
        }
        self.parts.insert(part.to_owned(), after);
        if let Err(problem) = self.write_parts() {
            match before {
                Some(before) => self.parts.insert(part.to_owned(), before),
                None => self.parts.remove(part),
            };
            return Err(problem);
        }
        Ok(taken)
    }
    fn sent(&mut self, session: &str, message: &str, from_field: bool, _: &mut Tx) {
        // When one goes out that waited, nobody did anything just now, so an error stays and nothing moves.
        if from_field {
            self.problem = None;
            // It flies to its place, and the messages scroll to their end.
            conversation::sent(self, session, message, &format!("text-box-{session}/prompt"));
        }
    }
}

impl approvals::ApprovalsHost for App {
    fn approvals(&self) -> &approvals::State {
        &self.approvals
    }
    fn approvals_mut(&mut self) -> &mut approvals::State {
        &mut self.approvals
    }
}

impl projects::ProjectsHost for App {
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
        &self.projects
    }
    fn projects_mut(&mut self) -> &mut projects::State {
        &mut self.projects
    }
    fn focused(&self) -> bool {
        self.visible
    }
    fn open_chats(&self) -> Vec<String> {
        // It stays behind the tab "Chat".
        self.open.iter().cloned().collect()
    }
    fn listed(&self) -> bool {
        self.listed
    }
    fn begins_here(&self) -> bool {
        false
    }
    fn same_folders(&self) -> bool {
        // The folders are the computer's, and the phone can't pick one of those.
        false
    }
    fn open_duel(&mut self, _: &str, _: &mut Tx) {
        self.say("A duel is compared and decided on the computer.".into());
    }
    fn leads(&self, session: &str) -> Option<bool> {
        text_box::leads(self, session)
    }
    fn arrange(&mut self) {
        self.heard.projects.decide(projects::decided(self));
        self.heard.arrange(&[]);
    }
    fn folder_moved(&mut self, _: &str, _: &str, _: bool) {
        unreachable!("the menu offers it only beside the harness");
    }
    fn take_picture(&mut self, _: &str, _: Option<&std::path::Path>) {
        unreachable!("the menu offers it only beside the harness");
    }
    fn written_in(&self, home: &str) -> Vec<&str> {
        let new = |draft: &&Draft| self.store().session(&draft.session).is_none() && draft.summary().words.is_some();
        let here = |draft: &&Draft| self.store().projects.around(&draft.directory) == home;
        let mut found: Vec<&str> =
            self.text_box.drafts().filter(new).filter(here).map(|draft| &*draft.session).collect();
        // A later one's id comes first in the alphabet.
        found.sort_unstable();
        found
    }
    fn folder(&self, session: &str) -> Option<&str> {
        self.text_box.draft(session).map(|draft| &*draft.directory)
    }
    fn state(&self, session: &str) -> State {
        self.store().state(session, self.draft(session).as_ref())
    }
    fn whole_state(&self, root: &str) -> State {
        self.store().whole_state(root, self.draft(root).as_ref())
    }
    fn again(&mut self) -> Option<Value> {
        self.read_parts();
        self.parts.get(projects::PART).cloned()
    }
    fn commands(&self, _: &str) -> Vec<projects::Offered> {
        // They are for the palette, which opens with a key. On the phone they are behind the "/" of the text box.
        Vec::new()
    }
    fn run_command(&mut self, _: &str, _: &str, _: &mut Tx) {
        unreachable!("none is offered");
    }
}

impl display::DisplayHost for App {
    fn display(&self) -> &display::State {
        &self.display
    }
    fn display_mut(&mut self) -> &mut display::State {
        &mut self.display
    }
    fn waker(&self) -> Waker {
        self.waker.clone().unwrap_or_else(|| std::sync::Arc::new(|| {}))
    }
    fn here(&self) -> Option<String> {
        // What stands on the display is read only when the user looks at it, because a phone may pay for each byte.
        self.open.clone().filter(|_| self.tab == Tab::Chat && (self.beside || self.reads()))
    }
    fn directory(&self, session: &str) -> Option<String> {
        Some(App::directory(self, session)).filter(|directory| !directory.is_empty())
    }
    fn bring_forward(&mut self) {
        self.beside = true;
    }
    fn drafted(&self, session: &str) -> Vec<&types::Attachment> {
        text_box::drafted(self, session)
    }
    fn writes(&self) -> bool {
        false
    }
    fn window(&self) -> Option<[f32; 2]> {
        // Nobody marks things on a picture of the phone, so nothing has to be written down for that.
        None
    }
    fn covered(&self) -> bool {
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn terminal(&self, _: &str, _: display::TerminalConfig) -> Result<display::TerminalSession, String> {
        Err(NO_TERMINALS.into())
    }
}
