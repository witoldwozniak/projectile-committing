//! The display: what the user and the agents look at beside the chat, in tabs, with two of them side by side when the
//! window has room. This crate belongs to the "Display" part of docs/plan.md, and `README.md` says how it works and where
//! an editor plugs in.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use host::{Beside, Host, Place, Scene};
use rune::{El, KeyEvent, Tx, Waker};
use rune_core::time::Instant;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use types::{Attachment, Command, Item, Profile, Refusal, Ticket, Time, Update, tracker};

mod attached;
mod browse;
mod canvas;
mod changes;
mod comment;
pub mod copies;
mod discard;
#[cfg(not(target_arch = "wasm32"))]
mod engine;
mod files;
mod filing;
mod folder;
mod frame;
#[cfg(not(target_arch = "wasm32"))]
mod gate;
mod held;
mod kind;
mod links;
mod merge;
mod offers;
mod opened;
mod recent;
mod scenes;
#[cfg(not(target_arch = "wasm32"))]
mod share;
mod shared;
mod shortcuts;
mod shown;
mod tabs;
#[cfg(not(target_arch = "wasm32"))]
mod term;
mod terminals;
mod texts;
#[cfg(not(target_arch = "wasm32"))]
mod trouble;
#[cfg(not(target_arch = "wasm32"))]
mod web;
// The browser and the terminal need the computer. The phone gets a note in their place.
#[cfg(target_arch = "wasm32")]
#[path = "elsewhere/term.rs"]
mod term;
#[cfg(target_arch = "wasm32")]
#[path = "elsewhere/web.rs"]
mod web;

pub use canvas::{Ask, By, Canvas, Canvases, How, Missing, Question, Shared as SharedTerminal, Side, Tab};
#[cfg(not(target_arch = "wasm32"))]
pub use engine::count_window;
pub use files::{Drawn, Id, Raw, typing};
pub use frame::{layer, name_of, parts, view};
pub use held::{poll as hold, sent, unfocus};
pub use links::{Leads, follow, leads};
pub use merge::{Clash, Keep, Merged, merge};
pub use offers::{More, is_open, leave, offers, open as open_empty};
pub use opened::{
    Focus, Leaves, Writable, closed_over, is_opening, leaves_keyboard, let_go, opens_page, press, writable,
};
pub use scenes::scenes;
pub use shared::{Next, QUIET, Shared};
pub use shortcuts::{Pressed, press as shortcut};
pub use shown::record;
#[cfg(not(target_arch = "wasm32"))]
pub use terminal::{TerminalConfig, TerminalSession};
#[cfg(not(target_arch = "wasm32"))]
pub use web::ime;
#[cfg(not(target_arch = "wasm32"))]
pub use web::{ask_all as ask_pages, unsaved as unsaved_pages};
pub use web::{own_key, own_page};

/// How long to wait before asking again for a display that didn't load.
const ASK_AGAIN: Duration = Duration::from_secs(3);

/// What the display itself keeps, for every session.
#[derive(Default)]
pub struct State {
    pub canvases: Canvases,
    files: files::Files,
    folders: folder::Folders,
    changes: changes::All,
    discards: discard::Discards,
    browse: browse::Browse,
    filing: filing::Filing,
    recent: recent::Recent,
    attached: attached::Attached,
    looks: terminals::Looks,
    /// Which terminal each name on a tab means.
    names: terminals::Names,
    opened: Option<opened::Opened>,
    leaves_keyboard: Option<opened::Leaves>,
    closes_over: Option<Vec<opened::Writable>>,
    /// The terminal that the user typed into last, by its id, in each session.
    used: HashMap<String, String>,
    before: shortcuts::Before,
    /// What the user closed, by its session, the last one at the end.
    closed: Vec<(String, Item)>,
    dragged: tabs::Dragged,
    /// What was asked of the harness and isn't answered yet.
    asked: HashMap<Ticket, Asked>,
    comments: comment::Comments,
    copies: copies::Copies,
    /// What stands in the dialog over the window, and in which session.
    over: Option<(String, Item)>,
    /// On which side the sheet with what can be opened is, by session.
    plus: HashMap<String, usize>,
    /// The conversations whose display the user opened while nothing was on it.
    asked_for: HashSet<String>,
    /// Where each view of a file in an editor went to last, by its session and tab.
    went: HashMap<(String, Option<String>), Went>,
    /// The address that the user writes for a new page.
    address: rune::TextEdit,
    /// This was entered there, and no page of the web has it.
    refused: Option<String>,
    web: web::Web,
    #[cfg(not(target_arch = "wasm32"))]
    terminals: term::Terminals,
    /// The terminals that the user shares with an agent.
    #[cfg(not(target_arch = "wasm32"))]
    sharing: share::Sharing,
    /// When to ask again for a display that didn't load.
    again: Option<Instant>,
    /// What another part would serve.
    #[cfg(test)]
    own: Vec<OwnPage>,
    /// The addresses of the user's own pages.
    mine: Pages,
    /// Where pages went on to since they were opened.
    moved: Vec<Moved>,
    /// The open tabs that were scrolled to, and in how much room.
    revealed: Vec<(String, Option<[f32; 2]>)>,
    /// What an earlier window left was taken in.
    restored: bool,
    /// Under which name this window keeps its own. `None`: it can't, or not yet.
    keeps_in: Option<&'static str>,
    /// Those of the user's pages and where pages went, as they were kept last ([`keep_pages`]).
    pages_kept: (HashMap<String, Mine>, Vec<Moved>),
    /// How wide and high things are, by their keys: the displays and the terminals.
    rooms: HashMap<String, [f32; 2]>,
    /// Pixels of the screen for one of the window's units.
    scale: f32,
    /// What was on screen, for marks on a picture of it.
    kept: shown::Kept,
    /// The marked tabs whose mark can be seen, by session and tab, and those that can't: since how many frames.
    marks: HashSet<(String, String)>,
    beyond: HashMap<(String, String), u8>,
    /// The tab that the user types in.
    held: Option<held::Held>,
}

/// What a ticket of the harness is about.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Read(files::Id),
    Write(files::Id),
    List(folder::Id),
    /// Files by a part of their names, in a folder.
    Find((String, String)),
    Changes(changes::Id),
    /// What changed in a repository inside, by its path.
    Within(changes::Id, String),
    /// What the user does with a file or folder in the tree.
    Filing(filing::Of, filing::Ask),
    /// What the user does with a file of the changes, by its path.
    Discard(changes::Id, String, discard::Ask),
    /// What was made in this folder.
    Recent(String),
    /// Git was started in this folder.
    StartGit(String),
    /// What runs in the terminals of this session.
    Terminals(String),
    /// The user opened a page of their own in this session.
    Mine(String),
}

/// The window, as this part sees it.
pub trait DisplayHost: Host {
    fn display(&self) -> &State;
    fn display_mut(&mut self) -> &mut State;

    /// Called from any thread to have the window draw again.
    fn waker(&self) -> Waker;

    /// The session whose display is on screen.
    fn here(&self) -> Option<String> {
        match self.place() {
            Place::Session(session) => Some(session),
            _ => None,
        }
    }

    /// The folder that `session` works in.
    fn directory(&self, session: &str) -> Option<String> {
        let known = self.store().session(session).map(|session| session.directory.clone());
        known.or_else(|| self.draft(session).map(|draft| draft.directory))
    }

    /// The chat of another session, for its place on the display: its messages, with the text box or the request that
    /// waits under them. The window draws it, because this crate doesn't know the parts it is made of. In a scene there is
    /// only a note.
    fn chat(&self, session: &str) -> El {
        let words = format!("The chat with #{} will be here.", self.name(session));
        rune::col().key(format!("chat-{session}")).w_full().h_full().child(frame::note(self.look(), &words, ""))
    }

    /// The results of a duel side by side. Another part draws them.
    fn duel(&self, duel: &str) -> El {
        let note = frame::note(self.look(), "This window can't show duels.", "");
        rune::col().key(format!("duel-{duel}")).w_full().h_full().child(note)
    }

    /// Opens an address of the web or of mail in the user's own programs.
    fn open_outside(&mut self, address: &str, tx: &mut Tx) {
        if let Err(why) = tx.open_url(address) {
            self.say(format!("The link didn't open: {why:?}"));
        }
    }

    /// Attaches to a terminal of the harness by its id (`crates/opencode/src/terminal.rs`).
    #[cfg(not(target_arch = "wasm32"))]
    fn terminal(&self, id: &str, config: TerminalConfig) -> Result<TerminalSession, String>;

    /// Whether the user can change files here.
    fn writes(&self) -> bool {
        true
    }

    /// Whether another part has a view for files with this name, such as a PDF or a document. It comes before the views
    /// here, and saves the file itself.
    fn draws(&self, _path: &str) -> bool {
        false
    }

    /// That view. It calls [`typing`] with each change that the user makes, so that agents wait.
    fn draw(&self, file: Drawn) -> El {
        unreachable!("no part draws {}", file.file.1)
    }

    /// Whether another part has an editor for files with this name. It does all there is to do with the file, from reading to
    /// saving and to saying what goes wrong, so nothing here asks for it. This comes before [`Self::draws`].
    fn edits(&self, _file: &Id) -> bool {
        false
    }

    /// The file is on screen, so its editor opens it. Called before each frame, also when it is open already.
    fn edit(&mut self, file: &Id, _: &mut Tx) {
        unreachable!("no part edits {}", file.1)
    }

    /// Somebody named these lines of a file that is on screen in its editor, counted from 1. Returns whether that is done. It
    /// is called again until then, because the file may not be read yet.
    fn go_to(&mut self, _file: &Id, _lines: (u32, u32)) -> bool {
        true
    }

    /// A button that shows the file in another way than now: in another part's editor, or here again.
    fn other(&self, _file: &Id) -> Option<El> {
        None
    }

    /// The editor with the file, on the display of `session`. It calls [`typing`] with each change that the user makes. It
    /// can be drawn before [`Self::edit`] was called. `over`: it is drawn in the dialog, where the same file can be on a tab
    /// behind it.
    fn editor(&self, _session: &str, file: &Id, _over: bool) -> El {
        unreachable!("no part edits {}", file.1)
    }

    /// The user opened `file`, for which [`Self::edits`] is true: gives its editor the keyboard.
    fn focus(&mut self, _file: &Id, _tx: &mut Tx) -> Focus {
        Focus::None
    }

    /// A key that the user pressed before the editor of `file` had the keyboard. They come in order, right after
    /// [`Focus::Has`].
    fn pressed(&mut self, _file: &Id, _key: &KeyEvent, _tx: &mut Tx) {}

    /// The files in the folder `directory` with something of the user's that isn't saved and that no tab shows, such as deleted
    /// ones. "+" lists them, and opens them in the dialog.
    fn left(&self, _directory: &str) -> Vec<String> {
        Vec::new()
    }

    /// Whether another part's editor has something of the user's that isn't saved, for the file `path` of the folder `directory` or
    /// one below it.
    fn is_unsaved(&self, _directory: &str, _path: &str) -> bool {
        false
    }

    /// The pages that other parts serve on this computer for their views, as long as each lives. One opens when its file is
    /// first on screen, and is only hidden when the tab closes, so that it can finish. It ends when it is gone from here.
    fn own_pages(&self) -> Vec<OwnPage> {
        Vec::new()
    }

    /// What other parts let the user open or make in `session`, such as a new document. `roomy`: on the page of an empty
    /// display, and not above something else.
    fn more(&self, _session: &str, _roomy: bool) -> More {
        More::default()
    }

    /// The files that the user attached to the message in the text box of `session` and hasn't sent. The text box keeps them.
    fn drafted(&self, _session: &str) -> Vec<&Attachment> {
        Vec::new()
    }

    /// What another part has to tell the user on the display of `session`. It stands below what is open.
    fn notice(&self, _session: &str) -> Option<El> {
        None
    }

    /// The user opened something on the display. A window with room for one column shows the display now.
    fn bring_forward(&mut self) {}

    /// What the window puts at the right end of the row of tabs, such as a button that hides the display.
    fn corner(&self) -> Vec<El> {
        Vec::new()
    }

    /// The size of the window's content in the last frame, in the points that things are drawn in.
    fn window(&self) -> Option<[f32; 2]>;

    /// How many points of the desktop one of them is.
    fn larger(&self) -> f32 {
        1.0
    }

    /// Whether something lay over the display in the last frame, such as a menu. The dialog of the display doesn't count.
    fn covered(&self) -> bool;
}

/// A page that another part serves, for [`own_page`].
#[derive(Clone, PartialEq, Eq)]
pub struct OwnPage {
    /// It holds a secret, so this has no `Debug`.
    pub address: String,
    /// The file that it shows, as [`Drawn::file`].
    pub file: Id,
}

/// The files on each display that was loaded once, by its session, also in the dialog. `None`: it isn't loaded now, such as
/// after a lost connection, so nobody knows. That isn't a closed tab.
pub fn shown<H: DisplayHost>(s: &H) -> Vec<(String, Option<Vec<Id>>)> {
    let state = s.display();
    let file = |session: &str, item: &Item| match item {
        Item::File { path, .. } => Some((s.directory(session)?, path.clone())),
        _ => None,
    };
    let displays = state.canvases.all().map(|(session, canvas)| {
        let over = state.over.iter().filter(|(over, _)| over == session).map(|(_, item)| item);
        let items = canvas.tabs().map(|tab| &tab.item).chain(over);
        let files = state.canvases.is_current(session).then(|| items.filter_map(|item| file(session, item)).collect());
        (session.clone(), files)
    });
    displays.collect()
}

/// The file on each tab, by the session and the tab. A file that is moved keeps its tab.
pub fn tabs<H: DisplayHost>(s: &H) -> impl Iterator<Item = ((&String, &String), Id)> {
    let canvases = s.display().canvases.all();
    canvases.flat_map(move |(session, canvas)| {
        canvas.tabs().filter_map(move |tab| match &tab.item {
            Item::File { path, .. } => Some(((session, &tab.id), (s.directory(session)?, path.clone()))),
            _ => None,
        })
    })
}

/// The [`Seen::shown`] of then, the file, and the lines that somebody named.
type Went = (u64, Id, (u32, u32));

/// Something that is on screen now.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    session: String,
    directory: String,
    /// The tab, or `None` in the dialog.
    tab: Option<String>,
    item: Item,
    /// Grows when it is shown again.
    shown: u64,
}

/// What is on screen: the tabs in front, as far as they have room, and the dialog.
fn seen<H: DisplayHost>(s: &H) -> Vec<Seen> {
    let Some(session) = s.here() else { return Vec::new() };
    let state = s.display();
    let directory = s.directory(&session).unwrap_or_default();
    let tabs = state.canvases.get(&session).map(|canvas| frame::fronts(state, canvas, &session)).unwrap_or_default();
    let tabs = tabs.into_iter().map(|tab| Seen {
        session: session.clone(),
        directory: directory.clone(),
        tab: Some(tab.id.clone()),
        item: tab.item.clone(),
        shown: tab.shown,
    });
    let over = state.over.iter().map(|(session, item)| Seen {
        session: session.clone(),
        directory: s.directory(session).unwrap_or_default(),
        tab: None,
        item: item.clone(),
        shown: 0,
    });
    tabs.chain(over).collect()
}

/// Has the size of `el` kept under `key`, for what runs outside of drawing.
fn measured<H: DisplayHost>(el: El, key: String) -> El {
    let name = key.clone();
    el.key(key).on_layout_tx(move |s: &mut H, [_, _, width, height], tx| {
        let rooms = &mut s.display_mut().rooms;
        if rooms.insert(name.clone(), [width, height]) == Some([width, height]) {
            tx.live_only();
        }
    })
}

/// Whether words go to the element at Rune's path `path`, although it is no text field: a page of the browser or a terminal.
pub fn takes_words(path: &str) -> bool {
    web::leads_here(path) || term::leads_here(path)
}

/// Whether Rune's path leads to a page of the browser, one of an editor's too.
pub fn is_page(path: &str) -> bool {
    web::leads_here(path)
}

/// Whether it leads to an editor's page.
pub fn is_editor(path: &str) -> bool {
    path.split('/').any(|part| part == "own-page")
}

/// The sessions whose chat is in front on the display that is on screen.
pub fn chats<H: DisplayHost>(s: &H) -> Vec<String> {
    let chat = |seen: Seen| match seen.item {
        Item::Chat { session } => Some(session),
        _ => None,
    };
    seen(s).into_iter().filter_map(chat).collect()
}

/// The duels that are on screen: in the dialog, or in front on the display when that `is_drawn`.
pub fn duels<H: DisplayHost>(s: &H, is_drawn: bool) -> Vec<String> {
    let front = if is_drawn { seen(s) } else { Vec::new() };
    let over = s.display().over.iter().map(|(_, item)| item.clone());
    let duel = |item: Item| match item {
        Item::Duel { duel } => Some(duel),
        _ => None,
    };
    front.into_iter().map(|seen| seen.item).chain(over).filter_map(duel).collect()
}

/// Shows `item`, which stands in the chat of `session`, where the user sees it: on the display that is on screen, also when
/// the chat is a thread's on that display. A thread can work in a folder of its own, and there the same path is another
/// file, so that comes in the dialog.
pub fn show_from<H: DisplayHost>(s: &mut H, session: &str, item: Item, how: Beside, tx: &mut Tx) {
    let here = s.here().unwrap_or_else(|| session.to_owned());
    let elsewhere = s.directory(&here) != s.directory(session);
    match item {
        Item::File { .. } | Item::Folder { .. } | Item::Changes { .. } if elsewhere => {
            show(s, session, item, Beside::Over, tx);
        }
        // A terminal belongs to its session, and only the display of that has it.
        Item::Terminal { .. } => {
            show(s, session, item, how, tx);
            if here != session {
                s.say(format!(
                    "The terminal is on the display of \u{201c}{}\u{201d}. Open that to see it.",
                    s.name(session)
                ));
            }
        }
        item => show(s, &here, item, how, tx),
    }
}

/// Shows `item` for the user, on the display of `session` or in the dialog.
pub fn show<H: DisplayHost>(s: &mut H, session: &str, item: Item, how: Beside, tx: &mut Tx) {
    if how != Beside::Over {
        opened::by_user(s, session, &item);
    }
    show_only(s, session, item, how, tx);
}

/// Shows the file `at` of those in the text box of `session` large, in the dialog.
pub fn show_drafted<H: DisplayHost>(s: &mut H, session: &str, at: usize, tx: &mut Tx) {
    show(s, session, attached::drafted(session, at), Beside::Over, tx);
}

/// The same as [`show`], and the keyboard stays where it is.
fn show_only<H: DisplayHost>(s: &mut H, session: &str, item: Item, how: Beside, _: &mut Tx) {
    if how != Beside::Over {
        terminals::shows(s, session, &item);
        if let Item::Folder { path } = &item {
            s.display_mut().browse.looks(session, path);
        }
    }
    put_there(s, session, item, how, false);
}

/// `passing`: a page opened it, and not the user.
fn put_there<H: DisplayHost>(s: &mut H, session: &str, item: Item, how: Beside, passing: bool) {
    if let Item::Changes { since } = &item {
        let id = changes::Id::Since(s.directory(session).unwrap_or_default(), *since);
        s.display_mut().changes.opened(&id);
    }
    let state = s.display_mut();
    if how == Beside::Over {
        state.over = Some((session.to_owned(), item));
        return;
    }
    // From the dialog to a tab, it isn't closed.
    state.over.take_if(|(_, over)| *over == item);
    close_dialog(s);
    s.display_mut().plus.remove(session);
    s.bring_forward();
    let mine = matches!(item, Item::Web { profile: Profile::User, .. });
    let item = match item {
        // One that has its name moves with it, such as to the other side.
        Item::Web { address, profile: Profile::User } if !address.starts_with(NAME) => {
            let new = format!("{NAME}{}", s.message_id());
            let page = Mine { session: session.to_owned(), address, passing };
            Item::Web { address: s.display_mut().mine.name(page, new), profile: Profile::User }
        }
        item => item,
    };
    let ticket = ask(s, session, Ask::Show { item, beside: how == Beside::Side });
    if mine {
        s.display_mut().asked.insert(ticket, Asked::Mine(session.to_owned()));
    }
}

/// The plugin and the agents don't learn which pages the user opens with their own sign-ins. They get a name that means
/// nothing, and only this window knows the address behind it.
#[derive(Default)]
struct Pages(HashMap<String, Mine>);

/// A page of the user's.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Mine {
    session: String,
    address: String,
    /// Another page opened it, maybe with a code for a sign-in in its address. The next window doesn't get that.
    #[serde(skip)]
    passing: bool,
}

/// A page of a tab that went on to another address. Only the window knows, like the addresses of the user's pages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Moved {
    session: String,
    tab: String,
    /// What the tab shows, as the plugin has it. With something else there, this no longer counts.
    from: String,
    to: String,
}

impl State {
    /// Whether the dialog lies over the window, and what is under it can't be read.
    pub fn has_dialog(&self) -> bool {
        self.over.is_some()
    }

    /// Whether that dialog shows this duel, which has the whole page then.
    pub fn shows_whole(&self, duel: &str) -> bool {
        matches!(&self.over, Some((_, Item::Duel { duel: shown })) if shown == duel)
    }

    /// The address that a tab with `item` opens: where its page was last. `None`: another window knows it.
    #[cfg(not(target_arch = "wasm32"))]
    fn stands_at<'a>(&'a self, session: &str, tab: &str, item: &'a str) -> Option<&'a str> {
        let is = |moved: &&Moved| (&*moved.session, &*moved.tab, &*moved.from) == (session, tab, item);
        let first = self.mine.address(item)?;
        Some(self.moved.iter().find(is).map_or(first, |moved| &moved.to))
    }

    /// The page of a tab with `item` is at `to` now.
    #[cfg(not(target_arch = "wasm32"))]
    fn went(&mut self, session: &str, tab: &str, item: &str, to: &str) {
        let passing = self.mine.0.get(item).is_some_and(|page| page.passing);
        let Some(to) = without_secrets(to).filter(|to| !passing && leads_to_the_web(to)) else { return };
        if self.stands_at(session, tab, item) == Some(&*to) {
            return;
        }
        self.moved.retain(|moved| (&*moved.session, &*moved.tab) != (session, tab));
        if self.mine.address(item) != Some(&*to) {
            let [session, tab, from] = [session, tab, item].map(str::to_owned);
            self.moved.push(Moved { session, tab, from, to });
        }
    }

    /// Those that the next window may still show.
    fn moved_to_keep(&self) -> Vec<&Moved> {
        let there = |moved: &&Moved| {
            let is_from = |item: &Item| matches!(item, Item::Web { address, .. } if *address == moved.from);
            let is = |tab: &Tab| tab.id == moved.tab && is_from(&tab.item);
            self.canvases.get(&moved.session).is_none_or(|canvas| canvas.tabs().any(is))
        };
        self.moved.iter().filter(there).collect()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn leads_to_the_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

/// `address` as the next window may know it. `None`: something in it lets in whoever has it, such as when a sign-in comes
/// back to a page. Anything long that is given with it goes too, because nobody can tell what it is. What stands in the path
/// itself can't be told either, and stays.
#[cfg(not(target_arch = "wasm32"))]
fn without_secrets(address: &str) -> Option<String> {
    const NAMES: &[&str] = &[
        "code",
        "token",
        "secret",
        "password",
        "signature",
        "sig",
        "session",
        "sid",
        "samlresponse",
        "ticket",
        "otp",
        "pwd",
        "auth",
        "jwt",
        "assertion",
        "phpsessid",
        "jsessionid",
        "hash",
        "magic",
        "passwd",
        "credential",
        "credentials",
        "sessionid",
        "aspsessionid",
        "clientsecret",
        "passcode",
        "pin",
        "pass",
        "pw",
        "bearer",
        "access",
        "reset",
        "csrf",
        "passphrase",
        "verifier",
        "invite",
        "tokens",
    ];
    /// Longer than a name or a number of something.
    const LONG: usize = 32;
    let is_secret = |name: &str| {
        let words = name.split(|letter: char| !letter.is_ascii_alphanumeric());
        words.into_iter().any(|word| NAMES.contains(&word) || word.ends_with("token") || word.ends_with("key"))
    };
    // A name and a password before the site.
    let (scheme, rest) = address.split_once("://")?;
    let (site, rest) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let site = site.rsplit_once('@').map_or(site, |(_, site)| site);
    let address = &format!("{scheme}://{site}{rest}");
    let mut kept = String::new();
    for part in address.split_inclusive(['?', '#', '&', ';']) {
        let (part, end) = match part.char_indices().next_back() {
            Some((at, end @ ('?' | '#' | '&' | ';'))) => (&part[..at], Some(end)),
            _ => (part, None),
        };
        let first = kept.is_empty();
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let given = part.contains('=');
        if !first && given && is_secret(&gate::decoded(name)?.to_lowercase()) {
            return None;
        }
        let value = gate::decoded(value)?;
        let leads_on = value.contains('=') || (value.contains("://") && value.contains(['?', '#', ';']));
        // A question without a name can be one long secret. Behind "#" it is a place on the page.
        let unnamed = !given && kept.ends_with(['?', '&', ';']) && part.len() > LONG;
        if !first && (value.len() > LONG || leads_on || unnamed) {
            // The next one takes its place.
            let before = kept.pop();
            kept.extend(if matches!(end, Some('#' | '?')) { end } else { end.and(before) });
            continue;
        }
        kept.push_str(part);
        kept.extend(end);
    }
    Some(kept)
}

/// There are no pages of the user's here.
#[cfg(target_arch = "wasm32")]
fn without_secrets(_: &str) -> Option<String> {
    None
}

/// How the names begin. No address of the web does.
const NAME: &str = "page-";

impl Pages {
    /// The name for a page of the user's: the one it has in this session, or `new`.
    fn name(&mut self, page: Mine, new: String) -> String {
        let is = |known: &Mine| (&known.session, &known.address) == (&page.session, &page.address);
        let name = self.0.iter().find(|(_, known)| is(known)).map_or(new, |(name, _)| name.clone());
        self.0.entry(name.clone()).or_insert(page);
        name
    }

    /// The address that `name` stands for, or itself when it is one. `None`: another window knows it.
    fn address<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        let address = if name.starts_with(NAME) { &*self.0.get(name)?.address } else { name };
        // A name is no address, and must not get to the web as one.
        (!address.starts_with(NAME)).then_some(address)
    }

    /// Those that the next window may still show.
    fn to_keep(&self, canvases: &Canvases) -> HashMap<&String, Mine> {
        let there = |name: &str, page: &Mine| {
            let is = |tab: &Tab| matches!(&tab.item, Item::Web { address, .. } if address == name);
            canvases.get(&page.session).is_none_or(|canvas| canvas.tabs().any(is))
        };
        let kept = self.0.iter().filter(|(name, page)| !page.passing && there(name, page));
        // What the user typed can hold a secret, too.
        let safe =
            |(name, page): (_, &Mine)| Some((name, Mine { address: without_secrets(&page.address)?, ..page.clone() }));
        kept.filter_map(safe).collect()
    }
}

/// Asks the plugin for something on the display of `session`.
fn ask<H: DisplayHost>(s: &mut H, session: &str, ask: Ask) -> Ticket {
    let directory = s.directory(session).unwrap_or_default();
    let question = s.display().canvases.ask(session, &directory, ask);
    put(s, question)
}

fn put<H: DisplayHost>(s: &mut H, question: Question) -> Ticket {
    let ticket = s.send(question.command());
    s.display_mut().canvases.asked(ticket, question);
    ticket
}

fn request<H: DisplayHost>(s: &mut H, command: Command, about: Asked) {
    let ticket = s.send(command);
    s.display_mut().asked.insert(ticket, about);
}

/// Asks for the display of the open session, unless it's here or on its way.
pub fn read<H: DisplayHost>(s: &mut H) {
    let Some(session) = s.here() else { return };
    let directory = s.directory(&session).unwrap_or_default();
    let question = s.display_mut().canvases.read(&session, &directory);
    if let Some(question) = question {
        put(s, question);
    }
}

/// `session` was deleted. Returns the comments that the user was still writing there.
#[must_use = "they are words of the user"]
pub fn forget<H: DisplayHost>(s: &mut H, session: &str) -> Vec<host::Insert> {
    let state = s.display_mut();
    state.canvases.forget(session);
    state.mine.0.retain(|_, page| page.session != session);
    state.moved.retain(|moved| moved.session != session);
    state.plus.remove(session);
    state.asked_for.remove(session);
    state.went.retain(|(of, _), _| of != session);
    state.over.take_if(|(over, _)| over == session);
    state.comments.forget(session)
}

/// What to say above the text box: why the display that is on screen may be out of date.
pub fn trouble<H: DisplayHost>(s: &H) -> Option<String> {
    let (session, canvases) = (s.here()?, &s.display().canvases);
    match canvases.missing(&session) {
        Some(Missing::Failed(why)) if canvases.get(&session).is_some() => {
            Some(format!("The display may have changed since: {why}"))
        }
        _ => None,
    }
}

/// Takes in what the store doesn't keep: answers about files, and what the display's plugin says.
pub fn hear<H: DisplayHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    match update {
        Update::Connected => {
            let state = s.display_mut();
            state.canvases.gap();
            // An answer that was on its way may never come, and changes may have been missed.
            state.asked.clear();
            state.attached.gap();
            state.files.gap();
            state.folders.gap();
            state.browse.gap();
            state.recent.gap();
            state.changes.gap();
            state.web.gap();
            state.looks.gap();
            state.held.iter_mut().for_each(held::Held::gap);
            #[cfg(not(target_arch = "wasm32"))]
            {
                state.terminals.gap();
                share::gap(s);
            }
            restore(s);
            read(s);
        }
        Update::PluginsChanged => {
            s.display_mut().canvases.plugins_changed();
        }
        Update::Display { ticket: Some(ticket), session, answer } => {
            let state = s.display_mut();
            if state.web.brought(*ticket, answer) {
                return;
            }
            let asked = state.asked.remove(ticket);
            if let Some(Asked::Recent(directory)) = asked {
                return recent::answered(s, directory, answer);
            }
            if let Some(Asked::Discard(id, path, about)) = &asked {
                return discard::answered(s, id, path, about, answer.as_ref().map_err(discard::why));
            }
            if let Some(Asked::Filing(of, about)) = &asked {
                return filing::answered(s, of, about, answer.as_ref().map_err(discard::why), tx);
            }
            if answer.is_err() {
                // Such as for a file that is gone.
                state.recent.gap();
            }
            let mine = asked == Some(Asked::Mine(session.clone()));
            let problem = state.canvases.answered(*ticket, answer);
            // Newer than this answer, it can be empty again.
            let side = state.canvases.get(session).and_then(|canvas| canvas.sides.get(canvas.front));
            if mine
                && answer.is_ok()
                && let Some(side) = side
            {
                state.web.allow(session, &side.open);
            }
            #[cfg(not(target_arch = "wasm32"))]
            let problem = share::answered(s, *ticket, answer.as_ref().map(|_| ())).unwrap_or(problem);
            problem.into_iter().for_each(|problem| s.say(problem));
        }
        Update::Display { ticket: None, session, answer } => {
            let canvas =
                answer.as_ref().unwrap_or_else(|refusal| unreachable!("an event brings a canvas: {refusal:?}"));
            if let Err(problem) = s.display_mut().canvases.changed(session, canvas) {
                s.say(format!("The display didn't change: {problem}"));
            }
        }
        Update::File { ticket, file, version } => {
            if let Some(Asked::Read(id)) = s.display_mut().asked.remove(ticket) {
                let waker = s.waker();
                let another = s.draws(&id.1);
                s.display_mut().files.arrived(&id, file, version, another, waker);
            }
        }
        Update::Written { ticket, version } => match s.display_mut().asked.remove(ticket) {
            Some(Asked::Write(id)) => s.display_mut().files.written(&id, version),
            Some(Asked::Filing(of, about)) => filing::answered(s, &of, &about, Ok(&Value::Null), tx),
            _ => {}
        },
        Update::FileChanged { directory, path } => s.display_mut().files.changed(&(directory.clone(), path.clone())),
        Update::Found { ticket, paths } => {
            if let Some(Asked::Find(about)) = s.display_mut().asked.remove(ticket) {
                s.display_mut().browse.found(about, Ok(paths));
            }
        }
        Update::Listed { ticket, entries } => {
            if let Some(Asked::List(id)) = s.display_mut().asked.remove(ticket) {
                s.display_mut().folders.listed(&id, entries);
            }
        }
        Update::Changes { ticket, changes } => {
            let now = s.clock();
            match s.display_mut().asked.remove(ticket) {
                Some(Asked::Changes(id)) => {
                    s.display_mut().changes.answered(&id, now);
                    changes::came(s, &id, changes);
                }
                Some(Asked::Within(id, path)) => changes::came_inside(s, &id, &path, Ok(changes)),
                _ => {}
            }
        }
        Update::AskedChange { request, path, patch } => {
            // Read now and kept with the change: once the request is answered, the store forgets it.
            let waits = s.store().request(request);
            let folder = waits.and_then(|asks| match &asks.session {
                Some(session) => s.directory(session),
                None => asks.directory.clone(),
            });
            let asks = waits.and_then(|asks| match &asks.ask {
                types::Ask::Approval(approval) => Some(approval.clone()),
                types::Ask::Questions(_) => None,
            });
            let state = s.display_mut();
            let about = Asked::Changes(changes::Id::Asked(request.clone(), path.clone()));
            // It names itself, and not its ticket.
            state.asked.retain(|_, asked| *asked != about);
            state.changes.arrived_asked(request, path, patch, folder.as_deref(), asks.as_ref());
        }
        // An agent's run may have changed anything.
        Update::Works { works: false, .. } => {
            let state = s.display_mut();
            state.changes.gap();
            state.folders.gap();
            state.browse.gap();
            state.recent.gap();
        }
        // It doesn't name its ticket.
        Update::Terminals { session, .. } => {
            let asked = Asked::Terminals(session.clone());
            s.display_mut().asked.retain(|_, one| *one != asked);
        }
        Update::Done(ticket) => {
            let state = s.display_mut();
            if let Some(Asked::StartGit(directory)) = state.asked.remove(ticket) {
                // An answer from before that would say that there is none.
                let there = |asked: &Asked| matches!(asked, Asked::Changes(changes::Id::Since(folder, _)) if *folder == directory);
                state.asked.retain(|_, asked| !there(asked));
                state.changes.started(&directory, None);
            }
        }
        Update::Refused { ticket, why } => refused(s, *ticket, why, tx),
        _ => {}
    }
}

/// Whether `update` says that something didn't work which is said here, so that the window needn't: the changes say it in
/// their place, the list of what can be opened leaves out what isn't known, and a file says that it still isn't saved.
pub fn shows_itself(state: &State, update: &Update) -> bool {
    let Update::Refused { ticket, why } = update else { return false };
    match state.asked.get(ticket) {
        Some(
            Asked::Changes(_)
            | Asked::Find(_)
            | Asked::Within(..)
            | Asked::Discard(..)
            | Asked::Filing(..)
            | Asked::StartGit(_)
            | Asked::Terminals(_),
        ) => true,
        // Its tab says so, if it still has one: after another name, or on the way to the trash, the old one is often asked for
        // once more.
        Some(Asked::Read(_)) => matches!(why, Refusal::NoFile { .. }),
        // It is tried again by itself, and the person has heard why it doesn't work.
        Some(Asked::Write(id)) => state.files.stuck(id) == Some(why.words()),
        _ => false,
    }
}

fn refused<H: DisplayHost>(s: &mut H, ticket: Ticket, why: &Refusal, tx: &mut Tx) {
    let now = s.clock();
    let state = s.display_mut();
    state.web.not_brought(ticket, why.words());
    match state.asked.remove(&ticket) {
        Some(Asked::Read(id)) => state.files.unread(&id, why),
        Some(Asked::Write(id)) => state.files.unwritten(&id, why),
        Some(Asked::List(id)) => state.folders.failed(&id, why.words()),
        Some(Asked::Find(about)) => state.browse.found(about, Err(why.words())),
        Some(Asked::Changes(id)) => {
            state.changes.answered(&id, now);
            state.changes.failed(&id, why);
        }
        Some(Asked::Within(id, path)) => changes::came_inside(s, &id, &path, Err(why)),
        Some(Asked::Filing(of, about)) => {
            let why = filing::why(&of, why);
            filing::answered(s, &of, &about, Err(why), tx);
        }
        Some(Asked::Discard(id, path, about)) => {
            discard::answered(s, &id, &path, &about, Err(why.words().to_owned()));
        }
        Some(Asked::StartGit(directory)) => state.changes.started(&directory, Some(why)),
        Some(Asked::Mine(_) | Asked::Terminals(_) | Asked::Recent(_)) | None => {}
    }
}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: DisplayHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: DisplayHost>(s: &mut H, tx: &mut Tx) -> bool {
    offers::poll(s.display_mut());
    shown::note(s);
    let changed = changes::poll(s) | prepare(s, tx);
    #[cfg(not(target_arch = "wasm32"))]
    let changed = share::poll(s, tx) | changed;
    // After the terminals were attached to.
    opened::poll(s, tx);
    shown::keep(s);
    keep_pages(s);
    changed
}

fn prepare<H: DisplayHost>(s: &mut H, tx: &mut Tx) -> bool {
    s.display_mut().scale = tx.scale();
    match s.display_mut().canvases.rested(Instant::now()) {
        Ok(Some(question)) => {
            put(s, question);
        }
        Ok(None) => {}
        Err(left) => tx.wake_after(left),
    }
    keep_reading(s, tx);
    offers::need(s, tx);
    let released = recent::need(s, tx);
    terminals::look(s, tx);
    let seen = seen(s);
    terminals::keep(s, &seen);
    let mut unmarked = released;
    for seen in &seen {
        if seen.tab.is_some() && matches!(seen.item, Item::File { .. }) {
            browse::need(s, &seen.session, &seen.directory, &seen.item);
        }
        unmarked |= seen.tab.as_ref().is_some_and(|tab| s.display_mut().canvases.sees(&seen.session, tab));
        match &seen.item {
            Item::File { path, lines } if s.edits(&(seen.directory.clone(), path.clone())) => {
                let file = (seen.directory.clone(), path.clone());
                s.edit(&file, tx);
                let view = (seen.session.clone(), seen.tab.clone());
                // Once for each time that they are named. Nobody names lines of the same file twice in one dialog.
                let named = lines.map(|lines| (seen.shown, file.clone(), lines));
                if s.display().went.get(&view) != named.as_ref() {
                    match named {
                        Some(named) if s.go_to(&file, named.2) => drop(s.display_mut().went.insert(view, named)),
                        Some(_) => {}
                        None => drop(s.display_mut().went.remove(&view)),
                    }
                }
            }
            Item::File { path, .. } => files::need(s, &(seen.directory.clone(), path.clone())),
            Item::Folder { .. } => browse::need(s, &seen.session, &seen.directory, &seen.item),
            Item::Changes { since } => changes::need(s, &changes::Id::Since(seen.directory.clone(), *since), tx),
            Item::Web { .. }
            | Item::Terminal { .. }
            | Item::Chat { .. }
            | Item::Duel { .. }
            | Item::Attached { .. } => {}
            Item::Asked { request, path } => changes::need(s, &changes::Id::Asked(request.clone(), path.clone()), tx),
        }
    }
    let state = s.display_mut();
    let dialog = state.over.as_ref().map(|(session, _)| session.clone());
    state.went.retain(|(session, tab), _| tab.is_some() || dialog.as_ref() == Some(session));
    let over = state.over.as_ref().map(|(_, item)| item);
    let items: Vec<&Item> =
        state.canvases.all().flat_map(|(_, one)| one.tabs().map(|tab| &tab.item)).chain(over).collect();
    state.changes.keep_asked(|id| {
        let is = |item: &&Item| matches!((item, id), (Item::Asked { request, path }, changes::Id::Asked(a, b)) if (request, path) == (a, b));
        items.iter().any(is)
    });
    let pictures: Vec<&Item> =
        seen.iter().map(|seen| &seen.item).filter(|item| matches!(item, Item::Attached { .. })).collect();
    unmarked |= attached::need(s, &pictures) | s.display_mut().files.pictures_arrived();
    reveal(s, &seen, tx);
    let saves = files::save(s, tx);
    left(s);
    saves | unmarked | beyond(s, tx) | files::aim(s, &seen, tx) | web::poll(s, &seen, tx) | term::poll(s, &seen, tx)
}

/// A new tab is taken for one out of sight only when this many frames didn't show it: the first one never does.
const LOOKS: u8 = 3;

/// Notes which marked tabs are out of sight in their row. Returns whether that changed.
fn beyond<H: DisplayHost>(s: &mut H, tx: &mut Tx) -> bool {
    let Some(session) = s.here() else { return false };
    let state = s.display_mut();
    let Some(canvas) = state.canvases.get(&session) else { return false };
    let marked = canvas.tabs().filter(|tab| state.canvases.is_unseen(&session, &tab.id));
    let marked: HashSet<(String, String)> = marked.map(|tab| (session.clone(), tab.id.clone())).collect();
    state.marks.retain(|tab| marked.contains(tab));
    let before = state.beyond.clone();
    let looks = |tab: &(String, String)| before.get(tab).map_or(1, |looks| (looks + 1).min(LOOKS));
    state.beyond = marked.difference(&state.marks).map(|tab| (tab.clone(), looks(tab))).collect();
    if state.beyond.values().any(|looks| *looks < LOOKS) {
        tx.wake_after(Duration::from_millis(16));
    }
    let shown = |all: &HashMap<(String, String), u8>| all.values().filter(|looks| **looks == LOOKS).count();
    shown(&before) != shown(&state.beyond)
}

/// Keeps the open tabs in view when their row is wider than the display.
fn reveal<H: DisplayHost>(s: &mut H, seen: &[Seen], tx: &mut Tx) {
    let state = s.display();
    let tabs = seen.iter().filter_map(|seen| {
        let room = state.rooms.get(&frame::key(&seen.session)).copied();
        Some((format!("tab-{}", seen.tab.as_ref()?), room))
    });
    let tabs: Vec<_> = tabs.collect();
    if state.revealed != tabs {
        tabs.iter().for_each(|(tab, _)| tx.scroll_into_view(tab.clone()));
        s.display_mut().revealed = tabs;
    }
}

/// Asks for the open display again when it isn't here. Without the plugin there is nothing to read.
fn keep_reading<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let Some(session) = s.here() else { return };
    match s.display().canvases.missing(&session) {
        Some(Missing::NoPlugin) => return,
        _ if s.store().offline.is_some() => return,
        Some(Missing::Failed(_)) => {
            let due = *s.display_mut().again.get_or_insert_with(|| Instant::now() + ASK_AGAIN);
            let left = due.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                tx.wake_after(left);
                return;
            }
        }
        None => {}
    }
    s.display_mut().again = None;
    read(s);
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: DisplayHost>(s: &mut H, ev: &KeyEvent, _: &mut Tx) -> bool {
    ev.key == rune::Key::Escape && close_over(s)
}

/// Closes the comment or the dialog, whichever is on top. Returns whether there was one.
fn close_over<H: DisplayHost>(s: &mut H) -> bool {
    let here = s.here();
    if here.is_some_and(|here| comment::escape(s, &here)) {
        return true;
    }
    let there = s.display().over.is_some();
    close_dialog(s);
    there
}

fn close_dialog<H: DisplayHost>(s: &mut H) {
    if let Some((session, item)) = s.display_mut().over.take() {
        files::closes(s, &session, &item);
    }
}

/// The part's name for [`host::Host::keep`].
pub const PART: &str = "display";
/// The same, for when what stands there can't be read. That stays, because it can be somebody's last copy.
pub const BESIDE: &str = "display-beside";

/// The window closes: asks for what rests to be saved at once. Go on calling [`hear`] while [`saving`], but not for long.
pub fn quit<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    #[cfg(not(target_arch = "wasm32"))]
    share::quit(s, tx);
    s.display_mut().files.hurry();
    files::save(s, tx);
}

/// The files that something the user typed is on its way to.
pub fn saving<H: DisplayHost>(s: &H) -> Vec<String> {
    s.display().files.saving()
}

/// What to keep for the next window, and as which part ([`host::Host::keep`]): what the user typed and no file has, comments
/// that aren't in a message, the addresses of their pages, and where pages went on to. Nothing before what an earlier window kept was taken in: that has to stay as it is.
pub fn to_keep<H: DisplayHost>(s: &H) -> Vec<(&'static str, Value)> {
    let state = s.display();
    keeping(s, &state.files.to_keep(), &state.comments.to_keep())
}

/// Keeps where the pages are as soon as that changes, and not only at the end: a window that is killed has none.
fn keep_pages<H: DisplayHost>(s: &mut H) {
    let state = s.display();
    let Some(place) = state.keeps_in else { return };
    let (pages, moved) = (state.mine.to_keep(&state.canvases), state.moved_to_keep());
    let is_kept = |(kept_pages, kept_moved): &(HashMap<String, Mine>, Vec<Moved>)| {
        pages.len() == kept_pages.len()
            && pages.iter().all(|(name, page)| kept_pages.get(*name) == Some(page))
            && moved.iter().copied().eq(kept_moved)
    };
    if is_kept(&state.pages_kept) {
        return;
    }
    let pages = pages.into_iter().map(|(name, page)| (name.clone(), page)).collect();
    let now = (pages, moved.into_iter().cloned().collect());
    // The rest stays as an earlier window kept it, until this one ends.
    let mut kept = s.kept(place).filter(|kept| kept.is_object()).cloned();
    let kept = kept.get_or_insert_with(|| json!({"unsaved": [], "comments": []}));
    (kept["pages"], kept["moved"]) = (json!(now.0), json!(now.1));
    let kept = kept.take();
    s.display_mut().pages_kept = now;
    s.keep(place, kept);
}

/// Whether [`to_keep`] has what was typed.
pub fn keeps<H: DisplayHost>(s: &H) -> bool {
    s.display().keeps_in.is_some()
}

/// The window has copies of all that was typed ([`copies`]), so what an earlier one kept of it goes. Otherwise it would come
/// back beside a later copy.
pub fn copied<H: DisplayHost>(s: &mut H) {
    let holds = |kept: &Value, what: &str| kept[what].as_array().is_some_and(|all| !all.is_empty());
    let kept = s.display().keeps_in.and_then(|place| s.kept(place));
    if kept.is_some_and(|kept| holds(kept, "unsaved") || holds(kept, "comments")) {
        keeping(s, &[], &[]).into_iter().for_each(|(part, kept)| s.keep(part, kept));
    }
}

fn keeping<H: DisplayHost>(s: &H, unsaved: &[files::Left], comments: &[comment::Words]) -> Vec<(&'static str, Value)> {
    let state = s.display();
    let Some(place) = state.keeps_in else { return Vec::new() };
    let pages = state.mine.to_keep(&state.canvases);
    let kept = json!({"unsaved": unsaved, "comments": comments, "pages": pages, "moved": state.moved_to_keep()});
    // Once the first place can be read, the second has nothing that isn't in the first.
    let done = place == PART && s.kept(BESIDE).is_some_and(|kept| !kept.is_null());
    [(place, kept)].into_iter().chain(done.then_some((BESIDE, Value::Null))).collect()
}

/// What [`to_keep`] made. An older version kept neither comments nor where pages went.
#[derive(Default, Deserialize)]
struct Kept {
    unsaved: Vec<files::Left>,
    #[serde(default)]
    comments: Vec<comment::Words>,
    pages: HashMap<String, Mine>,
    #[serde(default)]
    moved: Vec<Moved>,
}

fn take_in<H: DisplayHost>(s: &mut H, kept: Kept) {
    let now = s.now();
    let Kept { unsaved, comments, pages, moved } = kept;
    let state = s.display_mut();
    state.files.restore(unsaved, now);
    state.mine.0.extend(pages);
    state.moved.extend(moved);
    let on = state.comments.restore(comments);
    if !on.is_empty() {
        s.say(format!("{UNFINISHED} {}", on.join(", ")));
    }
}

const UNFINISHED: &str = "A comment that you didn't finish is still there. It shows when you open its file:";

/// What is left of `problem` when it is about unfinished comments, of which some went elsewhere.
pub fn still_unfinished<H: DisplayHost>(s: &H, problem: String) -> Option<String> {
    let Some(named) = problem.strip_prefix(UNFINISHED) else { return Some(problem) };
    let paths: Vec<String> = s.display().comments.to_keep().iter().map(|words| words.path().to_owned()).collect();
    let left: Vec<&str> = named.trim().split(", ").filter(|path| paths.iter().any(|one| one == path)).collect();
    (!left.is_empty()).then(|| format!("{UNFINISHED} {}", left.join(", ")))
}

/// The sessions in which the user is still writing a comment, each with its folder.
pub fn commented<H: DisplayHost>(s: &H) -> Vec<(String, Option<String>)> {
    let sessions = s.display().comments.sessions();
    sessions.map(|(session, directory)| (session.to_owned(), directory.map(str::to_owned))).collect()
}

/// Takes in what an earlier window left, once there is a connection to save it with.
fn restore<H: DisplayHost>(s: &mut H) {
    if std::mem::replace(&mut s.display_mut().restored, true) {
        return;
    }
    let mut places = [PART, BESIDE].into_iter().filter(|part| {
        let Some(kept) = s.kept(part).filter(|kept| !kept.is_null()).cloned() else { return true };
        match serde_json::from_value::<Kept>(kept) {
            Ok(kept) => {
                take_in(s, kept);
                true
            }
            Err(problem) => {
                s.say(format!(
                    "What an earlier window kept of the display can't be read, so it stays in window.json under \"{part}\": \
                     {problem}"
                ));
                false
            }
        }
    });
    let place = places.next();
    // The other one may have something too.
    places.for_each(drop);
    if place.is_none() {
        s.say("What you type and isn't saved can't be kept for the next window.".to_owned());
    }
    s.display_mut().keeps_in = place;
}

/// Says when something from an earlier window can't be saved by itself, and lets go of it once all is saved.
fn left<H: DisplayHost>(s: &mut H) {
    if !s.display().files.left || !s.display().files.saving().is_empty() {
        return;
    }
    s.display_mut().files.left = false;
    match s.display().files.undecided() {
        names if names.is_empty() => {
            to_keep(s).into_iter().for_each(|(part, kept)| s.keep(part, kept));
        }
        files => {
            let words = undecided(s, &files);
            s.say(words);
        }
    }
}

/// Names the `files` that wait for the user, each with its project when that is another one: "+" lists only those of the project
/// that is open.
fn undecided<H: DisplayHost>(s: &H, files: &[files::Id]) -> String {
    let projects = &s.store().projects;
    let home = |directory: &str| projects.around(directory).to_owned();
    let here = s.here().and_then(|session| s.directory(&session)).map(|directory| home(&directory));
    let named = files.iter().map(|(directory, path)| {
        let of = home(directory);
        if here.as_ref() == Some(&of) { path.clone() } else { format!("{path} in the project {}", projects.name(&of)) }
    });
    let named: Vec<String> = named.collect();
    let there = if named.iter().zip(files).any(|(name, (_, path))| name != path) { " of their project" } else { "" };
    format!("What you typed last time isn't saved yet. Decide under \"+\"{there}: {}", named.join(", "))
}

/// Asks to be drawn again at `at`, for something that changes with time alone.
fn wake_at(now: Time, at: Time, tx: &mut Tx) {
    tx.wake_after(Duration::from_millis(u64::try_from(at - now).unwrap_or(0).max(1)));
}
