//! What each conversation and thread shows on its display, which the format calls its canvas: tabs, on one side or on two
//! beside each other. The server keeps it, in a plugin (team/config/canvas/), so it stays when the window closes.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use rune_core::time::Instant;

use serde::Deserialize;
use serde_json::{Value, json};
use types::agents::DisplayRefusal;
use types::{Command, Item, Ticket, Time};

/// The plugin takes no share outside these.
const SHARES: (f32, f32) = (0.05, 0.95);
/// A divider that rested this long is where the person wants it.
const REST: Duration = Duration::from_millis(300);

/// Something on the display.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Tab {
    pub id: String,
    pub item: Item,
    pub by: By,
    /// Grows when it is shown again.
    pub shown: u64,
    /// The agent closed it while the user was in it, so it is still there.
    #[serde(default)]
    pub closed: bool,
}

/// Who opened something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Agent,
    User,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Side {
    /// The id of the tab in front.
    pub open: String,
    pub tabs: Vec<Tab>,
}

impl Side {
    pub fn front(&self) -> &Tab {
        self.tabs.iter().find(|tab| tab.id == self.open).expect("checked when it was read")
    }
}

/// A terminal that the user shares with the agent of the session.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Shared {
    /// The harness's id of it.
    pub terminal: String,
    /// Grows when the agent wants to read it while another terminal of the session is in use.
    pub wanted: u64,
}

/// What one session shows.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Canvas {
    revision: u64,
    /// None, one, or two beside each other.
    pub sides: Vec<Side>,
    /// The side where something was opened last.
    pub front: usize,
    /// The share of the first side.
    pub ratio: f32,
    /// Left out when there is none, and by an older plugin.
    #[serde(default)]
    pub shared: Vec<Shared>,
}

impl Canvas {
    fn parse(canvas: &Value) -> Result<Canvas, String> {
        let odd = |why: String| format!("the display has a shape this app doesn't know ({why}): {canvas}");
        let read: Canvas = serde_json::from_value(canvas.clone()).map_err(|e| odd(e.to_string()))?;
        let has_front = |side: &Side| side.tabs.iter().any(|tab| tab.id == side.open);
        if read.sides.len() > 2 || read.front > read.sides.len().saturating_sub(1) || !read.sides.iter().all(has_front)
        {
            return Err(odd("the sides and what is in front don't fit".to_owned()));
        }
        Ok(read)
    }

    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.sides.iter().flat_map(|side| &side.tabs)
    }

    fn open(&mut self, id: &str) {
        if let Some(at) = self.sides.iter().position(|side| side.tabs.iter().any(|tab| tab.id == id)) {
            (self.front, self.sides[at].open) = (at, id.to_owned());
        }
    }
}

/// Why the server's canvas isn't here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The server runs without the plugin.
    NoPlugin,
    Failed(String),
}

/// What is asked of the plugin.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Read,
    /// Puts it in front, as a tab or on the other side.
    Show {
        item: Item,
        beside: bool,
    },
    Open {
        tab: String,
    },
    Close {
        tab: String,
    },
    Resize {
        ratio: f32,
    },
    /// Puts the tab on the side `side`, before another one or at the end.
    Move {
        tab: String,
        side: usize,
        before: Option<String>,
    },
    /// The user types in this file: agents wait until then.
    Typing {
        path: String,
        until: Time,
    },
    /// The terminal on this tab, which had only a name, is this one.
    Terminal {
        tab: String,
        id: String,
    },
    /// The user is in this tab: agents don't cover or close it until then.
    TypingIn {
        tab: String,
        until: Time,
    },
    /// The user shares this terminal with the agent, or ends that.
    Share {
        terminal: String,
        how: How,
    },
}

/// What happens to the sharing of a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Start,
    /// The window is still there. Without this it ends by itself.
    Keep,
    Stop,
}

/// A question about the canvas of one session. Send [`Self::command`], then tell [`Canvases::asked`].
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub session: String,
    pub directory: String,
    pub ask: Ask,
}

impl Question {
    pub fn command(&self) -> Command {
        let session = &self.session;
        let (method, input) = match &self.ask {
            Ask::Read => ("read", json!({"session": session})),
            Ask::Show { item, beside } => ("show", json!({"session": session, "item": item, "beside": beside})),
            Ask::Open { tab } => ("open", json!({"session": session, "tab": tab})),
            Ask::Close { tab } => ("close", json!({"session": session, "tab": tab})),
            Ask::Resize { ratio } => ("resize", json!({"session": session, "ratio": ratio})),
            Ask::Typing { path, until } => ("typing", json!({"session": session, "path": path, "until": until})),
            Ask::Move { tab, side, before: Some(before) } => {
                ("move", json!({"session": session, "tab": tab, "side": side, "before": before}))
            }
            Ask::Move { tab, side, before: None } => ("move", json!({"session": session, "tab": tab, "side": side})),
            Ask::Terminal { tab, id } => ("terminal", json!({"session": session, "tab": tab, "id": id})),
            Ask::Share { terminal, how } => ("share", json!({"session": session, "terminal": terminal, "how": how})),
            Ask::TypingIn { tab, until } => ("typing", json!({"session": session, "tab": tab, "until": until})),
        };
        let (session, directory, method) = (session.clone(), self.directory.clone(), method.to_owned());
        Command::Display { session, directory, method, input }
    }
}

/// The divider that the person moved.
struct Moved {
    session: String,
    directory: String,
    ratio: f32,
    at: Instant,
    /// The server was told, and hasn't answered.
    sent: bool,
}

/// Every canvas the window heard of.
#[derive(Default)]
pub struct Canvases {
    known: HashMap<String, Canvas>,
    /// Those that no event was missed for.
    current: HashSet<String>,
    missing: HashMap<String, Missing>,
    /// What was asked and isn't answered yet.
    asked: HashMap<Ticket, Question>,
    moved: Option<Moved>,
    /// The tabs that an agent showed behind another one since the window opened, until they are on screen: by the session,
    /// the numbers of the tabs.
    unseen: HashMap<String, HashSet<String>>,
}

impl Canvases {
    pub fn get(&self, session: &str) -> Option<&Canvas> {
        self.known.get(session)
    }

    pub fn all(&self) -> impl Iterator<Item = (&String, &Canvas)> {
        self.known.iter()
    }

    /// Whether what is known of it is still so, as far as anybody can tell.
    pub fn is_current(&self, session: &str) -> bool {
        self.current.contains(session)
    }

    pub fn missing(&self, session: &str) -> Option<&Missing> {
        self.missing.get(session)
    }

    /// The share of the first side as it's drawn: the divider follows the pointer before the server knows.
    pub fn ratio(&self, session: &str) -> f32 {
        let moved = self.moved.as_ref().filter(|moved| moved.session == session).map(|moved| moved.ratio);
        moved.or(self.get(session).map(|canvas| canvas.ratio)).unwrap_or(0.5)
    }

    /// Brings a tab forward before the server knows. Its answer decides.
    pub fn open(&mut self, session: &str, tab: &str) {
        self.known.get_mut(session).into_iter().for_each(|canvas| canvas.open(tab));
    }

    /// Whether something is about to show for `session`: it was asked for and the answer isn't here yet.
    pub fn shows(&self, session: &str) -> bool {
        self.asked.values().any(|asked| asked.session == session && matches!(asked.ask, Ask::Show { .. }))
    }

    /// The question that brings the canvas of `session`, unless it's here or on its way.
    pub fn read(&mut self, session: &str, directory: &str) -> Option<Question> {
        let reads = |asked: &Question| asked.session == session && asked.ask == Ask::Read;
        if self.current.contains(session) || self.asked.values().any(reads) {
            return None;
        }
        Some(self.ask(session, directory, Ask::Read))
    }

    pub fn ask(&self, session: &str, directory: &str, ask: Ask) -> Question {
        Question { session: session.to_owned(), directory: directory.to_owned(), ask }
    }

    /// `question` went out as `ticket`.
    pub fn asked(&mut self, ticket: Ticket, question: Question) {
        self.asked.insert(ticket, question);
    }

    /// Events may have been missed. What is known stays on screen until it's read again.
    pub fn gap(&mut self) {
        self.current.clear();
        // The answer to a question from before may never come, and one that does is old.
        self.asked.retain(|_, question| question.ask != Ask::Read);
        if let Some(moved) = &mut self.moved {
            // The answer may have been lost.
            moved.sent = false;
        }
    }

    /// The plugins of the server changed. Returns whether a canvas that wasn't there may be now.
    pub fn plugins_changed(&mut self) -> bool {
        let before = self.missing.len();
        self.missing.retain(|_, why| *why != Missing::NoPlugin);
        before != self.missing.len()
    }

    /// An event brought the canvas of `session`.
    pub fn changed(&mut self, session: &str, canvas: &Value) -> Result<(), String> {
        self.arrived(session, Canvas::parse(canvas)?);
        Ok(())
    }

    /// The question that went out as `ticket` was answered. Returns what went wrong when it's for the person to know at
    /// once.
    pub fn answered(&mut self, ticket: Ticket, answer: &Result<Value, DisplayRefusal>) -> Option<String> {
        // One from before a break in the connection was asked again.
        let Question { session, ask, .. } = self.asked.remove(&ticket)?;
        if let Ask::Resize { .. } = &ask {
            // Unless it moved again in the meantime.
            self.moved.take_if(|moved| moved.sent && moved.session == session);
        }
        // It is about a file of any folder, and says nothing about the display that it was asked for.
        if let Ask::Typing { path, .. } = &ask {
            let why = match answer.as_ref().err()? {
                DisplayRefusal::NoPlugin => {
                    "Agents may change it while you type. Open the app from its icon, then they wait."
                }
                DisplayRefusal::Refused(why) | DisplayRefusal::Failed(why) => why,
            };
            return Some(format!("{path}: {why}"));
        }
        let words = match answer.as_ref().map(Canvas::parse) {
            Ok(Ok(canvas)) => {
                self.arrived(&session, canvas);
                return None;
            }
            Err(DisplayRefusal::NoPlugin) => {
                self.missing.insert(session, Missing::NoPlugin);
                let words = "The display didn't change. It works when you open the app from its icon.";
                return (!matches!(ask, Ask::Read | Ask::Terminal { .. })).then(|| words.to_owned());
            }
            Err(DisplayRefusal::Refused(words) | DisplayRefusal::Failed(words)) => words.clone(),
            Ok(Err(odd)) => odd,
        };
        if ask == Ask::Read {
            self.missing.insert(session, Missing::Failed(words));
            return None;
        }
        // This window knows which one it is all the same, and nobody asked for that.
        (!matches!(ask, Ask::Terminal { .. })).then_some(words)
    }

    fn arrived(&mut self, session: &str, canvas: Canvas) {
        self.missing.remove(session);
        // An answer can be older than an event that came before it.
        let newer = |known: &Canvas| canvas.revision >= known.revision;
        if !self.current.contains(session) || self.known.get(session).is_none_or(newer) {
            self.mark(session, &canvas);
            self.known.insert(session.to_owned(), canvas);
        }
        self.current.insert(session.to_owned());
    }

    /// Marks what was shown since the canvas that is known.
    fn mark(&mut self, session: &str, canvas: &Canvas) {
        let Some(known) = self.known.get(session) else { return };
        let unseen = self.unseen.entry(session.to_owned()).or_default();
        unseen.retain(|id| canvas.tabs().any(|tab| tab.id == *id));
        let before = |tab: &Tab| known.tabs().any(|known| known.id == tab.id && known.shown >= tab.shown);
        unseen.extend(canvas.tabs().filter(|tab| !before(tab)).map(|tab| tab.id.clone()));
    }

    /// Whether the agent is done with this tab, and it only stays for the user.
    pub fn is_closed(&self, session: &str, tab: &str) -> bool {
        self.get(session).is_some_and(|canvas| canvas.tabs().any(|one| one.id == tab && one.closed))
    }

    /// How often the agent wanted this terminal, when the user shares it.
    pub fn shared(&self, session: &str, terminal: &str) -> Option<u64> {
        let shared = &self.get(session)?.shared;
        shared.iter().find(|one| one.terminal == terminal).map(|one| one.wanted)
    }

    /// Whether nobody has seen what an agent showed in this tab.
    pub fn is_unseen(&self, session: &str, tab: &str) -> bool {
        self.unseen.get(session).is_some_and(|unseen| unseen.contains(tab))
    }

    /// The tab is on screen. Returns whether it was marked.
    pub fn sees(&mut self, session: &str, tab: &str) -> bool {
        self.unseen.get_mut(session).is_some_and(|unseen| unseen.remove(tab))
    }

    pub fn forget(&mut self, session: &str) {
        self.unseen.remove(session);
        self.known.remove(session);
        self.current.remove(session);
        self.missing.remove(session);
        self.moved.take_if(|moved| moved.session == session);
    }

    /// The person drags the divider. Returns the question for one of another session that they dragged right before.
    pub fn move_divider(&mut self, session: &str, directory: &str, ratio: f32, at: Instant) -> Option<Question> {
        let other = |moved: &mut Moved| !moved.sent && moved.session != session;
        let before = self.moved.take_if(other).map(|moved| self.tell(&moved));
        let ratio = ratio.clamp(SHARES.0, SHARES.1);
        let (session, directory) = (session.to_owned(), directory.to_owned());
        self.moved = Some(Moved { session, directory, ratio, at, sent: false });
        before
    }

    /// The question for a divider that rests now. `Err` says how long until one may.
    pub fn rested(&mut self, now: Instant) -> Result<Option<Question>, Duration> {
        let Some(mut moved) = self.moved.take_if(|moved| !moved.sent) else { return Ok(None) };
        let left = REST.saturating_sub(now.saturating_duration_since(moved.at));
        moved.sent = left.is_zero();
        let question = self.tell(&moved);
        self.moved = Some(moved);
        if left.is_zero() { Ok(Some(question)) } else { Err(left) }
    }

    fn tell(&self, moved: &Moved) -> Question {
        self.ask(&moved.session, &moved.directory, Ask::Resize { ratio: moved.ratio })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ses_root";

    fn file(path: &str) -> Item {
        Item::File { path: path.into(), lines: None }
    }

    /// Each path is a file on a side of its own.
    fn sides(ratio: f32, paths: &[&str]) -> Value {
        let side = |(at, path): (usize, &&str)| {
            let id = (at + 1).to_string();
            json!({"open": id, "tabs": [{"id": id, "item": file(path), "by": "agent", "shown": 1}]})
        };
        json!({"sides": paths.iter().enumerate().map(side).collect::<Vec<_>>(), "ratio": ratio})
    }

    fn canvas(revision: u64, sides: Value) -> Value {
        json!({"revision": revision, "next": 9, "sides": sides["sides"], "front": 0, "ratio": sides["ratio"]})
    }

    fn event(canvases: &mut Canvases, canvas: Value) {
        canvases.changed(ID, &canvas).unwrap();
    }

    /// Asks `question`, and gives it the next ticket.
    fn put(canvases: &mut Canvases, question: Question) -> Ticket {
        static TICKETS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let ticket = Ticket(TICKETS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        canvases.asked(ticket, question);
        ticket
    }

    fn put_read(canvases: &mut Canvases) -> Ticket {
        let question = canvases.read(ID, "/work").expect("neither here nor on its way");
        put(canvases, question)
    }

    fn files(canvases: &Canvases) -> Vec<&str> {
        let tabs = canvases.get(ID).unwrap().tabs();
        let path = tabs.map(|tab| match &tab.item {
            Item::File { path, .. } => &**path,
            other => panic!("{other:?} is no file"),
        });
        path.collect()
    }

    fn drawn(canvases: &Canvases) -> f32 {
        canvases.ratio(ID)
    }

    /// The same files are tried on the plugin itself (`team/config/canvas/format.test.ts`).
    #[test]
    fn the_examples_of_the_format_are_what_the_window_says_and_reads() {
        let show = |item: Item, beside| Ask::Show { item, beside };
        let rooms = Item::File { path: "docs/rooms.md".into(), lines: Some((2, 3)) };
        let web = Item::Web { address: "https://example.org/lamps".into(), profile: Default::default() };
        let asks = [
            ("read", Ask::Read, vec![]),
            ("show", show(file("docs/guide.md"), false), vec!["1"]),
            ("show-tab", show(rooms, false), vec!["2"]),
            ("show-beside", show(web, true), vec!["2", "3"]),
            ("resize", Ask::Resize { ratio: 0.25 }, vec!["2", "3"]),
            ("open", Ask::Open { tab: "1".into() }, vec!["1", "3"]),
            ("typing", Ask::Typing { path: "docs/guide.md".into(), until: 4_102_444_800_000 }, vec!["1", "3"]),
            ("typing-tab", Ask::TypingIn { tab: "3".into(), until: 4_102_444_800_000 }, vec!["1", "3"]),
            ("close", Ask::Close { tab: "3".into() }, vec!["1"]),
            ("show-terminal", show(Item::Terminal { name: "Terminal 1".into(), id: None }, false), vec!["4"]),
            ("terminal", Ask::Terminal { tab: "4".into(), id: "pty_lamps".into() }, vec!["4"]),
            ("share", Ask::Share { terminal: "pty_lamps".into(), how: How::Start }, vec!["4"]),
            ("share-keep", Ask::Share { terminal: "pty_lamps".into(), how: How::Keep }, vec!["4"]),
            ("share-stop", Ask::Share { terminal: "pty_lamps".into(), how: How::Stop }, vec!["4"]),
            ("move", Ask::Move { tab: "4".into(), side: 0, before: Some("1".into()) }, vec!["4"]),
        ];
        for (name, ask, front) in asks {
            let path = format!("{}/../../format/display/{name}.json", env!("CARGO_MANIFEST_DIR"));
            let example: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let question = Canvases::default().ask("ses_lighthouse", "/work/lighthouse", ask);
            let Command::Display { method, input, .. } = question.command() else { unreachable!() };
            assert_eq!(input, example["request"]["body"]["input"], "{name}");
            assert!(example["request"]["path"].as_str().unwrap().contains(&format!("canvas/{method}?")), "{name}");
            let canvas = Canvas::parse(&example["response"]["body"]["output"]).unwrap();
            assert_eq!(canvas.sides.iter().map(|side| &*side.front().id).collect::<Vec<_>>(), front, "{name}");
            let shares = canvas.shared.iter().any(|one| one.terminal == "pty_lamps");
            assert_eq!(shares, ["share", "share-keep"].contains(&name), "{name}");
        }
    }

    #[test]
    fn says_so_when_a_canvas_has_an_unknown_shape() {
        let good = canvas(1, sides(0.5, &["a.md", "b.rs"]));
        assert!(Canvas::parse(&good).is_ok());
        for (place, odd) in [
            ("/sides/0/open", json!("7")),
            ("/sides/0/tabs", json!([])),
            ("/sides/1/tabs/0/item", json!({"kind": "tv"})),
            ("/sides/1/tabs/0/by", json!("nobody")),
            ("/front", json!(2)),
            ("/sides", json!(null)),
        ] {
            let mut canvas = good.clone();
            *canvas.pointer_mut(place).unwrap() = odd;
            assert!(Canvas::parse(&canvas).is_err(), "{place}");
        }
        assert!(Canvas::parse(&json!({"revision": 1, "next": 1, "root": null})).is_err(), "the plugin is an older one");
    }

    #[test]
    fn a_tab_comes_forward_before_the_server_knows() {
        let mut canvases = Canvases::default();
        event(&mut canvases, canvas(1, sides(0.5, &["a.md", "b.rs"])));
        canvases.open(ID, "2");
        assert_eq!(canvases.get(ID).unwrap().front, 1);
        event(&mut canvases, canvas(2, sides(0.5, &["a.md", "b.rs"])));
        assert_eq!(canvases.get(ID).unwrap().front, 0, "the server decides");
    }

    #[test]
    fn an_older_answer_does_not_undo_a_newer_event() {
        let mut canvases = Canvases::default();
        let read = put_read(&mut canvases);
        assert!(canvases.read(ID, "/work").is_none(), "asked twice");
        event(&mut canvases, canvas(2, sides(0.5, &["new.md"])));
        assert_eq!(canvases.answered(read, &Ok(canvas(1, sides(0.5, &["old.md"])))), None);
        assert_eq!(files(&canvases), ["new.md"]);
    }

    #[test]
    fn reads_again_after_a_gap_and_believes_the_answer() {
        let mut canvases = Canvases::default();
        event(&mut canvases, canvas(7, sides(0.5, &["a.md"])));
        assert!(canvases.read(ID, "/work").is_none());
        canvases.gap();
        assert_eq!(files(&canvases), ["a.md"], "stays on screen meanwhile");
        let read = put_read(&mut canvases);
        // A server that lost its data counts from the start again.
        canvases.answered(read, &Ok(canvas(1, sides(0.5, &["b.md"]))));
        assert_eq!(files(&canvases), ["b.md"]);
    }

    #[test]
    fn a_divider_follows_the_pointer_until_the_server_knows() {
        let mut canvases = Canvases::default();
        event(&mut canvases, canvas(1, sides(0.5, &["a.md", "b.rs"])));
        let start = Instant::now();
        assert!(canvases.move_divider(ID, "/work", 0.6, start).is_none());
        assert!(canvases.move_divider(ID, "/work", 0.99, start + REST / 2).is_none());
        assert_eq!(drawn(&canvases), SHARES.1, "no pane disappears");
        assert_eq!(canvases.rested(start + REST).err(), Some(REST / 2), "still moving");
        let told = canvases.rested(start + 2 * REST).unwrap().unwrap();
        assert_eq!(told.ask, Ask::Resize { ratio: SHARES.1 });
        assert!(canvases.rested(start + 3 * REST).unwrap().is_none(), "told once");
        assert_eq!(drawn(&canvases), SHARES.1);

        // It moves again before the answer, which is about the place before.
        canvases.move_divider(ID, "/work", 0.2, start + 3 * REST);
        let resize = put(&mut canvases, told);
        canvases.answered(resize, &Ok(canvas(2, sides(SHARES.1, &["a.md", "b.rs"]))));
        assert_eq!(drawn(&canvases), 0.2);
        let told = canvases.rested(start + 5 * REST).unwrap().unwrap();
        let resize = put(&mut canvases, told);
        canvases.answered(resize, &Ok(canvas(3, sides(0.2, &["a.md", "b.rs"]))));
        event(&mut canvases, canvas(4, sides(0.7, &["a.md", "b.rs"])));
        assert_eq!(drawn(&canvases), 0.7, "the server decides again");
    }

    #[test]
    fn the_divider_of_another_session_does_not_swallow_the_first() {
        let mut canvases = Canvases::default();
        let start = Instant::now();
        canvases.move_divider(ID, "/work", 0.6, start);
        let first = canvases.move_divider("ses_other", "/work", 0.3, start).unwrap();
        assert_eq!(first.ask, Ask::Resize { ratio: 0.6 });
    }

    #[test]
    fn a_server_without_the_plugin_is_asked_again_when_its_plugins_change() {
        let mut canvases = Canvases::default();
        for _ in 0..2 {
            let read = put_read(&mut canvases);
            assert_eq!(canvases.answered(read, &Err(DisplayRefusal::NoPlugin)), None);
            assert_eq!(canvases.missing(ID), Some(&Missing::NoPlugin));
            assert!(canvases.plugins_changed());
            assert!(!canvases.plugins_changed());
            assert_eq!(canvases.missing(ID), None);
        }
        assert!(canvases.read(ID, "/work").is_some());
    }

    #[test]
    fn says_why_the_plugin_refused() {
        let mut canvases = Canvases::default();
        event(&mut canvases, canvas(1, sides(0.5, &["a.md"])));
        let show = canvases.ask(ID, "/work", Ask::Show { item: file("gone.md"), beside: false });
        let show = put(&mut canvases, show);
        let no = Err(DisplayRefusal::Refused("There is no file gone.md.".into()));
        assert_eq!(canvases.answered(show, &no).as_deref(), Some("There is no file gone.md."));
        assert_eq!(files(&canvases), ["a.md"]);
        canvases.gap();
        let read = put_read(&mut canvases);
        let failed = Err(DisplayRefusal::Refused("The canvas can't be read.".into()));
        assert_eq!(canvases.answered(read, &failed), None);
        assert_eq!(canvases.missing(ID), Some(&Missing::Failed("The canvas can't be read.".into())));
    }

    /// The user can still have something unsaved in a file of another project, whose folder can be gone.
    #[test]
    fn a_file_of_another_folder_says_nothing_about_the_display_that_is_open() {
        for refusal in [
            DisplayRefusal::NoPlugin,
            DisplayRefusal::Refused("The folder /gone isn't there any more.".into()),
            DisplayRefusal::Failed("It broke.".into()),
        ] {
            let mut canvases = Canvases::default();
            event(&mut canvases, canvas(1, sides(0.5, &["a.md"])));
            let typing = canvases.ask(ID, "/gone", Ask::Typing { path: "notes.md".into(), until: 9 });
            let typing = put(&mut canvases, typing);
            let said = canvases.answered(typing, &Err(refusal)).expect("nothing that fails is kept from the user");
            assert!(said.starts_with("notes.md: "), "{said}");
            assert_eq!(canvases.missing(ID), None);
            assert_eq!(files(&canvases), ["a.md"]);
        }
    }

    #[test]
    fn an_answer_from_before_a_break_in_the_connection_counts_for_nothing() {
        let mut canvases = Canvases::default();
        let before = put_read(&mut canvases);
        canvases.gap();
        put_read(&mut canvases);
        assert_eq!(canvases.answered(before, &Err(DisplayRefusal::NoPlugin)), None);
        assert_eq!(canvases.missing(ID), None);
    }
}
