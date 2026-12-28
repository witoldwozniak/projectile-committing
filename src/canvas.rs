//! The canvas of each conversation and thread: files side by side, which the agent chooses. The server keeps it, in a
//! plugin (team/config/canvas/), so it stays when the window closes.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use opencode_kit::async_task::{AsyncQueue, async_queue, sleep_async};
use opencode_kit::client::Server;
use opencode_kit::integration::location_query;
use opencode_kit::wire_error::{WireError, WireKind};
use rune::Waker;
use serde_json::{Value, json};

use crate::flights::Flights;

const RPC: &str = "command-center.canvas";
/// The event that brings a canvas that changed.
pub const CHANGED: &str = "rpc.command-center.canvas.changed";
/// The plugin takes no share outside these.
const SHARES: (f32, f32) = (0.05, 0.95);
/// A divider that rested this long is where the person wants it.
const REST: Duration = Duration::from_millis(300);
/// How long the server gets to load the plugins of a folder, and how often it's asked meanwhile.
const LOADING: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    Row,
    Column,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub id: String,
    /// The path in the conversation's folder.
    pub file: String,
    /// The lines to look at.
    pub lines: Option<(u32, u32)>,
    /// Grows when the agent shows it again.
    pub shown: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub id: String,
    pub along: Along,
    /// The share of the first part.
    pub ratio: f32,
    pub first: Part,
    pub second: Part,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Pane(Pane),
    Split(Box<Split>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Canvas {
    revision: u64,
    pub root: Option<Part>,
}

impl Canvas {
    fn parse(canvas: &Value) -> Result<Canvas, String> {
        let odd = || format!("the canvas has a shape this app doesn't know: {canvas}");
        let revision = canvas["revision"].as_u64().ok_or_else(odd)?;
        let root = match &canvas["root"] {
            Value::Null => None,
            root => Some(Part::parse(root).ok_or_else(odd)?),
        };
        Ok(Canvas { revision, root })
    }

    /// From left to right and top to bottom.
    pub fn panes(&self) -> Vec<&Pane> {
        fn collect<'a>(part: &'a Part, into: &mut Vec<&'a Pane>) {
            match part {
                Part::Pane(pane) => into.push(pane),
                Part::Split(split) => {
                    collect(&split.first, into);
                    collect(&split.second, into);
                }
            }
        }
        let mut panes = Vec::new();
        self.root.iter().for_each(|root| collect(root, &mut panes));
        panes
    }
}

impl Part {
    fn parse(part: &Value) -> Option<Part> {
        let id = part["id"].as_str()?.to_owned();
        match part["kind"].as_str()? {
            "pane" => {
                let line = |at: usize| u32::try_from(part["lines"][at].as_u64()?).ok();
                let lines = if part["lines"].is_null() { None } else { Some((line(0)?, line(1)?)) };
                let file = part["file"].as_str()?.to_owned();
                Some(Part::Pane(Pane { id, file, lines, shown: part["shown"].as_u64()? }))
            }
            "split" => {
                let along = match part["along"].as_str()? {
                    "row" => Along::Row,
                    "column" => Along::Column,
                    _ => return None,
                };
                let ratio = part["ratio"].as_f64()? as f32;
                let (first, second) = (Part::parse(&part["first"])?, Part::parse(&part["second"])?);
                Some(Part::Split(Box::new(Split { id, along, ratio, first, second })))
            }
            _ => None,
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
    Show { file: String },
    Close { pane: String },
    Resize { split: String, ratio: f32 },
}

pub struct Question {
    pub session: String,
    directory: String,
    pub ask: Ask,
}

pub struct Answer {
    question: Question,
    canvas: Result<Canvas, WireError>,
}

#[cfg(test)]
impl Answer {
    pub fn failed(question: Question, why: &str) -> Answer {
        Answer { question, canvas: Err(why.to_owned().into()) }
    }
}

/// Asks the plugin one question after the other, so changes are made in the order the person made them.
pub fn connect(server: Server, waker: Waker) -> (AsyncQueue<Question>, Receiver<Answer>) {
    let (answers, inbox) = channel();
    let questions = async_queue("canvas", move |question: Question| {
        let (server, answers, waker) = (server.clone(), answers.clone(), waker.clone());
        async move {
            let canvas = put(&server, &question).await;
            // Nobody listens any more once the window is closed.
            if answers.send(Answer { question, canvas }).is_err() {
                return ControlFlow::Break(());
            }
            waker();
            ControlFlow::Continue(())
        }
    });
    (questions, inbox)
}

async fn put(server: &Server, question: &Question) -> Result<Canvas, WireError> {
    let session = &question.session;
    let (method, input) = match &question.ask {
        Ask::Read => ("read", json!({"session": session})),
        Ask::Show { file } => ("show", json!({"session": session, "file": file})),
        Ask::Close { pane } => ("close", json!({"session": session, "pane": pane})),
        Ask::Resize { split, ratio } => ("resize", json!({"session": session, "split": split, "ratio": ratio})),
    };
    let path = format!("/api/rpc/{RPC}/{method}{}", location_query(Some(&question.directory)));
    let started = Instant::now();
    let answer = loop {
        match server.write("POST", &path, Some(json!({ "input": input }))).await {
            Err(error) if is_unavailable(&error) && started.elapsed() < LOADING => sleep_async(AGAIN).await,
            answer => break answer?,
        }
    };
    Canvas::parse(&answer["output"]).map_err(WireError::from)
}

/// Whether nobody in the folder knows the canvas. The question loads the folder's plugins when they weren't, and the
/// server answers this until they are there.
fn is_unavailable(error: &WireError) -> bool {
    let WireKind::Status { status: 400, message: Some(message), .. } = &error.kind else { return false };
    message.starts_with("RPC is unavailable")
}

/// Whether the server says that it has no canvas. An OpenCode too old for plugins like it answers 404.
fn is_unknown(error: &WireError) -> bool {
    matches!(error.kind, WireKind::Status { status: 404, .. }) || is_unavailable(error)
}

/// The words of the plugin when it refused, without the transport's.
fn words(error: &WireError) -> String {
    match &error.kind {
        WireKind::Status { status: 400, message: Some(message), .. } => message.clone(),
        _ => crate::chat::plain(error),
    }
}

/// A divider that the person moved.
struct Moved {
    session: String,
    directory: String,
    split: String,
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
    reads: Flights<String>,
    moved: Option<Moved>,
}

impl Canvases {
    pub fn get(&self, session: &str) -> Option<&Canvas> {
        self.known.get(session)
    }

    pub fn missing(&self, session: &str) -> Option<&Missing> {
        self.missing.get(session)
    }

    /// The share of the first part of `split` as it's drawn: a divider follows the pointer before the server knows.
    pub fn ratio(&self, session: &str, split: &Split) -> f32 {
        let moved = self.moved.as_ref().filter(|moved| moved.session == session && moved.split == split.id);
        moved.map_or(split.ratio, |moved| moved.ratio)
    }

    /// The question that brings the canvas of `session`, unless it's here or on its way.
    pub fn read(&mut self, session: &str, directory: &str) -> Option<Question> {
        if self.current.contains(session) || self.reads.flying(&session.to_owned()) {
            return None;
        }
        self.reads.leave(session.to_owned());
        Some(self.ask(session, directory, Ask::Read))
    }

    pub fn ask(&self, session: &str, directory: &str, ask: Ask) -> Question {
        Question { session: session.to_owned(), directory: directory.to_owned(), ask }
    }

    /// Events may have been missed. What is known stays on screen until it's read again.
    pub fn gap(&mut self) {
        self.current.clear();
        self.reads = Flights::default();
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

    /// An event brought the canvas of a session.
    pub fn changed(&mut self, data: &Value) -> Result<(), String> {
        let session = data["session"].as_str().ok_or("a canvas came without its conversation")?;
        self.arrived(session, Canvas::parse(&data["canvas"])?);
        Ok(())
    }

    /// Returns what went wrong when it's for the person to know at once.
    pub fn answered(&mut self, answer: Answer) -> Option<String> {
        let Answer { question: Question { session, ask, .. }, canvas } = answer;
        if ask == Ask::Read {
            self.reads.land(&session);
        }
        if let Ask::Resize { split, .. } = &ask {
            // Unless it moved again in the meantime.
            self.moved.take_if(|moved| moved.sent && moved.session == session && moved.split == *split);
        }
        let error = match canvas {
            Ok(canvas) => {
                self.arrived(&session, canvas);
                return None;
            }
            Err(error) => error,
        };
        if is_unknown(&error) {
            self.missing.insert(session, Missing::NoPlugin);
            let words = "The canvas didn't change: this OpenCode server doesn't have its plugin.";
            return (ask != Ask::Read).then(|| words.to_owned());
        }
        if ask == Ask::Read {
            self.missing.insert(session, Missing::Failed(words(&error)));
            return None;
        }
        Some(words(&error))
    }

    fn arrived(&mut self, session: &str, canvas: Canvas) {
        self.missing.remove(session);
        // An answer can be older than an event that came before it.
        let newer = |known: &Canvas| canvas.revision >= known.revision;
        if !self.current.contains(session) || self.known.get(session).is_none_or(newer) {
            self.known.insert(session.to_owned(), canvas);
        }
        self.current.insert(session.to_owned());
    }

    pub fn forget(&mut self, session: &str) {
        self.known.remove(session);
        self.current.remove(session);
        self.missing.remove(session);
        self.moved.take_if(|moved| moved.session == session);
    }

    /// The person drags a divider. Returns the question for another one that they dragged right before.
    pub fn move_divider(
        &mut self,
        session: &str,
        directory: &str,
        split: &str,
        ratio: f32,
        at: Instant,
    ) -> Option<Question> {
        let other = |moved: &mut Moved| !moved.sent && (moved.session != session || moved.split != split);
        let before = self.moved.take_if(other).map(|moved| self.tell(&moved));
        let ratio = ratio.clamp(SHARES.0, SHARES.1);
        let (session, directory, split) = (session.to_owned(), directory.to_owned(), split.to_owned());
        self.moved = Some(Moved { session, directory, split, ratio, at, sent: false });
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
        self.ask(&moved.session, &moved.directory, Ask::Resize { split: moved.split.clone(), ratio: moved.ratio })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ses_root";

    fn pane(id: &str, file: &str) -> Value {
        json!({"kind": "pane", "id": id, "shown": 1, "file": file})
    }

    fn split(ratio: f32) -> Value {
        let (first, second) = (pane("1", "a.md"), pane("2", "b.rs"));
        json!({"kind": "split", "id": "3", "along": "row", "ratio": ratio, "first": first, "second": second})
    }

    fn canvas(revision: u64, root: Value) -> Value {
        json!({"revision": revision, "next": 9, "root": root})
    }

    fn event(canvases: &mut Canvases, canvas: Value) {
        canvases.changed(&json!({"session": ID, "canvas": canvas})).unwrap();
    }

    fn answer(canvases: &Canvases, ask: Ask, canvas: Result<Value, WireError>) -> Answer {
        let canvas = canvas.map(|canvas| Canvas::parse(&canvas).unwrap());
        Answer { question: canvases.ask(ID, "/work", ask), canvas }
    }

    fn refused(status: u16, message: &str) -> WireError {
        let mut error = WireError::from(String::new());
        error.kind = WireKind::Status { status, message: Some(message.into()), tag: None };
        error
    }

    fn files(canvases: &Canvases) -> Vec<&str> {
        canvases.get(ID).unwrap().panes().into_iter().map(|pane| &*pane.file).collect()
    }

    fn drawn(canvases: &Canvases) -> f32 {
        let Some(Part::Split(split)) = &canvases.get(ID).unwrap().root else { panic!("not split") };
        canvases.ratio(ID, split)
    }

    #[test]
    fn reads_a_canvas() {
        let mut root = split(0.25);
        root["second"]["lines"] = json!([40, 52]);
        let read = Canvas::parse(&canvas(4, root)).unwrap();
        let panes = read.panes();
        assert_eq!(
            panes.iter().map(|pane| (&*pane.id, &*pane.file)).collect::<Vec<_>>(),
            [("1", "a.md"), ("2", "b.rs")]
        );
        assert_eq!((panes[0].lines, panes[1].lines), (None, Some((40, 52))));
        assert_eq!(Canvas::parse(&canvas(0, Value::Null)).unwrap().root, None);
    }

    #[test]
    fn says_so_when_a_canvas_has_an_unknown_shape() {
        let mut sideways = split(0.5);
        sideways["along"] = json!("diagonal");
        let mut line = pane("1", "a.md");
        line["lines"] = json!([1]);
        let mut deep = split(0.5);
        deep["second"] = json!({"kind": "terminal", "id": "2"});
        for root in [sideways, line, deep, json!({"kind": "pane", "id": "1"}), json!("a.md")] {
            assert!(Canvas::parse(&canvas(1, root.clone())).is_err(), "{root}");
        }
        assert!(Canvas::parse(&json!({"root": null})).is_err());
    }

    #[test]
    fn an_older_answer_does_not_undo_a_newer_event() {
        let mut canvases = Canvases::default();
        assert!(canvases.read(ID, "/work").is_some());
        assert!(canvases.read(ID, "/work").is_none(), "asked twice");
        event(&mut canvases, canvas(2, pane("2", "new.md")));
        let late = answer(&canvases, Ask::Read, Ok(canvas(1, pane("1", "old.md"))));
        assert_eq!(canvases.answered(late), None);
        assert_eq!(files(&canvases), ["new.md"]);
    }

    #[test]
    fn reads_again_after_a_gap_and_believes_the_answer() {
        let mut canvases = Canvases::default();
        event(&mut canvases, canvas(7, pane("1", "a.md")));
        assert!(canvases.read(ID, "/work").is_none());
        canvases.gap();
        assert_eq!(files(&canvases), ["a.md"], "stays on screen meanwhile");
        assert!(canvases.read(ID, "/work").is_some());
        // A server that lost its data counts from the start again.
        let fresh = answer(&canvases, Ask::Read, Ok(canvas(1, pane("1", "b.md"))));
        canvases.answered(fresh);
        assert_eq!(files(&canvases), ["b.md"]);
    }

    #[test]
    fn a_divider_follows_the_pointer_until_the_server_knows() {
        let mut canvases = Canvases::default();
        event(&mut canvases, canvas(1, split(0.5)));
        let start = Instant::now();
        assert!(canvases.move_divider(ID, "/work", "3", 0.6, start).is_none());
        assert!(canvases.move_divider(ID, "/work", "3", 0.99, start + REST / 2).is_none());
        assert_eq!(drawn(&canvases), SHARES.1, "no pane disappears");
        assert_eq!(canvases.rested(start + REST).err(), Some(REST / 2), "still moving");
        let told = canvases.rested(start + 2 * REST).unwrap().unwrap();
        assert_eq!(told.ask, Ask::Resize { split: "3".into(), ratio: SHARES.1 });
        assert!(canvases.rested(start + 3 * REST).unwrap().is_none(), "told once");
        assert_eq!(drawn(&canvases), SHARES.1);

        // It moves again before the answer, which is about the place before.
        canvases.move_divider(ID, "/work", "3", 0.2, start + 3 * REST);
        let done = answer(&canvases, told.ask, Ok(canvas(2, split(SHARES.1))));
        canvases.answered(done);
        assert_eq!(drawn(&canvases), 0.2);
        let told = canvases.rested(start + 5 * REST).unwrap().unwrap();
        let done = answer(&canvases, told.ask, Ok(canvas(3, split(0.2))));
        canvases.answered(done);
        event(&mut canvases, canvas(4, split(0.7)));
        assert_eq!(drawn(&canvases), 0.7, "the server decides again");
    }

    #[test]
    fn a_second_divider_does_not_swallow_the_first() {
        let mut canvases = Canvases::default();
        let start = Instant::now();
        canvases.move_divider(ID, "/work", "3", 0.6, start);
        let first = canvases.move_divider(ID, "/work", "5", 0.3, start).unwrap();
        assert_eq!(first.ask, Ask::Resize { split: "3".into(), ratio: 0.6 });
    }

    #[test]
    fn a_server_without_the_plugin_is_asked_again_when_its_plugins_change() {
        let mut canvases = Canvases::default();
        for error in [refused(404, "Not found"), refused(400, "RPC is unavailable: command-center.canvas")] {
            canvases.read(ID, "/work");
            let none = answer(&canvases, Ask::Read, Err(error));
            assert_eq!(canvases.answered(none), None);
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
        event(&mut canvases, canvas(1, pane("1", "a.md")));
        let ask = Ask::Show { file: "gone.md".into() };
        let no = answer(&canvases, ask, Err(refused(400, "There is no file gone.md.")));
        assert_eq!(canvases.answered(no).as_deref(), Some("There is no file gone.md."));
        assert_eq!(files(&canvases), ["a.md"]);
        let failed = answer(&canvases, Ask::Read, Err(refused(400, "The canvas can't be read.")));
        assert_eq!(canvases.answered(failed), None);
        assert_eq!(canvases.missing(ID), Some(&Missing::Failed("The canvas can't be read.".into())));
    }

    #[test]
    fn a_change_waits_until_the_server_has_loaded_the_plugins_of_the_folder() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server::new(&format!("http://{}", listener.local_addr().unwrap()));
        let answering = std::thread::spawn(move || {
            let loading = json!({"type": "rpc.unavailable", "message": format!("RPC is unavailable: {RPC}")});
            let done = json!({"output": canvas(1, pane("1", "a.md"))});
            for (status, body) in [("400 Bad Request", loading), ("200 OK", done)] {
                let mut request = BufReader::new(listener.accept().unwrap().0);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    request.read_line(&mut line).unwrap();
                    let line = line.trim().to_ascii_lowercase();
                    if let Some(value) = line.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                request.read_exact(&mut vec![0; length]).unwrap();
                let (body, socket) = (body.to_string(), request.get_mut());
                let head = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\nconnection: close\r\n");
                write!(socket, "{head}content-length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let (questions, inbox) = connect(server, std::sync::Arc::new(|| {}));
        questions.send(Canvases::default().ask(ID, "/work", Ask::Show { file: "a.md".into() })).ok().unwrap();
        let answer = inbox.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(answer.canvas.unwrap().panes()[0].file, "a.md");
        answering.join().unwrap();
    }
}
