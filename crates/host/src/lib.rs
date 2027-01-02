//! What a part of the window can ask of the window around it ([`Host`]), and a window for scenes and tests that needs no
//! server ([`Stage`]).
//!
//! Every part is built the same way:
//!
//! - its crate has a `State`, and a trait of its own on top of [`Host`] that hands the state out, such as
//!   `ConversationHost`;
//! - its functions are generic over that trait: `view` draws, `hear` takes in an update that isn't in the [`Store`],
//!   `poll` runs before each frame, and `key` gets the keys that nothing with the focus took;
//! - `scenes()` lists its scenes for the gallery;
//! - `crates/app/src/parts/<part>.rs` implements the trait for the real window and calls those functions.

pub mod keys;
#[cfg(not(target_arch = "wasm32"))]
pub mod random;
mod scene;
mod stage;
pub mod trace;

pub use scene::Scene;
pub use stage::{Done, Drawn, Stage, click, draw, words};

use look::Look;
use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use types::{Command, Draft, Item, Settings, Store, Ticket, Time, tracker};

/// What stands in a field and went nowhere yet, such as a reply that somebody is writing. A part hands out its own with
/// `fields`, and takes back with `take_field` what an earlier window left. In between, the window keeps them, whether it
/// closes or crashes (`crates/app/src/crash.rs`). The text box has its own way, because a message has files too.
///
/// It is written to the disk as it is, so nothing secret may be in one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// Which field it is: its kind, and what it belongs to, such as a session and a message. No two have the same.
    pub of: Vec<String>,
    pub words: String,
}

impl Field {
    /// `None` when nothing is written in it.
    pub fn new(of: &[&str], words: &str) -> Option<Field> {
        let of = of.iter().map(|part| (*part).to_owned()).collect();
        (!words.trim().is_empty()).then(|| Field { of, words: words.to_owned() })
    }

    /// What it is and belongs to, to match on.
    pub fn of(&self) -> Vec<&str> {
        self.of.iter().map(String::as_str).collect()
    }

    /// The words, with `there` behind them when that has others: two windows can leave something for one field.
    pub fn before(&self, there: &str) -> String {
        match there.trim() {
            "" => self.words.clone(),
            _ if self.words.trim() == there.trim() => self.words.clone(),
            _ => format!("{}\n\n{there}", self.words),
        }
    }
}

/// The window, as each part sees it.
pub trait Host: Sized + 'static {
    // What there is to draw

    fn look(&self) -> &Look;

    /// What is known of the pages that were drawn, for [`look::page()`].
    fn pages(&self) -> &look::Pages;

    /// Everything that the harness and the tracker said.
    fn store(&self) -> &Store;

    /// What the person wrote and hasn't sent. The text box keeps it.
    fn drafts(&self) -> Vec<Draft>;

    /// What the user chose for the whole app.
    fn settings(&self) -> &Settings;

    /// What the part `part` kept with [`Self::keep`], also in an earlier window.
    fn kept(&self, part: &str) -> Option<&Value>;

    /// Where the window is.
    fn place(&self) -> Place;

    /// Seconds since the window opened, for motion.
    fn clock(&self) -> f64;

    /// The time of day.
    fn now(&self) -> Time;

    // What the person does

    /// Asks the harness for something. Its answer comes to `hear` with the same ticket.
    fn send(&mut self, command: Command) -> Ticket;

    /// Asks the tracker for a change. Its answer comes to `hear_tracker` with the same ticket.
    fn save(&mut self, change: tracker::Change) -> Ticket;

    /// Replaces the settings, and stores them.
    fn change_settings(&mut self, settings: Settings);

    /// Stores something small for the part `part`, such as groups, what was put away or drafts, in place of what it kept
    /// before. It isn't for each key that is typed: every call writes a file.
    fn keep(&mut self, part: &str, what: Value);

    /// An id for a message, for [`types::Prompt::id`] and [`Command::Tell`].
    fn message_id(&self) -> String;

    /// Goes elsewhere in the window.
    fn go(&mut self, place: Place, tx: &mut Tx);

    /// Shows something on the display of the open session.
    fn show(&mut self, item: Item, how: Beside, tx: &mut Tx);

    /// Puts something into the text box of `session`, behind what is there. A thread mostly has none: then it goes to the
    /// conversation above it, with the thread's name in front.
    fn insert(&mut self, session: &str, insert: Insert, tx: &mut Tx);

    /// Takes words or a file that [`Self::insert`] put there out again. What the person has changed since stays.
    fn take_out(&mut self, session: &str, inserted: &Insert);

    /// Follows a link in something that an agent wrote in `session`. Only the web, mail and files of the project are
    /// opened, and the settings say where. `other` is for Ctrl and a click: a web page opens in the other place this once.
    /// The link may be relative to the file `in_file`.
    fn follow(&mut self, session: &str, link: &str, in_file: Option<&str>, other: bool, tx: &mut Tx);

    /// Tells the person what went wrong. It stays until they close it.
    fn say(&mut self, problem: String);

    /// The link that has the keyboard: Rune's path of the text that it is in, and where it leads. `None` when the keyboard
    /// is elsewhere, or came there by a click.
    fn focused_link(&self) -> Option<(&str, &str)> {
        None
    }

    /// What the conversation `session` will be called, which the harness doesn't have yet. `None`: the harness names it.
    fn starts_as(&self, _session: &str) -> Option<String> {
        None
    }

    /// Whether the first message of `session` can go out now, which is asked right before. When it can't, the window says why,
    /// and whoever asked keeps the words.
    fn may_begin(&mut self, _session: &str, _tx: &mut Tx) -> bool {
        true
    }

    // Made of the above

    /// What the person wrote for `session` and hasn't sent.
    fn draft(&self, session: &str) -> Option<Draft> {
        self.drafts().into_iter().find(|draft| draft.session == session)
    }

    /// The name of a conversation or a thread: its title, or what one that the harness doesn't have yet will be
    /// called, or its first words.
    fn name(&self, session: &str) -> String {
        let title = match self.store().session(session) {
            Some(session) => Some(session.title.trim().to_owned()).filter(|title| !title.is_empty()),
            None => self.starts_as(session).or_else(|| self.draft(session)?.words),
        };
        title.unwrap_or_else(|| "New channel".to_owned())
    }
}

/// Whether the home folder of the person is in `folder`, or is it.
pub fn holds_home(folder: &std::path::Path) -> bool {
    homes().any(|home| home.starts_with(folder))
}

pub fn is_home(folder: &std::path::Path) -> bool {
    homes().any(|home| home == folder)
}

/// The names of the home folder. On some systems its usual one is a link.
fn homes() -> impl Iterator<Item = std::path::PathBuf> {
    let homes = std::env::home_dir().into_iter().flat_map(|home| [home.canonicalize().ok(), Some(home)]);
    homes.flatten().filter(|home| !home.as_os_str().is_empty())
}

/// Somewhere in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The start screen.
    Home,
    /// The project in this folder, as it was left.
    Project(String),
    /// A new conversation in the project in this folder.
    New(String),
    /// The main channel of the project in this folder, begun again. It is refused while its threads still need it.
    Afresh(String),
    /// A conversation or a thread.
    Session(String),
    /// A message, which gets scrolled to.
    Message(tracker::MessageRef),
    /// The session where this request can be answered.
    Request(String),
    /// The page about limits, tokens and cost.
    Usage,
    Settings,
    /// What agents have to work with in the project in this folder, or, without one, in all projects.
    Setup(Option<String>),
    /// What the app itself needs from this computer.
    SetUp,
    /// The accounts at services with models, with this service open to sign in to.
    Accounts(Option<String>),
}

impl Place {
    /// What kind of place it is, without which project or conversation: see [`trace`].
    pub fn kind(&self) -> &'static str {
        match self {
            Place::Home => "home",
            Place::Project(_) => "a project",
            Place::New(_) => "a new conversation",
            Place::Afresh(_) => "a main channel begun again",
            Place::Session(_) => "a conversation",
            Place::Message(_) => "a message",
            Place::Request(_) => "a request",
            Place::Usage => "usage",
            Place::Settings => "settings",
            Place::Setup(_) => "what agents work with",
            Place::SetUp => "what the app needs",
            Place::Accounts(_) => "accounts",
        }
    }
}

/// Where something new is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Beside {
    /// As a tab, or where it is already.
    #[default]
    Tab,
    /// Beside what is open, when both have room.
    Side,
    /// In a dialog over the window, so the display stays as it is.
    Over,
}

/// What another part of the window puts into the text box.
#[derive(Clone, Debug, PartialEq)]
pub enum Insert {
    /// Words, such as those of a message that is quoted.
    Text(String),
    /// A file of the session's folder, as a chip.
    File(String),
    /// A picture or another file with its content.
    Attachment(types::Attachment),
    /// A comment on lines of a file or of a change. All of them go out as one message.
    Comment { path: String, lines: (u32, u32), text: String },
}
