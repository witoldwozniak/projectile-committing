//! The whole window: which conversation is open, everything heard from the server, and what is asked of it.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use opencode_feature_files::watch;
use opencode_kit::async_task::{AsyncQueue, spawn_boxed_after};
use opencode_kit::client::{self, Incoming, Request, Server, Write};
use opencode_kit::model::{Pending, SessionInfo, SessionOutcome, parse_form, parse_permission};
use opencode_kit::wire_error::WireError;
use opencode_pickers::{PickerCatalog, PickerHost, Pickers, same_model};
use opencode_ui::popup::Popup;
use project_icon::Icons;
use rune::{TextEdit, Tx, Waker};
use rune_knobs::Knobs;
use session_view::ViewState;
use session_view::dock::Dock;

use crate::canvas::{self, Answer, Ask, Canvases, Question};
use crate::catalog::Catalog;
use crate::chat::{Chat, plain};
use crate::family::Family;
use crate::files::Files;
use crate::flights::Flights;
use crate::hosts::running;
use crate::launch::{Conversation, Launch, address};
use crate::projects::Projects;
use crate::requests::{GLOBAL, Requests};
use crate::runs::Runs;
use crate::sessions::Sessions;

/// How long to wait before asking the server again for something it didn't answer.
const ASK_AGAIN: Duration = Duration::from_secs(3);
/// A click this soon after an approval appeared was meant for what stood there before it.
const TOO_SOON: Duration = Duration::from_millis(400);
/// How long a question about a session can be on its way. The client gives up on one sooner, but doesn't say so.
const LOOKUP: Duration = Duration::from_secs(20);

/// How much of the window the canvas gets until the person moves the divider.
pub const CANVAS_SHARE: f32 = 0.66;

/// The queues of OpenCode's client: reads and writes go out, everything else comes back through `inbox`.
struct Link {
    reads: AsyncQueue<Request>,
    writes: AsyncQueue<Write>,
    inbox: Receiver<Incoming>,
    /// What is asked of the canvas plugin, and its answers.
    canvas: AsyncQueue<Question>,
    canvas_inbox: Receiver<Answer>,
    waker: Waker,
}

/// What fills the window beside the taskbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Start,
    Talk,
}

/// A list the start screen is made of. Each is asked for again until the server answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum List {
    Projects,
    Conversations,
    Running,
}

/// What a conversation or a thread is up to, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Waits,
    /// A message the person sent from it didn't get to the server.
    Unsent,
    Works,
    Failed,
    NewReply,
    /// The person started writing, and the server hasn't heard of it.
    Draft,
    Idle,
}

pub struct App {
    pub knobs: Knobs,
    pub clock: f64,
    pub view: ViewState,
    pub popup: Popup<App>,
    pub pickers: Pickers,
    pub dock: Dock,
    pub icons: Icons,
    pub page: Page,
    pub canvases: Canvases,
    pub files: Files,
    /// The canvas's share of the room it has with the chat.
    pub canvas_share: f32,
    /// Whether a window too narrow for both shows the canvas instead of the chat.
    pub canvas_first: bool,
    /// Every conversation that was opened, by its session.
    chats: HashMap<String, Chat>,
    /// The session of the one that's on screen, or was last.
    open: String,
    /// The session that was last open in each project, by the project's folder.
    last: HashMap<String, String>,
    pub requests: Requests,
    pub family: Family,
    pub sessions: Sessions,
    pub projects: Projects,
    runs: Runs,
    /// The folder the window was started in. Its project is always shown.
    directory: String,
    /// Why nothing arrives from the server right now.
    pub offline: Option<String>,
    /// The last thing that went wrong outside a conversation.
    pub problem: Option<String>,
    /// Why the agents and models on offer may be out of date.
    catalog_problem: Option<String>,
    /// Why an approval or a question may be missing. It's asked for again until the server answers.
    read_problem: Option<String>,
    /// The lists that were read at least once.
    read: HashSet<List>,
    /// Why a list may be out of date.
    unlisted: HashMap<List, String>,
    /// Sessions the server was asked about and hasn't answered for, and when.
    looked_up: HashMap<String, Instant>,
    /// Those that changed since they were asked about.
    changed_since: HashSet<String>,
    /// Conversations whose threads were asked for and haven't arrived, and when.
    threads_asked: HashMap<String, Instant>,
    /// Those whose threads the server didn't answer for in time.
    threads_late: HashSet<String>,
    /// Lists on their way.
    lists: Flights<List>,
    /// Conversations whose messages are on their way.
    pages: Flights<String>,
    /// Sessions, each with its directory, whose requests couldn't be read.
    unread: HashSet<(String, String)>,
    /// Those that were asked for and haven't arrived.
    asking: HashSet<(String, String)>,
    /// The directories whose requests without a conversation were read since the connection was made. Events keep them
    /// current after that.
    asked_in: HashSet<String>,
    /// What ran and waited when the window opened was read.
    waits_known: bool,
    /// Up to when the person has read each conversation, as far as the server was told.
    viewed: HashMap<String, i64>,
    /// The person can see the window. The system says so when it changes.
    pub focused: bool,
    /// What to show in place of the open conversation, which was deleted.
    instead: Option<String>,
    /// Rings when it's time to ask again. One is set at a time.
    alarm: (Sender<()>, Receiver<()>),
    alarm_set: bool,
    /// What stood in the text box's place at the last frame, and since when.
    face: Option<String>,
    face_since: Option<Instant>,
    catalog: Catalog,
    /// The agents and models on offer in the directories that aren't open.
    catalogs: HashMap<String, PickerCatalog>,
    server: Server,
    link: Option<Link>,
}

pub fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.expect("the clock is before 1970").as_millis() as i64
}

/// The session and directory whose list `request` is on. Only the list of requests that no conversation made has a
/// directory.
fn place(request: &Pending) -> (String, String) {
    let directory = if request.session() == GLOBAL { request.directory() } else { None };
    (request.session().to_owned(), directory.unwrap_or("").to_owned())
}

impl App {
    pub fn new(launch: Launch) -> App {
        let (mut sessions, mut family) = (Sessions::default(), Family::default());
        let page = if launch.start { Page::Start } else { Page::Talk };
        let id = match launch.conversation {
            Conversation::Open(info) => {
                let id = info.id.to_string();
                family.learn(&id, info.parent.as_deref());
                sessions.arrived(*info);
                id
            }
            Conversation::New { id } => id,
        };
        let mut chat = Chat::new(id.clone(), launch.directory.clone(), sessions.get(&id).is_some());
        chat.edit.focused = page == Page::Talk;
        App {
            knobs: Knobs::default(),
            clock: 0.0,
            view: ViewState::default(),
            popup: Popup::default(),
            pickers: Pickers::default(),
            dock: Dock::default(),
            icons: Icons::default(),
            page,
            canvases: Canvases::default(),
            files: Files::default(),
            canvas_share: CANVAS_SHARE,
            canvas_first: false,
            chats: HashMap::from([(id.clone(), chat)]),
            open: id,
            last: HashMap::new(),
            requests: Requests::default(),
            family,
            sessions,
            projects: Projects::default(),
            runs: Runs::default(),
            directory: launch.directory,
            offline: None,
            problem: None,
            catalog_problem: None,
            read_problem: None,
            read: HashSet::new(),
            unlisted: HashMap::new(),
            looked_up: HashMap::new(),
            changed_since: HashSet::new(),
            threads_asked: HashMap::new(),
            threads_late: HashSet::new(),
            lists: Flights::default(),
            pages: Flights::default(),
            unread: HashSet::new(),
            asking: HashSet::new(),
            asked_in: HashSet::new(),
            waits_known: false,
            viewed: HashMap::new(),
            focused: false,
            instead: None,
            alarm: channel(),
            alarm_set: false,
            face: None,
            face_since: None,
            catalog: Catalog::default(),
            catalogs: HashMap::new(),
            server: launch.server,
            link: None,
        }
    }

    pub fn connect(&mut self, waker: Waker) {
        let (reads, writes, inbox) = client::connect(self.server.clone(), waker.clone());
        let (canvas, canvas_inbox) = canvas::connect(self.server.clone(), waker.clone());
        self.attach(Link { reads, writes, inbox, canvas, canvas_inbox, waker });
    }

    /// Nothing is read yet: that waits until the server's events come in (`Incoming::Opened`), so that nothing falls
    /// in between.
    fn attach(&mut self, link: Link) {
        self.catalog.set_waker(link.waker.clone());
        self.view.setup(link.waker.clone(), false);
        self.icons.set_waker(link.waker.clone());
        self.files.pane.set_waker(link.waker.clone());
        self.link = Some(link);
    }

    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.clock = now;
        let arrived: Vec<Incoming> = self.link().inbox.try_iter().collect();
        let mut changed = !arrived.is_empty() | self.icons.take_found();
        arrived.into_iter().for_each(|message| self.take(message));
        self.leave_deleted(tx);
        changed |= self.poll_canvas(tx);
        let directory = &self.chats[&self.open].directory;
        if let Some(loaded) = self.catalog.poll(&mut self.pickers, directory) {
            changed = true;
            self.catalog_problem = loaded.err();
        }
        if self.alarm.1.try_iter().count() > 0 {
            self.alarm_set = false;
            self.ask_again();
        }
        if self.outstanding() {
            self.set_alarm();
        }
        self.mark_viewed();
        changed | self.poll_dock(tx)
    }

    /// Swaps the text box for the request that waits, and back.
    fn poll_dock(&mut self, tx: &mut Tx) -> bool {
        if self.page == Page::Start {
            return false;
        }
        let changed =
            session_view::dock::permission::sync(self) | session_view::dock::question::poll(self, self.clock, tx);
        let face = session_view::dock::shown(self);
        if face == self.face {
            return changed;
        }
        self.face = face;
        self.face_since = Some(Instant::now());
        opencode_ui::popup::dismiss(self, tx);
        session_view::dock::morph(self, tx);
        // It gives the keyboard back to the text box, and a thread has none.
        let writes = self.writes();
        self.chat_mut().edit.focused &= writes;
        true
    }

    /// Whether what stands in the text box's place has been there long enough to be read before it was clicked.
    pub fn face_settled(&self) -> bool {
        self.face_since.is_none_or(|since| since.elapsed() >= TOO_SOON)
    }

    /// Takes in what the canvas plugin answered, and tells it about a divider that came to rest.
    fn poll_canvas(&mut self, tx: &mut Tx) -> bool {
        let answers: Vec<Answer> = self.link().canvas_inbox.try_iter().collect();
        let mut changed = !answers.is_empty();
        for answer in answers {
            if let Some(problem) = self.canvases.answered(answer) {
                self.problem = Some(problem);
            }
        }
        match self.canvases.rested(Instant::now()) {
            Ok(question) => question.into_iter().for_each(|question| self.put_to_canvas(question)),
            Err(left) => tx.wake_after(left),
        }
        changed |= self.place_files(tx);
        changed |= opencode_feature_files::poll_files(self, tx);
        self.aim_files(tx);
        changed
    }

    fn link(&self) -> &Link {
        self.link.as_ref().expect("connected in setup")
    }

    pub fn read(&self, request: Request) {
        self.link().reads.send(request).expect("the client stopped");
    }

    pub fn write(&self, write: Write) {
        self.link().writes.send(write).expect("the client stopped");
    }

    fn put_to_canvas(&self, question: Question) {
        self.link().canvas.send(question).expect("the canvas's client stopped");
    }

    pub fn waker(&self) -> Waker {
        self.link().waker.clone()
    }

    pub fn server(&self) -> &Server {
        &self.server
    }

    // The canvas

    /// Asks for the open canvas, unless it's here or on its way.
    pub fn read_canvas(&mut self) {
        let chat = &self.chats[&self.open];
        if let Some(question) = self.canvases.read(&chat.id, &chat.directory) {
            self.put_to_canvas(question);
        }
    }

    pub fn ask_canvas(&mut self, session: &str, ask: Ask) {
        let directory = &self.chats[session].directory;
        self.put_to_canvas(self.canvases.ask(session, directory, ask));
    }

    pub fn move_divider(&mut self, split: &str, ratio: f32, tx: &mut Tx) {
        let chat = &self.chats[&self.open];
        let before = self.canvases.move_divider(&chat.id, &chat.directory, split, ratio, Instant::now());
        before.into_iter().for_each(|question| self.put_to_canvas(question));
        tx.instant();
    }

    // What is open

    pub fn chat(&self) -> &Chat {
        &self.chats[&self.open]
    }

    pub fn chat_mut(&mut self) -> &mut Chat {
        self.chats.get_mut(&self.open).expect("the open conversation")
    }

    pub fn chat_of(&self, session: &str) -> Option<&Chat> {
        self.chats.get(session)
    }

    /// The open conversation as the server last described it. `None` until its first message created it.
    pub fn info(&self) -> Option<&SessionInfo> {
        self.sessions.get(&self.open)
    }

    /// The folder of the open conversation's project.
    pub fn home(&self) -> &str {
        self.home_of(self.chat())
    }

    fn home_of<'a>(&'a self, chat: &'a Chat) -> &'a str {
        match self.sessions.get(&chat.id) {
            Some(info) => self.projects.home(info),
            None => self.projects.around(&chat.directory),
        }
    }

    /// Shows the conversation or thread `session`, as it was left. Says so when it can't: it may have been deleted since
    /// the person last saw it, and an agent can name a thread that the server hasn't described yet.
    pub fn open(&mut self, session: &str, tx: &mut Tx) {
        if !self.chats.contains_key(session) {
            let Some(info) = self.sessions.get(session) else {
                self.problem = Some(if self.sessions.is_gone(session) {
                    "This conversation or thread was deleted.".into()
                } else {
                    "This conversation or thread is still loading. Try again in a moment.".into()
                });
                self.refresh(session);
                return;
            };
            let mut chat = Chat::new(session.to_owned(), info.directory.to_string(), true);
            chat.listen(true);
            self.chats.insert(session.to_owned(), chat);
            self.reload(session);
        }
        self.show(session.to_owned(), tx);
    }

    /// Whether the open conversation takes messages from the person. A thread takes them from its coordinator only.
    pub fn writes(&self) -> bool {
        self.family.parent(&self.open).is_none()
    }

    /// Starts a conversation in the project in the folder `home`. The server hears of it with its first message.
    pub fn open_new(&mut self, home: String, tx: &mut Tx) {
        let blank = self.blank(|chat| self.home_of(chat) == home);
        self.open_blank(blank, home, tx);
    }

    /// Starts a conversation in `directory` itself, not elsewhere in its project.
    fn open_new_in(&mut self, directory: String, tx: &mut Tx) {
        let blank = self.blank(|chat| chat.directory == directory);
        self.open_blank(blank, directory, tx);
    }

    /// One that nothing was sent from yet is as good as new, and may hold text. One with a message that wasn't sent
    /// isn't: the person asked for another.
    fn blank(&self, fits: impl Fn(&Chat) -> bool) -> Option<String> {
        let blank = self.chats.values().filter(|chat| self.is_blank(chat) && !chat.unsent() && fits(chat));
        blank.map(|chat| &chat.id).min().cloned()
    }

    fn open_blank(&mut self, blank: Option<String>, directory: String, tx: &mut Tx) {
        let id = blank.unwrap_or_else(|| self.start_chat(directory));
        self.show(id, tx);
    }

    /// Makes room for a new conversation. Returns the id it will have.
    fn start_chat(&mut self, directory: String) -> String {
        let chat = Chat::new(client::session_id(), directory, false);
        let id = chat.id.clone();
        self.chats.insert(id.clone(), chat);
        id
    }

    fn is_blank(&self, chat: &Chat) -> bool {
        self.sessions.get(&chat.id).is_none() && chat.talk.messages.is_empty()
    }

    /// The conversations of the project in the folder `home` that the server hasn't heard of and that hold something
    /// the person wrote, the latest first.
    pub fn drafts(&self, home: &str) -> Vec<&Chat> {
        let mut found: Vec<&Chat> =
            self.chats.values().filter(|chat| self.is_draft(chat) && self.home_of(chat) == home).collect();
        // A later one's id comes first in the alphabet.
        found.sort_by_key(|chat| &chat.id);
        found
    }

    fn is_draft(&self, chat: &Chat) -> bool {
        self.sessions.get(&chat.id).is_none() && chat.first_words().is_some()
    }

    /// Shows a project: the conversation that was last open in it, otherwise its latest one, otherwise a new one.
    pub fn open_project(&mut self, home: &str, tx: &mut Tx) {
        let last = self.last.get(home).filter(|id| self.can_open(id));
        match last.cloned().or_else(|| self.conversations(home).first().map(|info| info.id.to_string())) {
            Some(session) => self.open(&session, tx),
            None => self.open_new(home.to_owned(), tx),
        }
    }

    pub fn can_open(&self, session: &str) -> bool {
        self.chats.contains_key(session) || self.sessions.get(session).is_some()
    }

    pub fn open_start(&mut self, tx: &mut Tx) {
        self.page = Page::Start;
        self.chat_mut().edit.focused = false;
        self.face = None;
        self.moved(tx);
    }

    fn show(&mut self, session: String, tx: &mut Tx) {
        self.page = Page::Talk;
        let before = self.chat().directory.clone();
        let left = self.chat_mut();
        left.edit.focused = false;
        left.notice = None;
        self.open = session;
        let writes = self.writes();
        self.chat_mut().edit.focused = writes;
        let (home, directory) = (self.home().to_owned(), self.chat().directory.clone());
        self.last.insert(home, self.open.clone());
        if directory != before {
            // What was on offer elsewhere may not exist here.
            let here = self.catalogs.remove(&directory).unwrap_or_default();
            self.catalogs.insert(before, std::mem::replace(&mut *self.pickers.catalog, here));
            self.catalog_problem = None;
            self.load_catalog();
        }
        self.read_canvas();
        self.read_requests(GLOBAL.to_owned(), directory);
        if self.info().is_some() {
            self.read_requests(self.open.clone(), String::new());
            let family = HashSet::from([self.root(&self.open).to_owned(), self.open.clone()]);
            family.into_iter().for_each(|session| self.read_threads(session));
        }
        self.face = session_view::dock::shown(self);
        self.moved(tx);
        if self.face.is_some() {
            session_view::dock::focus(self, tx);
        } else if writes {
            tx.focus("prompt", false);
        }
    }

    /// Lets go of the conversation `session`, which the server no longer has. What the person wrote in it and nobody
    /// received moves into a new conversation.
    fn deleted(&mut self, session: &str) {
        self.canvases.forget(session);
        self.forget_files(session);
        self.last.retain(|_, last| last != session);
        if self.requests.iter().any(|r| r.session() == session) {
            self.read_requests(session.to_owned(), String::new());
        }
        let Some(chat) = self.chats.get(session) else { return };
        let (text, directory, open) = (chat.unarrived_text(), chat.directory.clone(), self.open == session);
        let writes = self.family.parent(session).is_none();
        let instead = (writes && (open || !text.is_empty())).then(|| {
            let id = self.start_chat(directory);
            let chat = self.chats.get_mut(&id).expect("just made");
            chat.edit = TextEdit::new(&text);
            let kept = if text.is_empty() { "" } else { " What you wrote and didn't send is here." };
            chat.notice = Some(format!("The conversation was deleted. This is a new one.{kept}"));
            id
        });
        if open {
            // The rest needs the window, see `leave_deleted`. A thread makes way for the conversation it came from.
            let root = self.root(session).to_owned();
            let home = (root != session && self.can_open(&root)).then_some(root);
            let directory = self.chat().directory.clone();
            self.instead = instead.or(home).or_else(|| Some(self.start_chat(directory)));
        } else {
            self.chats.remove(session);
        }
    }

    /// Shows something else when the open conversation was deleted.
    fn leave_deleted(&mut self, tx: &mut Tx) {
        let Some(instead) = self.instead.take() else { return };
        let gone = self.open.clone();
        if self.page == Page::Start {
            // Nobody looked at it, so its project opens on whatever is the latest there.
            let kept = self.chats.contains_key(&instead);
            self.open = if kept { instead } else { self.start_chat(self.chat().directory.clone()) };
        } else {
            // It may have been deleted at the same time.
            let found = self.can_open(&instead);
            let instead = if found { instead } else { self.start_chat(self.chat().directory.clone()) };
            self.open(&instead, tx);
            if self.family.parent(&gone).is_some() {
                self.problem = Some("This thread was deleted.".into());
            }
        }
        self.chats.remove(&gone);
    }

    /// Something else is under the pointer now, so a click on its way isn't meant for it.
    fn moved(&mut self, tx: &mut Tx) {
        self.face_since = Some(Instant::now());
        opencode_ui::popup::dismiss(self, tx);
        if self.page == Page::Start || !self.writes() {
            tx.blur();
        }
        tx.instant();
        tx.set_title(self.title());
    }

    /// The window's title.
    pub fn title(&self) -> String {
        match self.page {
            Page::Start => "Command center".to_owned(),
            Page::Talk => format!("{} - Command center", self.projects.name(self.home())),
        }
    }

    // What there is to show

    /// The conversation `session` belongs to: the first of its line that is known.
    pub fn root<'a>(&'a self, session: &'a str) -> &'a str {
        self.family.root(session).unwrap_or(session)
    }

    pub fn name(&self, session: &str) -> String {
        let title = match self.sessions.get(session) {
            Some(info) => Some(info.title.trim().to_owned()).filter(|title| !title.is_empty()),
            None => self.chats.get(session).and_then(Chat::first_words),
        };
        title.unwrap_or_else(|| "New conversation".to_owned())
    }

    /// The conversations of the project in the folder `home`, the latest first.
    pub fn conversations(&self, home: &str) -> Vec<&SessionInfo> {
        let mut found: Vec<&SessionInfo> =
            self.sessions.conversations().filter(|info| self.projects.home(info) == home).collect();
        found.sort_by_key(|info| (std::cmp::Reverse(info.active_ms()), info.id.to_string()));
        found
    }

    /// Every thread that the conversation `root` started, directly or through others, the newest first.
    pub fn threads(&self, root: &str) -> Vec<&SessionInfo> {
        let started = |info: &&SessionInfo| *info.id != *root && self.family.descends(&info.id, root);
        let mut found: Vec<&SessionInfo> = self.sessions.iter().filter(started).collect();
        found.sort_by_key(|info| (std::cmp::Reverse(info.created), info.id.to_string()));
        found
    }

    /// What to say when the threads of `root` may not be all.
    pub fn threads_note(&self, root: &str) -> Option<&'static str> {
        if self.threads_late.contains(root) {
            Some("The threads didn't load. Asking again.")
        } else {
            self.threads_asked.contains_key(root).then_some("Loading the threads")
        }
    }

    pub fn busy(&self, session: &str) -> bool {
        self.chats.get(session).map_or_else(|| self.runs.on(session), |chat| chat.busy(&self.runs))
    }

    /// What `session` itself is up to, whatever its threads do.
    pub fn state(&self, session: &str) -> State {
        if self.requests.iter().any(|r| r.session() == session) {
            State::Waits
        } else if self.chats.get(session).is_some_and(Chat::unsent) {
            State::Unsent
        } else if self.busy(session) {
            State::Works
        } else {
            self.rest(session)
        }
    }

    /// What the conversation `root` and its threads are up to together.
    pub fn whole_state(&self, root: &str) -> State {
        let ours = |session: &str| self.family.descends(session, root);
        if self.requests.iter().any(|r| ours(r.session())) {
            State::Waits
        } else if self.chats.get(root).is_some_and(Chat::unsent) {
            State::Unsent
        } else if self.busy(root) || self.runs.iter().any(ours) {
            State::Works
        } else {
            self.rest(root)
        }
    }

    /// The state of a session that neither works nor waits.
    fn rest(&self, session: &str) -> State {
        match self.sessions.get(session) {
            // A thread is never marked as read: it reports to its coordinator, which has the reply for the person.
            Some(info) if info.parent.is_some() => {
                if info.outcome == SessionOutcome::Failed {
                    State::Failed
                } else {
                    State::Idle
                }
            }
            // The server keeps the outcome until the next run, and an error the person has seen isn't news.
            Some(info) if self.is_unread(info) => {
                if info.outcome == SessionOutcome::Failed {
                    State::Failed
                } else {
                    State::NewReply
                }
            }
            Some(_) => State::Idle,
            None if self.chats.get(session).is_some_and(|chat| self.is_draft(chat)) => State::Draft,
            None => State::Idle,
        }
    }

    fn is_unread(&self, info: &SessionInfo) -> bool {
        let told = self.viewed.get(&*info.id);
        info.unread() && told.is_none_or(|at| info.idle.get().is_some_and(|idle| idle > *at))
    }

    /// How many sessions of the project in the folder `home` run and don't wait for the person.
    pub fn working(&self, home: &str) -> usize {
        let chats = self.chats.keys().map(String::as_str).filter(|id| self.busy(id));
        let running: HashSet<&str> = self.runs.iter().chain(chats).collect();
        running.into_iter().filter(|s| self.state(s) == State::Works && self.home_of_session(s) == Some(home)).count()
    }

    /// The conversations of the project in the folder `home` with their states, and those of its threads that work or
    /// wait, and with the drafts. The most pressing come first, then the latest.
    pub fn going_on(&self, home: &str) -> Vec<(&str, State)> {
        let ours =
            self.sessions.iter().filter(|info| !info.is_archived() && self.home_of_session(&info.id) == Some(home));
        let states = ours.map(|info| (info, self.state(&info.id)));
        let mut found: Vec<_> =
            states.filter(|(info, state)| info.parent.is_none() || *state <= State::Works).collect();
        found.sort_by_key(|(info, _)| (std::cmp::Reverse(info.active_ms()), info.id.to_string()));
        let drafts = self.drafts(home).into_iter().map(|chat| (&*chat.id, self.state(&chat.id)));
        let mut all: Vec<_> = drafts.chain(found.into_iter().map(|(info, state)| (&*info.id, state))).collect();
        all.sort_by_key(|(_, state)| *state);
        all
    }

    /// The folder of the project that `session` belongs to. A thread belongs where its conversation does.
    pub fn home_of_session<'a>(&'a self, session: &'a str) -> Option<&'a str> {
        let root = self.root(session);
        match self.sessions.get(root).or_else(|| self.sessions.get(session)) {
            Some(info) => Some(self.projects.home(info)),
            None => self.chats.get(session).map(|chat| self.home_of(chat)),
        }
    }

    /// The folder of the project that `request` comes from. `None` while that isn't known.
    pub fn home_of_request<'a>(&'a self, request: &'a Pending) -> Option<&'a str> {
        match request.session() {
            GLOBAL => request.directory().map(|directory| self.projects.around(directory)),
            session => self.home_of_session(session),
        }
    }

    /// Shows the conversation or thread that waits for an answer to `request`.
    pub fn open_request(&mut self, request: &str, tx: &mut Tx) {
        let Some(request) = self.requests.get(request).cloned() else { return };
        match request.session() {
            GLOBAL => {
                let directory = request.directory().unwrap_or(&self.directory).to_owned();
                let mut here: Vec<&SessionInfo> =
                    self.sessions.conversations().filter(|info| *info.directory == *directory).collect();
                here.sort_by_key(|info| std::cmp::Reverse(info.active_ms()));
                match here.first().map(|info| info.id.to_string()) {
                    Some(session) => self.open(&session, tx),
                    None => self.open_new_in(directory, tx),
                }
            }
            session => self.open(session, tx),
        }
    }

    /// Whether the server said once what waits for the person. After that, events keep it current.
    pub fn waits_known(&self) -> bool {
        self.waits_known
    }

    /// Whether something may wait that the server couldn't be asked about.
    pub fn waits_unsure(&self) -> bool {
        self.offline.is_some() || self.unlisted.contains_key(&List::Running) || !self.unread.is_empty()
    }

    /// The requests to show in `session`: its own and those of what it started. A conversation also shows those of its
    /// directory that belong to no conversation.
    pub fn shows(&self, session: &str, request: &Pending) -> bool {
        match request.session() {
            GLOBAL => {
                let chat = self.chats.get(session).filter(|chat| self.family.parent(&chat.id).is_none());
                chat.is_some_and(|chat| request.directory() == Some(&chat.directory))
            }
            asker => self.family.descends(asker, session),
        }
    }

    /// Everything to say about the server and the window as a whole.
    pub fn trouble(&self) -> Vec<String> {
        let mut unlisted: Vec<_> = self.unlisted.iter().collect();
        unlisted.sort_unstable();
        let said = self.offline.iter().chain(&self.read_problem).chain(unlisted.into_iter().map(|(_, why)| why));
        said.cloned().collect()
    }

    /// Everything to say above the text box.
    pub fn chat_trouble(&self) -> Vec<String> {
        let unanswerable = self.unanswerable().then(|| {
            "An agent asks for something this app can't show, and waits. Answer it in OpenCode's own app.".to_owned()
        });
        // Before the messages are here, the timeline says why they aren't.
        let chat = self.chat();
        let missing = if chat.loaded { &chat.load_problem } else { &None };
        let ours = [&self.catalog_problem, missing, &chat.problem, &chat.notice];
        // Without a canvas to show, the reason stands in its place.
        let old_canvas = match self.canvases.missing(&chat.id) {
            Some(canvas::Missing::Failed(why)) if self.canvases.get(&chat.id).is_some() => {
                Some(format!("The canvas may have changed since: {why}"))
            }
            _ => None,
        };
        let ours = ours.into_iter().flatten().cloned().chain(old_canvas);
        self.trouble().into_iter().chain(ours).chain(unanswerable).collect()
    }

    /// Whether a question waits whose every field is of a kind OpenCode's client leaves out, such as a link to open.
    fn unanswerable(&self) -> bool {
        let empty = |r: &Pending| matches!(r, Pending::Form { fields, .. } if fields.is_empty());
        self.requests.iter().any(|r| empty(r) && self.shows(&self.open, r))
    }

    // What is asked of the server

    pub fn load_catalog(&self) {
        self.catalog.request(&self.server, &self.chat().directory);
    }

    /// Reads everything again that may have changed while no events came in.
    fn catch_up(&mut self) {
        self.load_catalog();
        self.canvases.gap();
        if self.page == Page::Talk {
            self.read_canvas();
        }
        self.follow_files_again();
        [List::Projects, List::Conversations, List::Running].into_iter().for_each(|list| self.read_list(list));
        // Whatever was asked while the connection was gone may never be answered.
        self.changed_since.clear();
        self.asked_in.clear();
        // What the server didn't hear about may still be unread.
        self.viewed.clear();
        std::mem::take(&mut self.looked_up).into_keys().for_each(|session| self.refresh(&session));
        // Whatever waited may be gone, and what couldn't be read before can be read now.
        let waiting = self.requests.iter().map(place);
        let mut places: HashSet<(String, String)> = waiting.chain(self.unread.iter().cloned()).collect();
        let mut roots = HashSet::new();
        for chat in self.chats.values_mut() {
            places.insert((GLOBAL.to_owned(), chat.directory.clone()));
            let exists = self.sessions.get(&chat.id).is_some();
            chat.listen(exists);
            if exists {
                places.insert((chat.id.clone(), String::new()));
                roots.insert(self.family.root(&chat.id).unwrap_or(&chat.id).to_owned());
            }
        }
        let existing: Vec<String> = self.chats.keys().filter(|id| self.sessions.get(id).is_some()).cloned().collect();
        existing.iter().for_each(|id| self.reload(id));
        places.into_iter().for_each(|(session, directory)| self.read_requests(session, directory));
        roots.into_iter().for_each(|root| self.read_threads(root));
        self.sort_out(None);
    }

    fn read_list(&mut self, list: List) {
        if self.lists.leave(list) {
            self.read(match list {
                List::Projects => Request::Projects,
                List::Conversations => Request::Sessions { epoch: self.sessions.now() },
                List::Running => Request::Active { epoch: self.runs.now() },
            });
        }
    }

    /// Whether the server still owes an answer, or gave none.
    fn outstanding(&self) -> bool {
        self.offline.is_none()
            && (!self.unlisted.is_empty()
                || self.canvas_failed()
                || !self.unread.is_empty()
                || !self.looked_up.is_empty()
                || !self.threads_asked.is_empty()
                || self.chats.values().any(|chat| chat.load_problem.is_some() || chat.wonders(&self.runs)))
    }

    /// Whether the open canvas couldn't be read. Without its plugin there is nothing to read.
    fn canvas_failed(&self) -> bool {
        let missing = self.canvases.missing(&self.open);
        self.page == Page::Talk && matches!(missing, Some(canvas::Missing::Failed(_)))
    }

    /// Asks again for what the server didn't answer, unless the question is still on its way. A lost connection asks for everything when it's back.
    fn ask_again(&mut self) {
        if self.offline.is_some() {
            return;
        }
        let mut lists: HashSet<List> = self.unlisted.keys().copied().collect();
        if self.chats.values().any(|chat| chat.wonders(&self.runs)) {
            lists.insert(List::Running);
        }
        lists.retain(|list| !self.lists.flying(list));
        lists.into_iter().for_each(|list| self.read_list(list));
        if self.canvas_failed() {
            self.read_canvas();
        }
        let unread: Vec<_> = self.unread.difference(&self.asking).cloned().collect();
        unread.into_iter().for_each(|(session, directory)| self.read_requests(session, directory));
        let unloaded = self.chats.values().filter(|chat| chat.load_problem.is_some() && !self.pages.flying(&chat.id));
        let unloaded: Vec<String> = unloaded.map(|chat| chat.id.clone()).collect();
        unloaded.iter().for_each(|session| self.reload(session));
        // The client doesn't say when it couldn't find out.
        let late = |asked: &Instant| asked.elapsed() >= LOOKUP;
        let sessions: Vec<String> = self.looked_up.extract_if(|_, asked| late(asked)).map(|(id, _)| id).collect();
        sessions.into_iter().for_each(|session| self.refresh(&session));
        let roots: Vec<String> = self.threads_asked.extract_if(|_, asked| late(asked)).map(|(id, _)| id).collect();
        self.threads_late.extend(roots.iter().cloned());
        roots.into_iter().for_each(|root| self.read_threads(root));
    }

    fn set_alarm(&mut self) {
        if !self.alarm_set {
            self.alarm_set = true;
            let (ring, waker) = (self.alarm.0.clone(), self.link().waker.clone());
            let rung = Box::pin(async move {
                // Nobody listens any more once the window is closed.
                if ring.send(()).is_ok() {
                    waker();
                }
            });
            spawn_boxed_after("ask-again", ASK_AGAIN, rung).expect("no timer thread");
        }
    }

    fn read_requests(&mut self, session: String, directory: String) {
        let epoch = self.requests.next_read();
        self.asking.insert((session.clone(), directory.clone()));
        if session == GLOBAL {
            self.asked_in.insert(directory.clone());
        }
        self.read(Request::Pending { session, directory: Some(directory), epoch });
    }

    fn read_threads(&mut self, root: String) {
        self.read(Request::Children(root.clone()));
        self.threads_asked.insert(root, Instant::now());
    }

    /// Reads the messages of `session` again, if it was opened.
    pub fn reload(&mut self, session: &str) {
        if self.chats.contains_key(session) && self.pages.leave(session.to_owned()) {
            self.read(Request::Session(session.to_owned()));
        }
    }

    /// Asks what `session` looks like now. One question at a time, so that no older answer lands after a newer one.
    fn refresh(&mut self, session: &str) {
        if self.looked_up.contains_key(session) {
            self.changed_since.insert(session.to_owned());
        } else {
            self.looked_up.insert(session.to_owned(), Instant::now());
            self.read(Request::Lookup(session.to_owned()));
        }
    }

    /// The server answered what `session` looks like.
    fn refreshed(&mut self, session: &str) {
        self.looked_up.remove(session);
        if self.changed_since.remove(session) {
            self.refresh(session);
        }
    }

    /// Asks about sessions until it's known which conversation everything that runs or waits belongs to. `asker` is a
    /// session a request just came from.
    fn sort_out(&mut self, asker: Option<&str>) {
        // A tool of a running agent can ask something that OpenCode ties to its directory only.
        let directories =
            self.runs.iter().filter_map(|session| self.sessions.get(session)).map(|info| &*info.directory);
        let new: HashSet<String> =
            directories.filter(|directory| !self.asked_in.contains(*directory)).map(str::to_owned).collect();
        new.into_iter().for_each(|directory| self.read_requests(GLOBAL.to_owned(), directory));
        let waiting = self.requests.iter().map(Pending::session).filter(|s| *s != GLOBAL);
        let sessions = self.runs.iter().chain(asker).chain(waiting);
        let unknown: HashSet<String> = sessions.filter_map(|s| self.family.unknown(s)).map(str::to_owned).collect();
        for session in unknown {
            if !self.looked_up.contains_key(&session) {
                self.refresh(&session);
            }
        }
    }

    /// Tells the server that the person has the latest reply of the open conversation on screen.
    fn mark_viewed(&mut self) {
        // Every app on the server shares what was read, so a window in the background must not say it was.
        if !self.focused || self.page == Page::Start || !self.chat().loaded || self.busy(&self.open) {
            return;
        }
        let Some(info) = self.info().filter(|info| info.parent.is_none() && self.is_unread(info)) else { return };
        let (session, idle) = (info.id.to_string(), info.idle.get().expect("an unread reply ended at some time"));
        self.viewed.insert(session.clone(), idle);
        self.write(Write::View { session, idle });
    }

    // What the server says

    fn take(&mut self, message: Incoming) {
        match message {
            Incoming::Messages { session, messages } => {
                if let Some(chat) = self.chats.get_mut(&session) {
                    chat.messages(messages);
                }
                self.page_landed(&session);
            }
            Incoming::Delta(ref d) => self.stream(&d.session_id.to_string(), message),
            Incoming::StepStreamed(ref s) => self.stream(&s.session_id.to_string(), message),
            Incoming::PartLifecycle(ref p) => self.stream(&p.session_id.to_string(), message),
            Incoming::ToolProgress { ref session_id, .. } => self.stream(&session_id.clone(), message),
            Incoming::ToolEvent(ref e) => self.stream(&e.session_id.to_string(), message),
            Incoming::Event { ty, data } => self.take_event(&ty, &data),
            Incoming::Pending { session, directory, epoch, permissions, forms } => {
                self.take_requests(session, directory.expect("asked for with one"), epoch, permissions, forms);
            }
            Incoming::RequestReplied(id) => self.answered(&id),
            Incoming::Active { ids, epoch } => {
                self.runs.listed(&ids, epoch);
                self.listed(List::Running);
                self.chats.values_mut().for_each(|chat| chat.runs_listed(epoch));
                // What waits for the person is still running.
                ids.into_iter().for_each(|session| self.read_requests(session, String::new()));
                self.sort_out(None);
                self.settle_waits();
            }
            Incoming::ActiveFailed(e) => self.not_listed(List::Running, &e),
            Incoming::Projects(projects) => {
                self.listed(List::Projects);
                self.projects.listed(projects);
                self.arrange();
            }
            Incoming::Sessions { sessions, epoch } => {
                sessions.iter().for_each(|info| self.family.learn(&info.id, info.parent.as_deref()));
                let missing = self.sessions.listed(sessions, epoch);
                // This may ask for the next list, which must count as newer than this one.
                self.listed(List::Conversations);
                missing.iter().for_each(|session| self.refresh(session));
                self.arrange();
                self.drop_settled_picks();
                self.sort_out(None);
            }
            Incoming::Children { parent, sessions } => {
                self.threads_asked.remove(&parent);
                self.threads_late.remove(&parent);
                let named: HashSet<String> = sessions.iter().map(|info| info.id.to_string()).collect();
                sessions.into_iter().for_each(|info| self.take_info(info));
                // It was deleted while no events came in, or started after the question.
                let known = self.sessions.iter().filter(|info| info.parent.as_deref() == Some(&*parent));
                let missing: Vec<String> =
                    known.map(|info| info.id.to_string()).filter(|id| !named.contains(id)).collect();
                missing.iter().for_each(|session| self.refresh(session));
            }
            Incoming::Info(info) => {
                let session = info.id.to_string();
                let found = self.sessions.get(&session).is_none() && self.chats.contains_key(&session);
                self.take_info(info);
                self.refreshed(&session);
                if found {
                    // Its creation was reported as failed, but the server has it.
                    self.reload(&session);
                }
            }
            Incoming::LookupMissing(id) => {
                let known = self.sessions.get(&id).is_some();
                self.sessions.left(&id);
                if known {
                    self.deleted(&id);
                }
                if self.family.unknown(&id) == Some(&id) {
                    self.family.learn(&id, None);
                }
                self.refreshed(&id);
                self.arrange();
                self.sort_out(None);
            }
            Incoming::Created(info, prompt) => {
                let session = info.id.to_string();
                self.take_info(info);
                if let (Some(chat), Some(id)) = (self.chats.get_mut(&session), prompt) {
                    chat.sent(&id, &mut self.runs);
                }
            }
            Incoming::PromptAccepted { session, id } => {
                if let Some(chat) = self.chats.get_mut(&session) {
                    chat.sent(&id, &mut self.runs);
                }
            }
            Incoming::SendFailed { session, id, error } => {
                // A conversation that was deleted handed its messages on.
                if let Some(chat) = self.chats.get_mut(&session) {
                    chat.give_back(&id, &error);
                }
                // The answer may have been lost rather than the message: see what the server has.
                self.refresh(&session);
                if self.sessions.get(&session).is_some() {
                    self.reload(&session);
                }
            }
            Incoming::Opened | Incoming::Reconnected => {
                self.offline = None;
                self.catch_up();
            }
            Incoming::StreamDown(e) | Incoming::Unanswered(e) => {
                self.chats.values_mut().for_each(Chat::gap);
                self.offline = Some(format!("Not connected to {}: {}", address(&self.server), plain(&e)));
            }
            Incoming::Failed(e) => self.failed(&e),
            // Parts of OpenCode this app doesn't show.
            _ => {}
        }
    }

    fn stream(&mut self, session: &str, message: Incoming) {
        if self.chats.get_mut(session).is_some_and(|chat| chat.stream(message, now_ms())) {
            self.reload(session);
        }
    }

    fn take_requests(
        &mut self,
        session: String,
        directory: String,
        epoch: u64,
        permissions: Result<Vec<Pending>, WireError>,
        forms: Result<Vec<Pending>, WireError>,
    ) {
        let mut failed = None;
        for (list, forms) in [(permissions, false), (forms, true)] {
            let list = match list {
                Ok(list) => list,
                // Its requests went with it.
                Err(e) if e.is_session_not_found() => Vec::new(),
                Err(e) => {
                    failed = Some(e);
                    continue;
                }
            };
            self.requests.listed(&session, Some(&directory), forms, epoch, list);
        }
        let place = (session, directory);
        self.asking.remove(&place);
        self.settle_waits();
        if let Some(error) = failed {
            self.unread.insert(place);
            self.read_problem = Some(format!("An approval or a question may be missing here: {}", plain(&error)));
        } else {
            self.unread.remove(&place);
            if self.unread.is_empty() {
                self.read_problem = None;
            }
        }
    }

    fn settle_waits(&mut self) {
        self.waits_known |= self.asking.is_empty() && self.read.contains(&List::Running);
    }

    fn listed(&mut self, list: List) {
        self.read.insert(list);
        self.unlisted.remove(&list);
        self.list_landed(list);
    }

    fn list_landed(&mut self, list: List) {
        if self.lists.land(&list) {
            self.read_list(list);
        }
    }

    fn page_landed(&mut self, session: &str) {
        if self.pages.land(&session.to_owned()) {
            self.reload(session);
        }
    }

    fn not_listed(&mut self, list: List, error: &WireError) {
        let what = match list {
            List::Projects => "The projects didn't load",
            List::Conversations => "The conversations didn't load",
            List::Running => "What runs and what waits for you may be out of date",
        };
        self.unlisted.insert(list, format!("{what}: {}", plain(error)));
        self.list_landed(list);
    }

    /// The server refused something, or didn't answer.
    fn failed(&mut self, error: &WireError) {
        let path = error.path.split('?').next().expect("a split has a first part");
        if error.method == "GET" {
            let list = match path {
                "/api/project" => Some(List::Projects),
                "/api/session" => Some(List::Conversations),
                _ => None,
            };
            if let Some(list) = list {
                return self.not_listed(list, error);
            }
            let session = path.strip_prefix("/api/session/").and_then(|rest| rest.strip_suffix("/message"));
            if let Some(session) = session {
                if let Some(chat) = self.chats.get_mut(session) {
                    chat.load_problem = Some(format!("The messages didn't load: {}", plain(error)));
                }
                self.page_landed(session);
                if error.is_session_not_found() {
                    self.refresh(session);
                }
                return;
            }
        }
        if let Some(request) = self.requests.failed(&error.path) {
            // It may have been answered elsewhere in the meantime.
            let (session, directory) = place(&request);
            self.read_requests(session, directory);
        }
        self.problem = Some(plain(error));
    }

    fn take_event(&mut self, ty: &str, data: &serde_json::Value) {
        watch::on_event(self, ty, data, data["sessionID"].as_str().unwrap_or_default());
        match ty {
            "permission.asked" => self.asked(parse_permission(data)),
            "form.created" => self.asked(parse_form(data)),
            "permission.replied" => self.answered(data["requestID"].as_str().unwrap_or_default()),
            "form.replied" | "form.cancelled" => self.answered(data["id"].as_str().unwrap_or_default()),
            // A server that just started answers with empty lists first, then says so when they fill up.
            "agent.updated" | "config.updated" | "integration.updated" | "model.updated" | "provider.updated" => {
                self.load_catalog()
            }
            "project.updated" => self.read_list(List::Projects),
            canvas::CHANGED => {
                if let Err(problem) = self.canvases.changed(data) {
                    self.problem = Some(format!("The canvas didn't change: {problem}"));
                }
            }
            "plugin.updated" if self.canvases.plugins_changed() && self.page == Page::Talk => self.read_canvas(),
            _ => {
                if let Some(session) = data["sessionID"].as_str() {
                    self.take_session_event(session, ty, data);
                }
            }
        }
    }

    fn take_session_event(&mut self, session: &str, ty: &str, data: &serde_json::Value) {
        match ty {
            // A message reached the conversation. It may have been written in another app.
            "session.inbox.delivered" => self.reload(session),
            "session.execution.started" => {
                self.runs.changed(session, true);
                self.sort_out(None);
            }
            // The server is going away. It says what still runs when it's back.
            "session.execution.interrupted" if data["reason"] == "shutdown" => {}
            "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted" => {
                self.runs.changed(session, false);
                self.refresh(session);
                // The server drops the approvals of a run that was stopped without an event for each.
                if self.requests.iter().any(|r| r.session() == session) {
                    self.read_requests(session.to_owned(), String::new());
                }
            }
            "session.created"
            | "session.forked"
            | "session.renamed"
            | "session.archived"
            | "session.unarchived"
            | "session.viewed"
            | "session.moved"
            | "session.agent.selected"
            | "session.model.selected" => self.refresh(session),
            "session.deleted" => {
                let known = self.sessions.get(session).is_some();
                self.sessions.left(session);
                if known {
                    self.deleted(session);
                }
                if self.looked_up.contains_key(session) {
                    self.changed_since.insert(session.to_owned());
                }
                self.arrange();
            }
            _ => {}
        }
        if self.chats.get_mut(session).is_some_and(|chat| chat.event(ty, data, now_ms())) {
            self.reload(session);
        }
    }

    fn asked(&mut self, request: Option<Pending>) {
        let Some(request) = request else {
            self.problem =
                Some("An agent asked for something this app doesn't understand. Answer it in OpenCode.".into());
            return;
        };
        let session = request.session().to_owned();
        self.requests.arrived(request);
        if session != GLOBAL {
            self.sort_out(Some(&session));
        }
    }

    fn answered(&mut self, id: &str) {
        self.requests.answered(id);
        self.dock.forget(id);
    }

    fn take_info(&mut self, info: SessionInfo) {
        self.family.learn(&info.id, info.parent.as_deref());
        self.sessions.arrived(info);
        self.arrange();
        self.drop_settled_picks();
        self.sort_out(None);
    }

    /// Puts the projects in order. That waits until all of them are known: the order stays as it is after that.
    fn arrange(&mut self) {
        if !self.read.contains(&List::Projects) || !self.read.contains(&List::Conversations) {
            return;
        }
        let mut open: Vec<String> = vec![self.projects.around(&self.directory).to_owned()];
        open.extend(
            self.chats
                .values()
                .filter(|chat| self.sessions.get(&chat.id).is_some() || self.is_draft(chat))
                .map(|chat| self.home_of(chat).to_owned()),
        );
        self.projects.arrange(self.sessions.conversations(), &open);
    }

    /// Lets go of the agent and model picked here once the server says a conversation runs with them, so a later change
    /// made elsewhere shows.
    fn drop_settled_picks(&mut self) {
        let settled = |chat: &&Chat| {
            let info = self.sessions.get(&chat.id).map(running);
            let picked = self.pickers.selections.get(&chat.id).map(|pick| self.with_inherited(pick.clone()));
            info.zip(picked).is_some_and(|(now, pick)| now.agent == pick.agent && same_model(&now.model, &pick.model))
        };
        let settled: Vec<String> = self.chats.values().filter(settled).map(|chat| chat.id.clone()).collect();
        settled.iter().for_each(|session| self.pickers.selections.remove(session));
    }

    // What the person does

    pub fn send_message(&mut self, tx: &mut Tx) {
        if let Some(id) = self.post() {
            let session = self.open.clone();
            session_view::composer::land(self, &session, &id, "prompt", tx);
        }
    }

    /// Sends what's in the text box. Returns the message's id, or `None` when there was nothing to send.
    fn post(&mut self) -> Option<String> {
        let (agent, model) = self.picked_choice();
        let chat = self.chats.get_mut(&self.open).expect("the open conversation");
        let (prompt, waits) = chat.post(agent, model, &mut self.runs)?;
        self.problem = None;
        let id = prompt.id.clone().expect("every message has an id");
        let session = self.open.clone();
        self.write(if self.info().is_none() && !waits {
            // The first message creates the conversation. One typed right after it waits its turn behind it.
            Write::StartAs { session, directory: self.chat().directory.clone(), prompt }
        } else {
            Write::Send { session, prompt }
        });
        self.arrange();
        Some(id)
    }

    pub fn stop(&mut self, tx: &mut Tx) {
        self.write(Write::Interrupt(self.open.clone()));
        tx.instant();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ops::ControlFlow;

    use opencode_kit::async_task::async_queue;
    use opencode_kit::client::{DeltaKind, StreamDelta};
    use opencode_kit::model::{Message, Part, parse_project, parse_session};
    use opencode_kit::wire_error::WireKind;
    use rune::TextEdit;
    use serde_json::{Value, json};
    use session_view::dock::DockHost;

    const ROOT: &str = "ses_root";

    /// The window on a new conversation, and what it asks of the server. The tests say what comes in.
    fn asking() -> (App, Asked) {
        let mut app = App::new(Launch {
            server: Server::new("http://127.0.0.1:9"),
            directory: "/work".into(),
            conversation: Conversation::New { id: ROOT.into() },
            start: false,
        });
        app.focused = true;
        let (sender, asked) = channel();
        let (written, drawn) = (sender.clone(), sender.clone());
        // A test that doesn't care what is asked for has let go of the other end.
        let reads = async_queue("reads", move |request: Request| {
            sender.send(read_words(request)).ok();
            std::future::ready(ControlFlow::Continue(()))
        });
        let writes = async_queue("writes", move |write: Write| {
            written.send(write_words(&write)).ok();
            std::future::ready(ControlFlow::Continue(()))
        });
        let canvas = async_queue("canvas", move |question: Question| {
            let end = question.session == END;
            drawn.send(if end { END.into() } else { format!("canvas {} {:?}", question.session, question.ask) }).ok();
            std::future::ready(ControlFlow::Continue(()))
        });
        let (inbox, canvas_inbox) = (channel().1, channel().1);
        app.attach(Link { reads, writes, inbox, canvas, canvas_inbox, waker: std::sync::Arc::new(|| {}) });
        (app, Asked(asked))
    }

    fn app() -> App {
        asking().0
    }

    fn read_words(request: Request) -> String {
        match request {
            Request::Session(id) => format!("page {id}"),
            Request::Pending { session, directory, .. } if session == GLOBAL => {
                format!("requests in {}", directory.unwrap())
            }
            Request::Pending { session, .. } => format!("requests {session}"),
            Request::Active { .. } => "running".to_owned(),
            Request::Sessions { .. } => "conversations".to_owned(),
            Request::Projects => "projects".to_owned(),
            Request::Lookup(id) => format!("lookup {id}"),
            Request::Children(id) => format!("threads {id}"),
            Request::Worktrees { project, .. } => project,
            _ => "other".to_owned(),
        }
    }

    fn write_words(write: &Write) -> String {
        match write {
            Write::StartAs { session, directory, .. } => format!("start {session} in {directory}"),
            Write::Send { session, .. } => format!("send {session}"),
            Write::View { session, .. } => format!("view {session}"),
            Write::Interrupt(session) => format!("stop {session}"),
            Write::Permission { session, .. } => format!("answer {session}"),
            Write::Cancel { .. } => END.to_owned(),
            _ => "other write".to_owned(),
        }
    }

    /// What marks the end of a queue. The app itself asks for none of these.
    const END: &str = "end";

    struct Asked(Receiver<String>);

    impl Asked {
        /// What `app` asked for since the last time, in order of the alphabet.
        fn take(&self, app: &App) -> Vec<String> {
            app.read(Request::Worktrees { project: END.into(), root: String::new() });
            app.write(Write::Cancel { session: String::new(), item: String::new() });
            app.put_to_canvas(app.canvases.ask(END, "", Ask::Read));
            let mut ends = 0;
            let mut all = Vec::new();
            while ends < 3 {
                let asked = self.0.recv().expect("the queue stopped");
                if asked == END { ends += 1 } else { all.push(asked) }
            }
            all.sort_unstable();
            all
        }

        fn has(&self, app: &App, what: &str) -> bool {
            self.take(app).iter().any(|asked| asked == what)
        }
    }

    fn session(id: &str, parent: Option<&str>, directory: &str, created: i64) -> SessionInfo {
        parse_session(&json!({
            "id": id, "title": id, "parentID": parent, "projectID": "global", "location": {"directory": directory},
            "time": {"created": created, "updated": created},
        }))
    }

    /// Makes the open conversation one that exists on the server.
    fn exists(app: &mut App) {
        app.take_info(session(ROOT, None, "/work", 1));
    }

    fn say(app: &mut App, text: &str) -> String {
        app.chat_mut().edit = TextEdit::new(text);
        app.post().expect("something to send")
    }

    fn event(app: &mut App, ty: &str, mut data: Value) {
        data["sessionID"] = data.get("sessionID").cloned().unwrap_or(json!(ROOT));
        app.take_event(ty, &data);
    }

    fn step(app: &mut App, reply: &str) {
        let model = json!({"id": "m", "providerID": "p"});
        event(app, "session.step.started", json!({"assistantMessageID": reply, "agent": "build", "model": model}));
    }

    fn refused() -> WireError {
        let mut error = WireError::from(String::new());
        error.kind = WireKind::Unreachable("connection refused".into());
        error
    }

    fn approval(session: &str) -> Value {
        json!({"id": format!("per_{session}"), "sessionID": session, "action": "shell", "resources": ["ls"]})
    }

    /// What the server has when the window opens on it.
    fn arrive(app: &mut App, sessions: Vec<SessionInfo>) {
        app.take(Incoming::Projects(Vec::new()));
        app.take(Incoming::Sessions { sessions, epoch: app.sessions.now() });
        app.take(Incoming::Active { ids: Vec::new(), epoch: app.runs.now() });
    }

    // Runs

    #[test]
    fn a_run_goes_on_between_its_steps() {
        let mut app = app();
        say(&mut app, "hello");
        assert!(app.busy(ROOT), "a run is expected");
        event(&mut app, "session.execution.started", json!({}));
        step(&mut app, "msg_2");
        event(&mut app, "session.step.ended", json!({"assistantMessageID": "msg_2", "finish": "tool-calls"}));
        assert!(app.busy(ROOT));
        event(&mut app, "session.execution.succeeded", json!({}));
        assert!(!app.busy(ROOT));
    }

    #[test]
    fn a_run_that_fails_before_its_first_step_is_over() {
        let mut app = app();
        say(&mut app, "hello");
        event(&mut app, "session.execution.started", json!({}));
        event(&mut app, "session.execution.failed", json!({"error": {"type": "auth", "message": "no model"}}));
        assert!(!app.busy(ROOT));
    }

    #[test]
    fn a_run_survives_the_servers_restart_until_the_server_says_otherwise() {
        let mut app = app();
        event(&mut app, "session.execution.started", json!({}));
        event(&mut app, "session.execution.interrupted", json!({"reason": "shutdown"}));
        assert!(app.busy(ROOT));
        app.take(Incoming::Active { ids: vec![], epoch: app.runs.now() });
        assert!(!app.busy(ROOT));
    }

    #[test]
    fn a_message_that_starts_no_run_does_not_look_busy_forever() {
        let (mut app, asked) = asking();
        let id = say(&mut app, "hello");
        assert!(app.busy(ROOT));
        app.ask_again();
        assert!(!asked.has(&app, "running"), "the message is still on its way");
        app.take(Incoming::PromptAccepted { session: ROOT.into(), id });
        assert!(app.outstanding());
        app.ask_again();
        assert!(asked.has(&app, "running"));
        app.take(Incoming::Active { ids: vec![], epoch: app.runs.now() });
        assert!(!app.busy(ROOT) && !app.outstanding());
    }

    // Reading and asking again

    #[test]
    fn a_stopped_run_asks_again_for_its_approvals() {
        let (mut app, asked) = asking();
        event(&mut app, "permission.asked", approval(ROOT));
        asked.take(&app);
        event(&mut app, "session.execution.interrupted", json!({"reason": "user"}));
        assert!(asked.has(&app, "requests ses_root"));
    }

    #[test]
    fn a_message_written_elsewhere_reads_the_conversation_again() {
        let (mut app, asked) = asking();
        event(&mut app, "session.inbox.delivered", json!({"sessionID": "ses_other"}));
        assert_eq!(asked.take(&app), Vec::<String>::new(), "a conversation that was never opened isn't read");
        event(&mut app, "session.inbox.delivered", json!({}));
        assert_eq!(asked.take(&app), ["page ses_root"]);
    }

    #[test]
    fn a_new_connection_reads_everything_that_may_have_changed() {
        let (mut app, asked) = asking();
        exists(&mut app);
        app.take_info(session("ses_thread", Some(ROOT), "/work", 2));
        app.open("ses_thread", &mut Tx::default());
        app.family.learn("ses_waits", Some(ROOT));
        event(&mut app, "permission.asked", approval("ses_waits"));
        app.unread.insert(("ses_unread".into(), String::new()));
        app.take(Incoming::Messages { session: "ses_thread".into(), messages: Vec::new() });
        asked.take(&app);
        app.take(Incoming::Reconnected);
        let all = [
            "canvas ses_thread Read",
            "conversations",
            "page ses_root",
            "page ses_thread",
            "projects",
            "requests in /work",
            "requests ses_root",
            "requests ses_thread",
            "requests ses_unread",
            "requests ses_waits",
            "running",
            "threads ses_root",
        ];
        assert_eq!(asked.take(&app), all);
    }

    #[test]
    fn what_the_server_did_not_answer_is_asked_again() {
        let (mut app, asked) = asking();
        app.unread.insert((ROOT.into(), String::new()));
        app.take(Incoming::ActiveFailed(refused()));
        for path in ["/api/project", client::SESSION_INDEX_PATH, "/api/session/ses_root/message?limit=80&order=desc"] {
            app.take(Incoming::Failed(WireError::new("GET", path, WireKind::TimedOut)));
        }
        assert_eq!(app.problem, None, "it's said for as long as it lasts instead");
        assert_eq!(app.trouble().len(), 3);
        assert!(app.waits_unsure());
        assert!(app.outstanding());
        asked.take(&app);
        app.ask_again();
        assert_eq!(asked.take(&app), ["conversations", "page ses_root", "projects", "requests ses_root", "running"]);
        arrive(&mut app, Vec::new());
        app.take(Incoming::Messages { session: ROOT.into(), messages: Vec::new() });
        app.unread.clear();
        assert!(app.trouble().is_empty() && !app.outstanding());
    }

    #[test]
    fn a_slow_server_is_not_asked_twice_at_once() {
        let (mut app, asked) = asking();
        app.take(Incoming::Failed(WireError::new("GET", "/api/project", WireKind::TimedOut)));
        app.unread.insert((ROOT.into(), String::new()));
        for _ in 0..5 {
            app.ask_again();
        }
        assert_eq!(asked.take(&app), ["projects", "requests ses_root"]);
        event(&mut app, "project.updated", json!({}));
        assert_eq!(asked.take(&app), Vec::<String>::new());
        app.take(Incoming::Projects(Vec::new()));
        assert_eq!(asked.take(&app), ["projects"], "they changed after the question");
    }

    #[test]
    fn the_list_after_a_lost_connection_counts_as_newer_than_the_one_before() {
        let mut app = app();
        let (sender, epochs) = channel();
        app.link.as_mut().expect("attached").reads = async_queue("reads", move |request: Request| {
            if let Request::Sessions { epoch } = request {
                sender.send(epoch).ok();
            }
            std::future::ready(ControlFlow::Continue(()))
        });
        app.take(Incoming::Opened);
        app.take(Incoming::Reconnected);
        for name in ["old", "new"] {
            let mut info = session("ses_a", None, "/a", 1);
            info.title = name.into();
            let epoch = epochs.recv_timeout(Duration::from_secs(10)).expect("a list is asked for");
            app.take(Incoming::Sessions { sessions: vec![info], epoch });
        }
        assert_eq!(app.name("ses_a"), "new");
    }

    #[test]
    fn what_waits_is_known_after_a_first_try_that_failed() {
        let mut app = app();
        app.take(Incoming::Opened);
        app.take(Incoming::ActiveFailed(refused()));
        for (session, directory) in app.asking.clone() {
            let epoch = app.requests.next_read();
            let (permissions, forms) = (Ok(Vec::new()), Ok(Vec::new()));
            app.take(Incoming::Pending { session, directory: Some(directory), epoch, permissions, forms });
        }
        assert!(!app.waits_known());
        app.take(Incoming::Active { ids: Vec::new(), epoch: 0 });
        assert!(app.waits_known());
    }

    #[test]
    fn an_unknown_session_is_asked_about_until_it_is_known() {
        let (mut app, asked) = asking();
        event(&mut app, "permission.asked", approval("ses_new"));
        assert!(app.outstanding());
        assert_eq!(asked.take(&app), ["lookup ses_new"]);
        app.ask_again();
        assert_eq!(asked.take(&app), Vec::<String>::new(), "the first question may still be on its way");
        let long_ago = Instant::now().checked_sub(LOOKUP).expect("a computer that has run for 20 seconds");
        app.looked_up.insert("ses_new".into(), long_ago);
        app.ask_again();
        assert_eq!(asked.take(&app), ["lookup ses_new"]);
    }

    #[test]
    fn a_session_that_changes_while_it_is_asked_about_is_asked_about_once_more() {
        let (mut app, asked) = asking();
        for _ in 0..3 {
            event(&mut app, "session.renamed", json!({"sessionID": "ses_other"}));
        }
        assert_eq!(asked.take(&app), ["lookup ses_other"]);
        app.take(Incoming::Info(session("ses_other", None, "/work", 1)));
        assert_eq!(asked.take(&app), ["lookup ses_other"]);
        app.take(Incoming::Info(session("ses_other", None, "/work", 1)));
        assert_eq!(asked.take(&app), Vec::<String>::new());
    }

    #[test]
    fn a_failed_read_is_said_until_it_works() {
        let mut app = app();
        let pending = |permissions| Incoming::Pending {
            session: ROOT.into(),
            directory: Some(String::new()),
            epoch: 0,
            permissions,
            forms: Ok(Vec::new()),
        };
        app.take(pending(Err(refused())));
        app.take(Incoming::ActiveFailed(refused()));
        assert_eq!(app.trouble().len(), 2);
        app.take(pending(Ok(Vec::new())));
        assert_eq!(app.trouble().len(), 1, "the running sessions are still unknown");
        app.take(Incoming::Active { ids: vec![], epoch: 0 });
        assert!(app.trouble().is_empty());
    }

    #[test]
    fn nothing_is_said_to_wait_before_everything_that_runs_was_asked() {
        let mut app = app();
        app.take(Incoming::Active { ids: vec!["ses_other".into()], epoch: 0 });
        assert!(!app.waits_known());
        let epoch = app.requests.next_read();
        app.take(Incoming::Pending {
            session: "ses_other".into(),
            directory: Some(String::new()),
            epoch,
            permissions: Ok(Vec::new()),
            forms: Ok(Vec::new()),
        });
        assert!(app.waits_known());
    }

    // Requests

    #[test]
    fn a_click_right_after_an_approval_appeared_is_ignored() {
        let mut app = app();
        event(&mut app, "permission.asked", approval(ROOT));
        app.face_since = Some(Instant::now());
        app.dock_reply_permission("per_ses_root", "once");
        assert!(!app.requests.is_sent("per_ses_root"));
        app.face_since = Instant::now().checked_sub(TOO_SOON);
        app.dock_reply_permission("per_ses_root", "once");
        assert!(app.requests.is_sent("per_ses_root"));
    }

    #[test]
    fn a_click_right_after_switching_to_a_waiting_thread_is_ignored() {
        let mut app = app();
        app.take_info(session("ses_other", None, "/work", 1));
        event(&mut app, "permission.asked", approval("ses_other"));
        app.open("ses_other", &mut Tx::default());
        app.dock_reply_permission("per_ses_other", "once");
        assert!(!app.requests.is_sent("per_ses_other"));
    }

    #[test]
    fn a_question_nobody_can_answer_here_is_said() {
        let mut app = app();
        assert!(app.chat_trouble().is_empty());
        event(&mut app, "form.created", json!({"id": "frm_1", "sessionID": ROOT, "fields": []}));
        assert_eq!(app.chat_trouble().len(), 1);
        event(&mut app, "form.cancelled", json!({"id": "frm_1", "sessionID": ROOT}));
        assert!(app.chat_trouble().is_empty());
    }

    #[test]
    fn a_threads_request_shows_in_it_and_in_what_started_it() {
        let mut app = app();
        exists(&mut app);
        app.take_info(session("ses_thread", Some(ROOT), "/work", 2));
        app.take_info(session("ses_sibling", Some(ROOT), "/work", 3));
        app.take_info(session("ses_other", None, "/work", 4));
        event(&mut app, "permission.asked", approval("ses_thread"));
        let shows = |session: &str| !app.dock_pending(session).is_empty();
        assert!(shows(ROOT) && shows("ses_thread"));
        assert!(!shows("ses_sibling") && !shows("ses_other"));
        assert_eq!(app.state("ses_thread"), State::Waits);
        assert_eq!(app.state(ROOT), State::Idle, "its thread waits, not the conversation itself");
        assert_eq!(app.whole_state(ROOT), State::Waits);
    }

    // Switching

    #[test]
    fn a_conversation_keeps_its_text_and_stays_current_while_another_is_open() {
        let (mut app, asked) = asking();
        exists(&mut app);
        app.take_info(session("ses_other", None, "/elsewhere", 2));
        app.chat_mut().edit = TextEdit::new("half a thought");
        asked.take(&app);
        app.open("ses_other", &mut Tx::default());
        assert_eq!(
            asked.take(&app),
            [
                "canvas ses_other Read",
                "page ses_other",
                "requests in /elsewhere",
                "requests ses_other",
                "threads ses_other"
            ]
        );
        assert_eq!(app.chat().edit.text, "");
        step(&mut app, "msg_2");
        app.open(ROOT, &mut Tx::default());
        assert_eq!(app.chat().edit.text, "half a thought");
        assert_eq!(app.chat().talk.messages.len(), 1);
        assert!(!asked.has(&app, "page ses_root"), "it was kept current");
    }

    #[test]
    fn a_message_that_was_not_sent_goes_back_where_it_was_written() {
        let mut app = app();
        exists(&mut app);
        let id = say(&mut app, "hello");
        app.take_info(session("ses_other", None, "/work", 2));
        app.open("ses_other", &mut Tx::default());
        app.take(Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
        assert_eq!(app.chat().edit.text, "");
        assert!(app.chat_trouble().is_empty(), "{:?}", app.chat_trouble());
        app.open(ROOT, &mut Tx::default());
        assert_eq!(app.chat().edit.text, "hello");
        assert_eq!(app.chat_trouble().len(), 1);
    }

    #[test]
    fn a_project_opens_as_it_was_left() {
        let mut app = app();
        arrive(
            &mut app,
            vec![session("ses_old", None, "/a", 1), session("ses_new", None, "/a", 2), session("ses_b", None, "/b", 3)],
        );
        let tx = &mut Tx::default();
        app.open_project("/a", tx);
        assert_eq!(app.chat().id, "ses_new", "the latest one at first");
        app.open("ses_old", tx);
        app.open_project("/b", tx);
        assert_eq!(app.home(), "/b");
        app.open_project("/a", tx);
        assert_eq!(app.chat().id, "ses_old");
    }

    #[test]
    fn a_new_conversation_starts_in_the_projects_folder_and_is_reused_while_it_is_empty() {
        let (mut app, asked) = asking();
        arrive(&mut app, vec![session("ses_a", None, "/a", 1)]);
        let tx = &mut Tx::default();
        app.open_new("/a".into(), tx);
        let id = app.chat().id.clone();
        app.open("ses_a", tx);
        app.open_new("/a".into(), tx);
        assert_eq!(app.chat().id, id);
        say(&mut app, "hello");
        assert!(asked.has(&app, &format!("start {id} in /a")));
        app.open_new("/a".into(), tx);
        assert_ne!(app.chat().id, id);
    }

    #[test]
    fn projects_keep_their_order_and_the_started_folder_is_among_them() {
        let mut app = app();
        let sessions = vec![session("ses_a", None, "/a", 1), session("ses_b", None, "/b", 2)];
        app.take(Incoming::Sessions { sessions: sessions.clone(), epoch: 0 });
        assert!(app.projects.order().is_empty(), "the projects aren't known yet");
        arrive(&mut app, sessions);
        assert_eq!(app.projects.order(), ["/b", "/a", "/work"]);
        event(&mut app, "session.execution.started", json!({"sessionID": "ses_a"}));
        app.take_info(session("ses_a", None, "/a", 9));
        assert_eq!(app.projects.order(), ["/b", "/a", "/work"]);
        assert_eq!((app.working("/a"), app.working("/b")), (1, 0));
    }

    #[test]
    fn a_folder_inside_the_started_repository_is_not_a_project_of_its_own() {
        let mut app = app();
        let repository = json!({"id": "p", "canonical": "/", "vcs": "git", "time": {}});
        app.take(Incoming::Projects(vec![parse_project(&repository).unwrap()]));
        app.take(Incoming::Sessions { sessions: Vec::new(), epoch: 0 });
        assert_eq!(app.projects.order(), ["/"]);
    }

    #[test]
    fn a_reply_is_new_until_it_was_on_screen() {
        let (mut app, asked) = asking();
        let mut done = session("ses_a", None, "/a", 1);
        done.idle = opencode_kit::model::OptTimestamp::from_option(Some(5));
        arrive(&mut app, vec![done]);
        assert_eq!(app.state("ses_a"), State::NewReply);
        app.open("ses_a", &mut Tx::default());
        app.mark_viewed();
        assert_eq!(app.state("ses_a"), State::NewReply, "its messages aren't here yet");
        app.take(Incoming::Messages { session: "ses_a".into(), messages: Vec::new() });
        asked.take(&app);
        app.mark_viewed();
        app.mark_viewed();
        assert_eq!(asked.take(&app), ["view ses_a"]);
        assert_eq!(app.state("ses_a"), State::Idle);
    }

    // What goes away or fails while the person looks elsewhere

    fn delete(app: &mut App, session: &str) {
        event(app, "session.deleted", json!({"sessionID": session}));
        app.leave_deleted(&mut Tx::default());
    }

    #[test]
    fn a_threads_conversation_that_was_deleted_can_not_be_opened_and_says_so() {
        let mut app = app();
        arrive(&mut app, vec![session("ses_a", None, "/a", 1)]);
        app.take_info(session("ses_thread", Some("ses_a"), "/a", 2));
        let tx = &mut Tx::default();
        app.open("ses_thread", tx);
        delete(&mut app, "ses_a");
        assert!(!app.can_open("ses_a"));
        app.open("ses_a", tx);
        assert_eq!(app.chat().id, "ses_thread");
        assert!(app.problem.is_some());
    }

    #[test]
    fn a_deleted_conversation_is_not_opened_again() {
        let mut app = app();
        arrive(&mut app, vec![session("ses_a", None, "/a", 1), session("ses_b", None, "/a", 2)]);
        let tx = &mut Tx::default();
        app.open("ses_b", tx);
        app.open_start(tx);
        delete(&mut app, "ses_b");
        assert_eq!(app.page, Page::Start);
        assert!(app.chat_of("ses_b").is_none());
        app.open("ses_a", tx);
        app.open_project("/a", tx);
        assert_eq!(app.chat().id, "ses_a");
    }

    #[test]
    fn text_written_in_a_conversation_that_was_deleted_moves_to_a_new_one() {
        let mut app = app();
        exists(&mut app);
        let id = say(&mut app, "on its way");
        app.chat_mut().edit = TextEdit::new("half a thought");
        delete(&mut app, ROOT);
        assert_ne!(app.chat().id, ROOT);
        assert_eq!(app.chat().edit.text, "on its way\n\nhalf a thought");
        assert_eq!(app.chat_trouble().len(), 1);
        app.take(Incoming::SendFailed { session: ROOT.into(), id, error: refused() });
        assert!(app.info().is_none(), "the next message starts it");

        exists(&mut app);
        app.open(ROOT, &mut Tx::default());
        app.chat_mut().edit = TextEdit::new("another thought");
        app.open_new("/elsewhere".into(), &mut Tx::default());
        delete(&mut app, ROOT);
        let drafts: Vec<&str> = app.drafts("/work").into_iter().map(|chat| &*chat.edit.text).collect();
        assert_eq!(drafts, ["another thought", "on its way\n\nhalf a thought"]);
    }

    #[test]
    fn a_conversation_deleted_out_of_sight_leaves_no_empty_one_behind() {
        let mut app = app();
        arrive(&mut app, vec![session("ses_a", None, "/a", 1), session("ses_b", None, "/a", 2)]);
        let tx = &mut Tx::default();
        app.open("ses_b", tx);
        app.open_start(tx);
        delete(&mut app, "ses_b");
        app.open_project("/a", tx);
        assert_eq!(app.chat().id, "ses_a");
    }

    #[test]
    fn a_new_conversation_says_nothing_about_a_deleted_one() {
        let mut app = app();
        exists(&mut app);
        delete(&mut app, ROOT);
        assert_eq!(app.chat_trouble().len(), 1);
        let instead = app.chat().id.clone();
        app.chat_mut().edit = TextEdit::new("a new thought");
        assert_eq!(app.state(&instead), State::Draft, "nothing was sent");
        app.open_new("/work".into(), &mut Tx::default());
        assert!(app.chat_trouble().is_empty());
    }

    #[test]
    fn a_deleted_thread_makes_way_for_its_conversation() {
        let mut app = app();
        exists(&mut app);
        app.take_info(session("ses_thread", Some(ROOT), "/work", 2));
        app.open("ses_thread", &mut Tx::default());
        delete(&mut app, "ses_thread");
        assert_eq!(app.chat().id, ROOT);
        app.open("ses_thread", &mut Tx::default());
        assert_eq!(app.chat().id, ROOT);
    }

    #[test]
    fn a_thread_and_its_conversation_can_be_deleted_at_once() {
        let mut app = app();
        exists(&mut app);
        app.take_info(session("ses_thread", Some(ROOT), "/work", 2));
        app.open("ses_thread", &mut Tx::default());
        event(&mut app, "session.deleted", json!({"sessionID": "ses_thread"}));
        delete(&mut app, ROOT);
        assert!(app.info().is_none() && app.writes());
    }

    #[test]
    fn new_conversations_whose_message_was_not_sent_are_listed() {
        let mut app = app();
        arrive(&mut app, vec![session("ses_a", None, "/a", 1)]);
        let tx = &mut Tx::default();
        let sent = ["one", "two"].map(|text| {
            app.open_new("/a".into(), tx);
            (app.chat().id.clone(), say(&mut app, text))
        });
        app.open_start(tx);
        for (session, id) in sent.clone() {
            app.take(Incoming::SendFailed { session, id, error: refused() });
        }
        let listed: Vec<(String, State)> =
            app.going_on("/a").into_iter().map(|(session, state)| (app.name(session), state)).collect();
        let [one, two, a] = ["one", "two", "ses_a"].map(str::to_owned);
        assert_eq!(listed, [(two, State::Unsent), (one, State::Unsent), (a, State::Idle)]);
        app.open_new("/a".into(), tx);
        assert!(!app.chat().has_text(), "the person asked for a new one");
        app.open(&sent[0].0, tx);
        assert_eq!(app.chat().edit.text, "one");
    }

    #[test]
    fn messages_that_could_not_be_read_again_are_said_to_be_missing() {
        let (mut app, asked) = asking();
        exists(&mut app);
        app.take(Incoming::Messages { session: ROOT.into(), messages: Vec::new() });
        let page = "/api/session/ses_root/message?limit=80&order=desc";
        app.take(Incoming::Failed(WireError::new("GET", page, WireKind::TimedOut)));
        assert_eq!(app.chat_trouble().len(), 1);
        assert!(app.outstanding());
        asked.take(&app);
        app.ask_again();
        app.ask_again();
        assert_eq!(asked.take(&app), ["page ses_root"]);
    }

    #[test]
    fn an_error_the_person_has_seen_makes_room_for_news() {
        let mut app = app();
        let ended = |id: &str, viewed: Option<i64>, outcome| {
            let mut ended = session(id, None, "/a", 1);
            ended.outcome = outcome;
            ended.idle = opencode_kit::model::OptTimestamp::from_option(Some(2));
            ended.viewed = opencode_kit::model::OptTimestamp::from_option(viewed);
            ended
        };
        arrive(
            &mut app,
            vec![
                ended("ses_seen", Some(2), SessionOutcome::Failed),
                ended("ses_reply", None, SessionOutcome::Succeeded),
                ended("ses_error", None, SessionOutcome::Failed),
            ],
        );
        let all = [("ses_error", State::Failed), ("ses_reply", State::NewReply), ("ses_seen", State::Idle)];
        assert_eq!(app.going_on("/a"), all);
    }

    #[test]
    fn a_window_in_the_background_reads_nothing() {
        let (mut app, asked) = asking();
        let mut done = session("ses_a", None, "/a", 1);
        done.idle = opencode_kit::model::OptTimestamp::from_option(Some(5));
        arrive(&mut app, vec![done]);
        app.open("ses_a", &mut Tx::default());
        app.take(Incoming::Messages { session: "ses_a".into(), messages: Vec::new() });
        app.focused = false;
        app.mark_viewed();
        assert!(!asked.has(&app, "view ses_a"));
        app.focused = true;
        app.mark_viewed();
        assert!(asked.has(&app, "view ses_a"));
        // The server may not have heard of it.
        app.take(Incoming::Reconnected);
        app.mark_viewed();
        assert!(asked.has(&app, "view ses_a"));
    }

    // Other projects

    #[test]
    fn a_new_conversation_does_not_run_with_what_another_project_offers() {
        let mut app = app();
        app.pickers.load_providers(&json!([{"id": "p", "name": "P"}]));
        app.pickers.load_config(&json!([{"info": {"model": "p/m"}, "model": "p/m"}]));
        let agents = json!([{"id": "only-here", "name": "only-here", "mode": "primary"}]);
        app.pickers.load_live(&json!([{"id": "m", "providerID": "p", "name": "M"}]), &agents);
        let here = app.picked_choice();
        assert_eq!(here.0.as_deref(), Some("only-here"));
        let tx = &mut Tx::default();
        app.open_new("/b".into(), tx);
        assert_eq!(app.picked_choice(), (None, None), "the server uses its defaults");
        app.open_new("/work".into(), tx);
        assert_eq!(app.picked_choice(), here);
    }

    #[test]
    fn a_question_without_a_conversation_opens_where_it_can_be_answered() {
        let mut app = App::new(Launch {
            server: Server::new("http://127.0.0.1:9"),
            directory: "/repo/sub".into(),
            conversation: Conversation::New { id: ROOT.into() },
            start: true,
        });
        app.attach(asking().0.link.take().expect("attached"));
        let repository = json!({"id": "p", "canonical": "/repo", "vcs": "git", "time": {}});
        app.take(Incoming::Projects(vec![parse_project(&repository).unwrap()]));
        let field = json!({"key": "k", "type": "string", "title": "Color", "description": "Which color?"});
        let place = json!({"directory": "/repo"});
        event(
            &mut app,
            "form.created",
            json!({"id": "frm_1", "sessionID": GLOBAL, "fields": [field], "location": place}),
        );
        app.open_request("frm_1", &mut Tx::default());
        assert_eq!(app.dock_pending(&app.chat().id).len(), 1);
    }

    #[test]
    fn questions_of_tools_are_read_wherever_an_agent_runs() {
        let (mut app, asked) = asking();
        app.take(Incoming::Active { ids: vec!["ses_a".into()], epoch: 0 });
        assert!(!asked.has(&app, "requests in /a"), "where it runs isn't known yet");
        app.take(Incoming::Info(session("ses_a", None, "/a", 1)));
        assert!(asked.has(&app, "requests in /a"));
        app.take_info(session("ses_a", None, "/a", 1));
        assert!(!asked.has(&app, "requests in /a"), "events tell from then on");
    }

    #[test]
    fn a_pick_is_let_go_of_once_it_runs_even_in_the_background() {
        let mut app = app();
        exists(&mut app);
        let model = opencode_kit::model::ModelRef { id: "x".into(), provider: "p".into(), variant: String::new() };
        let effort = opencode_pickers::Effort::Chosen;
        let pick = opencode_pickers::Selection { model, agent: "build".into(), effort };
        app.pickers.selections.insert(ROOT.into(), pick);
        app.take_info(session("ses_other", None, "/work", 2));
        app.open("ses_other", &mut Tx::default());
        for model in ["x", "y"] {
            app.take_info(parse_session(&json!({
                "id": ROOT, "title": "t", "agent": "build", "model": {"id": model, "providerID": "p"},
                "location": {"directory": "/work"}, "time": {"created": 1, "updated": 1},
            })));
        }
        app.open(ROOT, &mut Tx::default());
        assert_eq!(app.selection().model.id, "y", "it was changed elsewhere");
    }

    // Threads

    #[test]
    fn a_fork_is_heard_of() {
        let (mut app, asked) = asking();
        event(&mut app, "session.forked", json!({"sessionID": "ses_fork", "parentID": ROOT}));
        assert_eq!(asked.take(&app), ["lookup ses_fork"]);
    }

    #[test]
    fn threads_that_are_gone_are_asked_about() {
        let (mut app, asked) = asking();
        exists(&mut app);
        for id in ["ses_kept", "ses_gone"] {
            app.take_info(session(id, Some(ROOT), "/work", 2));
        }
        let kept = vec![session("ses_kept", Some(ROOT), "/work", 2)];
        app.take(Incoming::Children { parent: ROOT.into(), sessions: kept });
        assert_eq!(asked.take(&app), ["lookup ses_gone"]);
        app.take(Incoming::LookupMissing("ses_gone".into()));
        assert_eq!(app.threads(ROOT).len(), 1);
    }

    #[test]
    fn threads_that_do_not_arrive_are_said_to_be_missing() {
        let mut app = app();
        exists(&mut app);
        assert_eq!(app.threads_note(ROOT), None);
        app.read_threads(ROOT.into());
        assert_eq!(app.threads_note(ROOT), Some("Loading the threads"));
        let long_ago = Instant::now().checked_sub(LOOKUP).expect("a computer that has run for 20 seconds");
        app.threads_asked.insert(ROOT.into(), long_ago);
        app.ask_again();
        assert_ne!(app.threads_note(ROOT), Some("Loading the threads"));
        app.take(Incoming::Children { parent: ROOT.into(), sessions: Vec::new() });
        assert_eq!(app.threads_note(ROOT), None);
    }

    #[test]
    fn a_thread_does_not_get_the_keyboard_when_its_request_was_answered() {
        let mut app = app();
        exists(&mut app);
        app.take_info(session("ses_thread", Some(ROOT), "/work", 2));
        event(&mut app, "permission.asked", approval("ses_thread"));
        let tx = &mut Tx::default();
        app.open("ses_thread", tx);
        event(&mut app, "permission.replied", json!({"sessionID": "ses_thread", "requestID": "per_ses_thread"}));
        app.poll_dock(tx);
        assert!(!app.chat().edit.focused);
    }

    // Text as it's written

    #[test]
    fn text_that_streams_on_after_a_lost_connection_waits_for_the_whole() {
        let mut app = app();
        exists(&mut app);
        step(&mut app, "msg_2");
        let delta = |text: &str| {
            Incoming::Delta(StreamDelta {
                kind: DeltaKind::Text,
                session_id: ROOT.into(),
                assistant_message_id: "msg_2".into(),
                ordinal: Some(0),
                part_id: None,
                delta: text.into(),
                location: None,
                hub_at_us: None,
            })
        };
        event(&mut app, "session.text.started", json!({"assistantMessageID": "msg_2", "ordinal": 0}));
        app.take(delta("Hello, "));
        app.take(Incoming::StreamDown(refused()));
        app.take(Incoming::Reconnected);
        app.take(delta("there"));
        assert_eq!(reply(&app), "Hello, ");
        let whole = json!({"assistantMessageID": "msg_2", "ordinal": 0, "text": "Hello, you there"});
        event(&mut app, "session.text.ended", whole);
        assert_eq!(reply(&app), "Hello, you there");
    }

    fn reply(app: &App) -> String {
        let Some(Message::Assistant(reply)) = app.chat().talk.messages.last() else { panic!("no reply") };
        let text = reply.parts.iter().filter_map(|part| match part {
            Part::Text { text, .. } => Some(text.to_string()),
            _ => None,
        });
        text.collect()
    }

    // The canvas

    fn canvas_event(app: &mut App, revision: u64, file: &str) {
        let pane = json!({"kind": "pane", "id": "1", "shown": revision, "file": file});
        let data = json!({"session": ROOT, "canvas": {"revision": revision, "next": 2, "root": pane}});
        app.take_event(canvas::CHANGED, &data);
    }

    const READ: &str = "canvas ses_root Read";

    #[test]
    fn a_canvas_is_read_when_its_conversation_opens_and_after_a_lost_connection() {
        let (mut app, asked) = asking();
        app.take(Incoming::Opened);
        arrive(&mut app, vec![session(ROOT, None, "/work", 1)]);
        assert!(asked.has(&app, READ));
        canvas_event(&mut app, 1, "a.md");
        app.show(ROOT.into(), &mut Tx::default());
        assert!(!asked.has(&app, READ), "events keep it current");
        app.take(Incoming::Reconnected);
        assert!(asked.has(&app, READ));
        assert_eq!(app.canvases.get(ROOT).unwrap().panes()[0].file, "a.md");
    }

    #[test]
    fn a_canvas_goes_with_its_conversation() {
        let mut app = app();
        exists(&mut app);
        canvas_event(&mut app, 1, "a.md");
        event(&mut app, "session.deleted", json!({}));
        assert!(app.canvases.get(ROOT).is_none());
    }

    #[test]
    fn a_canvas_this_app_does_not_understand_is_said() {
        let mut app = app();
        app.take_event(canvas::CHANGED, &json!({"session": ROOT, "canvas": {"revision": 1, "root": {"kind": "tv"}}}));
        assert!(app.problem.unwrap().starts_with("The canvas didn't change"));
    }

    #[test]
    fn links_lead_to_the_web_or_into_the_project_and_nowhere_else() {
        use opencode_feature_files::FilesHost;
        let (mut app, asked) = asking();
        let mut tx = Tx::default();
        for link in ["/etc/passwd", "~/.ssh/id_ed25519", "file:///etc/passwd", "/work/../etc/passwd"] {
            app.problem = None;
            assert!(app.plugin_open_link(link, &mut tx), "{link}");
            assert!(app.problem.as_ref().unwrap().contains(link));
        }
        for link in ["ssh://host", "javascript:alert(1)", "vscode://file/etc/passwd"] {
            app.problem = None;
            app.open_web(link, &mut tx);
            assert!(app.problem.take().unwrap().contains(link));
        }
        for link in ["https://example.org", "/work/docs/a.md", "docs/a.md", "#rules"] {
            assert!(!app.plugin_open_link(link, &mut tx), "{link}");
        }
        assert_eq!(app.problem, None);
        let tab = format!("file:{}", opencode_feature_files::data::file_tab_id("docs/a.md"));
        app.open_side_tab(ROOT, &tab, false, false, false, &mut tx);
        assert!(asked.has(&app, "canvas ses_root Show { file: \"docs/a.md\" }"));
    }

    fn follow(app: &mut App, tab: &str) {
        opencode_feature_files::FilesHost::open_side_tab(app, ROOT, tab, false, false, true, &mut Tx::default());
    }

    #[test]
    fn a_link_to_a_folder_says_that_the_canvas_shows_only_files() {
        let (mut app, asked) = asking();
        follow(&mut app, opencode_feature_files::data::OPEN_TAB_KEY);
        assert!(app.problem.as_ref().unwrap().contains("folder"));
        assert_eq!(asked.take(&app), [""; 0]);
    }

    #[test]
    fn a_window_with_room_for_one_shows_the_file_a_person_opened_but_not_what_an_agent_shows() {
        let mut app = app();
        exists(&mut app);
        canvas_event(&mut app, 1, "a.md");
        app.page = Page::Talk;
        assert!(app.place_files(&mut Tx::default()));
        assert!(!app.canvas_first);
        follow(&mut app, &opencode_feature_files::data::file_tab_key("a.md"));
        assert!(app.canvas_first);
    }

    #[test]
    fn a_link_beside_a_file_may_name_lines() {
        use opencode_feature_files::FilesHost;
        let mut app = app();
        for link in ["../src/app.rs:12", "app.rs:12-20", "app.rs:12:5", "../../outside.md"] {
            assert!(!app.plugin_open_link(link, &mut Tx::default()), "{link}");
        }
        assert_eq!(app.problem, None);
        assert!(app.plugin_open_link("/etc/passwd:3", &mut Tx::default()));
        assert!(app.plugin_open_link("file:///etc/passwd:3", &mut Tx::default()));
    }

    #[test]
    fn an_old_canvas_that_could_not_be_read_again_is_said() {
        let mut app = app();
        exists(&mut app);
        canvas_event(&mut app, 1, "a.md");
        assert!(app.chat_trouble().is_empty(), "{:?}", app.chat_trouble());
        let ask = app.canvases.ask(ROOT, "/work", Ask::Read);
        app.canvases.answered(Answer::failed(ask, "no answer"));
        assert_eq!(app.chat_trouble(), ["The canvas may have changed since: no answer"]);
        canvas_event(&mut app, 2, "a.md");
        assert!(app.chat_trouble().is_empty());
    }
}
