//! Web editors run in a browser: the one on the display, or the user's own. This program serves them their page, their
//! file and nothing else, on this computer only. Every open file has an address that can't be guessed, and the page may
//! load nothing from elsewhere.
//!
//! The page's side is `web/frame.ts`. It asks for these, next to its own address:
//!
//! - `POST open` says that a page is there: `{"viewer": 2}`. One that was there before gets 410 from then on, because two
//!   pages would overwrite each other.
//! - `GET next?viewer=2&after=3` gives `{"turn": 4, "text": "…", "mixed": false}` once there is a turn after 3, and 204
//!   when there was none for a while. `mixed` says that the text has changes by the user and by somebody else, so what the
//!   editor calculates from it belongs into the file.
//! - `POST change?viewer=2` takes `{"turn": 4, "before": "…", "after": "…", "open": […]}`: what the editor made of the text of turn 4
//!   when it opened it, what the user has made of that since, and what `words` would say now. With `&last=1` the page is being left and nothing in it
//!   is open any more.
//! - `POST tell?viewer=2` takes something for the window to do, such as a comment ([`crate::Told`]). It is answered once
//!   the window has done it, with 204, or with 200 when it couldn't and has told the user.
//! - `POST ask?viewer=2` takes a question to the [`Answers`] of a file that isn't read whole, and gives `{"ok": …}` or
//!   `{"error": "…"}`. It is answered on the thread of its connection, so it may take a while.
//! - `GET kept` gives what the page had the window keep for this file, or `null`.
//! - `POST copy?viewer=2` takes `{"text": "…", "html": "…", "image": "…"}` to the clipboard, and `POST paste?viewer=2` gives
//!   the same from there. The image is PNG in Base64, and all but the text can be missing. Only when the answer to `open` had `"clipboard": true`: the
//!   window has the clipboard then, because the display's browser can't use it for a page like these.
//! - `POST words?viewer=2` takes all that somebody types and that is in no change yet: `[{"where": "cell B4", "text": "…"}]`.
//!   An empty list says that nothing is open any more. When the page is gone, that is left of it ([`crate::words`]).
//! - `POST busy?viewer=2&now=1` says that the user is in the middle of something that isn't in any change yet, such as an
//!   open cell, and `now=0` that they aren't any more.
//! - `GET finish?viewer=2` is answered with 200 once the file is about to be closed, and with 204 when it wasn't for a
//!   while. The page then ends what the user is in the middle of, sends it, and says `POST finished?viewer=2`. The same
//!   question is answered with `{"begin": {"fresh": true}}` once the page gets the keyboard: it opens what the user would
//!   write in first, and says `POST begun?viewer=2`. `fresh`: the file is as a new one is.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use types::agents::Waker;

use crate::words::Words;
use crate::{Answers, Asset};

/// How long a question for the next turn stays open.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long a page may take to send something.
const SLOW: Duration = Duration::from_secs(20);
const MOST_HEAD: u64 = 16 * 1024;
const MOST_BODY: usize = 256 * 1024 * 1024;
/// The same for a question and for what the window is told.
const MOST_WORDS: usize = 1024 * 1024;
/// More than this isn't kept for the window while it doesn't take it.
const MOST_TOLD: usize = 100;

/// What a page may do: run what comes from here, and reach nothing else.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: \
                      blob:; font-src 'self' data:; connect-src 'self' data: blob:; worker-src 'self' blob:; base-uri \
                      'none'; form-action 'none'; frame-ancestors 'none'";

/// A change that a page sent.
#[derive(Debug, Deserialize, PartialEq)]
pub struct Sent {
    pub turn: u64,
    pub before: String,
    pub after: String,
    /// What is still open there and in none of the two. `None`: the page didn't say.
    #[serde(default)]
    pub open: Option<Vec<Words>>,
}

/// What the window and a page have in common.
#[derive(Default)]
struct Desk {
    turn: u64,
    text: String,
    mixed: bool,
    viewer: u64,
    /// The text of each turn as the page got it, from the one it was last known to have.
    given: Vec<(u64, String)>,
    /// What pages sent, with the text it was made from.
    sent: Vec<(Sent, String)>,
    /// What pages told the window, and who waits for whether it was done.
    told: Vec<(Value, Sender<bool>)>,
    kept: Value,
    /// What the page copied and the window hasn't taken yet.
    copied: Option<Clip>,
    /// The page wants what is on the clipboard: whether the window was asked for it, and what it said.
    pastes: Option<Pastes>,
    /// The file was closed.
    gone: bool,
    busy: bool,
    /// What the user types there and that is in no change yet.
    words: Vec<Words>,
    /// The same of a page that is gone, when nobody has taken it yet.
    left: Vec<Words>,
    /// The connections on which the page waits for an answer. One that it has closed says that the page is gone.
    waiting: Vec<(u64, TcpStream)>,
    /// The page is asked to finish, and has done so.
    finish: bool,
    finished: bool,
    begins: Begins,
}

/// How far a page is that gets the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Begins {
    #[default]
    No,
    /// `fresh`: the file is as a new one is.
    Asked {
        fresh: bool,
    },
    /// The page knows, and makes itself ready.
    Told {
        fresh: bool,
    },
    Ready,
}

/// What goes to the clipboard and comes from it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// Which copy this is: one that a page made has a name of its own, which the window puts on the clipboard too. Empty for
    /// what somebody else copied.
    #[serde(skip)]
    pub mark: String,
    /// A picture, as PNG in Base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Pastes {
    Asked,
    Told,
    Here(Clip),
}

struct Open {
    /// The window has the clipboard for the page.
    clipboard: bool,
    /// What a page copied last, as it was.
    last: Arc<Mutex<Clip>>,
    assets: &'static [Asset],
    desk: Mutex<Desk>,
    turned: Condvar,
    waker: Waker,
    answers: Mutex<Option<Answering>>,
}

struct Answering {
    answers: Box<dyn Answers>,
    /// The file has to be made first.
    new: bool,
}

impl Answering {
    fn answer(&mut self, ask: Value) -> Result<Value, String> {
        if self.new {
            self.answers.create()?;
            self.new = false;
        }
        self.answers.answer(ask)
    }
}

impl Open {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

type Pages = Arc<Mutex<HashMap<String, Arc<Open>>>>;

/// A name that nobody can guess, and that no two have.
fn random() -> String {
    let mut secret = [0; 24];
    getrandom::fill(&mut secret).expect("the system has random numbers");
    secret.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The servers for all open files. Each file has one of its own: a browser has six connections for one address, and every
/// page keeps some of them to hear what is new. With one server for all, what the user types in the third file would wait
/// behind them.
#[derive(Default)]
pub struct Servers {
    all: Vec<Server>,
    last: Arc<Mutex<Clip>>,
}

impl Servers {
    /// A page for one file, as [`Server::page`]. The server of a file that was closed is used again.
    pub fn page(
        &mut self,
        assets: &'static [Asset],
        turn: u64,
        text: &str,
        waker: Waker,
        clipboard: bool,
    ) -> Result<Page, String> {
        let free = self.all.iter().position(Server::is_free);
        let at = free.map_or_else(
            || {
                self.all.push(Server { last: self.last.clone(), ..Server::start()? });
                Ok::<_, String>(self.all.len() - 1)
            },
            Ok,
        )?;
        Ok(self.all[at].page(assets, turn, text, waker, clipboard))
    }
}

/// Runs until the window closes.
pub struct Server {
    at: SocketAddr,
    pages: Pages,
    last: Arc<Mutex<Clip>>,
}

impl Server {
    pub fn start() -> Result<Server, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|odd| odd.to_string())?;
        let at = listener.local_addr().map_err(|odd| odd.to_string())?;
        let pages = Pages::default();
        let shared = pages.clone();
        let serve = move || {
            for stream in listener.incoming().flatten() {
                let pages = shared.clone();
                let talk = std::thread::Builder::new().name("editor page".into());
                // Without a thread the page gets no answer, asks again and says so.
                talk.spawn(move || answer(stream, at, &pages)).ok();
            }
        };
        std::thread::Builder::new().name("editor pages".into()).spawn(serve).map_err(|odd| odd.to_string())?;
        Ok(Server { at, pages, last: Arc::default() })
    }

    fn is_free(&self) -> bool {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    /// A page for one file. It is there until it is dropped. `clipboard`: the window has the clipboard for it, and has to
    /// ask for [`Page::copied`] and [`Page::pastes`].
    pub fn page(&self, assets: &'static [Asset], turn: u64, text: &str, waker: Waker, clipboard: bool) -> Page {
        let token = random();
        let desk = Mutex::new(Desk { turn, text: text.to_owned(), ..Desk::default() });
        let last = self.last.clone();
        let open =
            Arc::new(Open { clipboard, last, assets, desk, turned: Condvar::new(), waker, answers: Mutex::default() });
        self.pages.lock().unwrap_or_else(PoisonError::into_inner).insert(token.clone(), open.clone());
        let address = format!("http://{}/{token}/", self.at);
        Page { address, token, open, pages: self.pages.clone() }
    }
}

pub struct Page {
    pub address: String,
    token: String,
    open: Arc<Open>,
    pages: Pages,
}

impl Page {
    /// `answers` has the file from now on. `new`: it makes the file first, if there is none.
    pub fn answered_by(self, answers: Box<dyn Answers>, new: bool) -> Page {
        *self.open.answers.lock().unwrap_or_else(PoisonError::into_inner) = Some(Answering { answers, new });
        self
    }

    /// The page finds `kept` when it is loaded.
    pub fn keep(&self, kept: Value) {
        self.open.desk().kept = kept;
    }

    /// What pages told the window since the last call. The page waits until it hears whether that was done.
    pub fn told(&self) -> Vec<(Value, Sender<bool>)> {
        std::mem::take(&mut self.open.desk().told)
    }

    /// What the page copied since the last call.
    pub fn copied(&self) -> Option<Clip> {
        self.open.desk().copied.take()
    }

    /// Whether the page wants what is on the clipboard. Says it once. The answer goes to [`Self::pasted`].
    pub fn pastes(&self) -> bool {
        let mut desk = self.open.desk();
        let asked = desk.pastes == Some(Pastes::Asked);
        if asked {
            desk.pastes = Some(Pastes::Told);
        }
        asked
    }

    /// `clip` is on the clipboard.
    pub fn pasted(&self, mut clip: Clip) {
        let last = self.open.last.lock().unwrap_or_else(PoisonError::into_inner);
        // What comes back from the clipboard has lost what only an editor understands, such as the formulas of cells. Only the
        // mark says that it is the same copy: another program can have copied the same words.
        if !clip.mark.is_empty() && clip.mark == last.mark {
            clip = last.clone();
        }
        let mut desk = self.open.desk();
        if desk.pastes.is_some() {
            desk.pastes = Some(Pastes::Here(clip));
            self.open.turned.notify_all();
        }
    }

    /// Whether anybody ever opened it.
    pub fn is_seen(&self) -> bool {
        self.open.desk().viewer > 0
    }

    /// Whether the user is in the middle of something, and whether the page has finished since it was asked to.
    pub fn is_busy(&self) -> (bool, bool) {
        let desk = self.open.desk();
        (desk.busy, desk.finished)
    }

    /// What the user types there and that is in no change yet.
    pub fn words(&self) -> Vec<Words> {
        self.open.desk().words.clone()
    }

    /// The same, of a page that is gone: it belongs to whoever takes it. `now`: the one that is there is gone too.
    pub fn left(&self, now: bool) -> Vec<Words> {
        let mut desk = self.open.desk();
        let mut left = std::mem::take(&mut desk.left);
        if now {
            left.append(&mut desk.words);
        }
        left
    }

    /// Whether the page is known to be gone. One that hangs isn't, and neither is one that was between two questions.
    pub fn is_gone(&self) -> bool {
        let desk = self.open.desk();
        // Whoever answers takes the connection out of the list first, for which it needs the desk. So nobody else uses it
        // here.
        desk.waiting.iter().any(|(_, line)| {
            let look = line.set_nonblocking(true).and_then(|()| line.peek(&mut [0]));
            line.set_nonblocking(false).ok();
            match look {
                Ok(read) => read == 0,
                Err(odd) => odd.kind() != std::io::ErrorKind::WouldBlock,
            }
        })
    }

    /// Whether a question of the page is being answered, such as a change that is saved.
    pub fn is_asking(&self) -> bool {
        matches!(self.open.answers.try_lock(), Err(TryLockError::WouldBlock))
    }

    /// Asks the page to end and send what the user is in the middle of, or takes that back.
    pub fn ask_to_finish(&self, finish: bool) {
        let mut desk = self.open.desk();
        (desk.finish, desk.finished) = (finish, false);
        self.open.turned.notify_all();
    }

    /// Has the page make itself ready for the keyboard, and returns whether it is. Call it until then. `fresh`: the file is as
    /// a new one is, so what the user would write in first is opened.
    pub fn begin(&self, fresh: bool) -> bool {
        let mut desk = self.open.desk();
        match desk.begins {
            Begins::No => {
                desk.begins = Begins::Asked { fresh };
                self.open.turned.notify_all();
            }
            Begins::Asked { .. } | Begins::Told { .. } => {}
            Begins::Ready => desk.begins = Begins::No,
        }
        // It was ready, and the next time it is asked anew.
        desk.begins == Begins::No
    }

    /// Whether it was asked to, and that wasn't taken back.
    pub fn is_to_finish(&self) -> bool {
        self.open.desk().finish
    }

    /// The earliest turn that a page can still send a change of.
    pub fn oldest(&self) -> u64 {
        let desk = self.open.desk();
        let sent = desk.sent.iter().map(|(sent, _)| sent.turn);
        desk.given.iter().map(|(turn, _)| *turn).chain(sent).min().unwrap_or(desk.turn)
    }

    /// What pages sent since the last call, each with the text it was made from.
    pub fn sent(&self) -> Vec<(Sent, String)> {
        std::mem::take(&mut self.open.desk().sent)
    }

    /// The file has `text` now, and `mixed` says whether not all of it is on disk. The page gets it when `turn` is a new one, and otherwise when it is loaded again.
    pub fn show(&self, turn: u64, text: &str, mixed: bool) {
        let mut desk = self.open.desk();
        if desk.text != text {
            text.clone_into(&mut desk.text);
        }
        if desk.turn != turn {
            (desk.turn, desk.mixed) = (turn, mixed);
            self.open.turned.notify_all();
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.token);
        let mut desk = self.open.desk();
        desk.gone = true;
        // Whoever waits for an answer hears that there is none.
        desk.told.clear();
        drop(desk);
        self.open.turned.notify_all();
        // An answer may still be on its way, and ending a program takes time. Neither holds up the window.
        let open = self.open.clone();
        let ends = move || drop(open.answers.lock().unwrap_or_else(PoisonError::into_inner).take());
        std::thread::Builder::new().name("editor ends".into()).spawn(ends).ok();
    }
}

struct Asked {
    post: bool,
    path: String,
    query: HashMap<String, u64>,
    body: Vec<u8>,
}

enum Reply {
    Asset(&'static Asset),
    Json(serde_json::Value),
    /// Nothing to say, or no: a status without words.
    Bare(&'static str),
}

/// How long a page waits for the clipboard. Another program may have it and not answer.
const CLIPBOARD: Duration = Duration::from_secs(5);

const NOTHING: Reply = Reply::Bare("204 No Content");
const ODD: Reply = Reply::Bare("400 Bad Request");
const UNKNOWN: Reply = Reply::Bare("404 Not Found");
const GONE: Reply = Reply::Bare("410 Gone");

fn answer(stream: TcpStream, at: SocketAddr, pages: &Pages) {
    // A page that went away in the middle hears nothing more, and has nothing to be told.
    let _ = stream.set_read_timeout(Some(SLOW)).and_then(|()| stream.set_write_timeout(Some(SLOW)));
    let reply = read(&stream, at).map_or(ODD, |asked| reply(&asked, &stream, pages));
    let (status, about, body) = match &reply {
        Reply::Asset(asset) => {
            let about = format!("Content-Type: {}\r\nContent-Encoding: gzip\r\n", asset.mime);
            ("200 OK", about, asset.gzip.to_vec())
        }
        Reply::Json(json) => ("200 OK", "Content-Type: application/json\r\n".to_owned(), json.to_string().into_bytes()),
        Reply::Bare(status) => (*status, String::new(), Vec::new()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\n{about}Content-Length: {}\r\nContent-Security-Policy: {POLICY}\r\nCache-Control: \
         no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = (&stream).write_all(head.as_bytes()).and_then(|()| (&stream).write_all(&body));
}

/// `None` for anything that isn't a plain question from a page of ours.
fn read(stream: &TcpStream, at: SocketAddr) -> Option<Asked> {
    let mut head = BufReader::new(stream).take(MOST_HEAD);
    let mut line = String::new();
    let mut next = |head: &mut std::io::Take<BufReader<&TcpStream>>| {
        line.clear();
        head.read_line(&mut line).ok().filter(|read| *read > 0)?;
        Some(line.trim_end().to_owned())
    };
    let first = next(&mut head)?;
    let (method, target) = first.strip_suffix(" HTTP/1.1")?.split_once(' ')?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let most = if path.ends_with("/ask") || path.ends_with("/tell") { MOST_WORDS } else { MOST_BODY };
    let mut length = 0;
    let mut host = false;
    loop {
        let line = next(&mut head)?;
        let Some((name, value)) = line.split_once(':') else { break line.is_empty().then_some(())? };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            // Another name for this computer means that somebody else's page is asking.
            "host" => host = value == at.to_string(),
            "origin" if value != format!("http://{at}") => return None,
            "content-length" => length = value.parse().ok().filter(|length| *length <= most)?,
            _ => {}
        }
    }
    if !host {
        return None;
    }
    let mut body = vec![0; length];
    head.set_limit(length as u64);
    head.read_exact(&mut body).ok()?;
    let pairs = query.split('&').filter_map(|pair| pair.split_once('='));
    let query = pairs.filter_map(|(name, value)| Some((name.to_owned(), value.parse().ok()?))).collect();
    Some(Asked { post: method == "POST", path: path.to_owned(), query, body })
}

/// Waits until `waits` is false, for [`PATIENCE`] at most, and says whether that was over first. The page is known to be
/// there meanwhile ([`Page::is_gone`]).
fn wait<'a>(open: &'a Open, line: &TcpStream, waits: impl Fn(&Desk) -> bool) -> (MutexGuard<'a, Desk>, bool) {
    static LINES: AtomicU64 = AtomicU64::new(0);
    let name = LINES.fetch_add(1, Ordering::Relaxed);
    let mut desk = open.desk();
    desk.waiting.extend(line.try_clone().ok().map(|line| (name, line)));
    let waited = open.turned.wait_timeout_while(desk, PATIENCE, |desk| waits(desk));
    let (mut desk, waited) = waited.unwrap_or_else(PoisonError::into_inner);
    desk.waiting.retain(|(one, _)| *one != name);
    (desk, waited.timed_out())
}

fn reply(asked: &Asked, line: &TcpStream, pages: &Pages) -> Reply {
    let Some((token, path)) = asked.path.trim_start_matches('/').split_once('/') else { return UNKNOWN };
    let open = pages.lock().unwrap_or_else(PoisonError::into_inner).get(token).cloned();
    let Some(open) = open else { return GONE };
    let number = |name: &str| asked.query.get(name).copied();
    match (asked.post, path) {
        (true, "open") => {
            let mut desk = open.desk();
            desk.viewer += 1;
            desk.given.clear();
            // What another page was in the middle of is lost with it.
            desk.busy = false;
            if let Begins::Told { fresh } = desk.begins {
                desk.begins = Begins::Asked { fresh };
            }
            let words = std::mem::take(&mut desk.words);
            desk.left.extend(words);
            open.turned.notify_all();
            Reply::Json(json!({"viewer": desk.viewer, "clipboard": open.clipboard}))
        }
        (false, "next") => {
            let (viewer, after) = (number("viewer"), number("after"));
            let mut desk = open.desk();
            if viewer == Some(desk.viewer)
                && let Some(at) = desk.given.iter().position(|(turn, _)| Some(*turn) == after)
            {
                // The page shows this turn. A change of the one before can still be on its way.
                desk.given.drain(..at.saturating_sub(1));
            }
            drop(desk);
            let waits = |desk: &Desk| !desk.gone && viewer == Some(desk.viewer) && after == Some(desk.turn);
            let (mut desk, too_long) = wait(&open, line, waits);
            if desk.gone || viewer != Some(desk.viewer) {
                return GONE;
            }
            if too_long {
                return NOTHING;
            }
            let (turn, text) = (desk.turn, desk.text.clone());
            desk.given.retain(|(given, _)| *given != turn);
            desk.given.push((turn, text.clone()));
            Reply::Json(json!({"turn": turn, "text": text, "mixed": desk.mixed}))
        }
        (true, "change") => {
            let Ok(mut sent) = serde_json::from_slice::<Sent>(&asked.body) else { return ODD };
            let mut desk = open.desk();
            if desk.gone || number("viewer") != Some(desk.viewer) {
                return GONE;
            }
            let Some(at) = desk.given.iter().position(|(turn, _)| *turn == sent.turn) else { return ODD };
            // The page never goes back to an earlier turn.
            desk.given.drain(..at);
            let from = desk.given[0].1.clone();
            // Only the newest of a turn counts: each has all that the user changed since they got it.
            desk.sent.retain(|(before, _)| before.turn != sent.turn);
            if let Some(open) = sent.open.take() {
                desk.words = open;
            }
            desk.sent.push((sent, from));
            if number("last") == Some(1) {
                desk.busy = false;
                desk.words.clear();
            }
            drop(desk);
            (open.waker)();
            NOTHING
        }
        (true, "tell") => {
            let Ok(told) = serde_json::from_slice(&asked.body) else { return ODD };
            let mut desk = open.desk();
            if desk.gone || number("viewer") != Some(desk.viewer) {
                return GONE;
            }
            if desk.told.len() == MOST_TOLD {
                return ODD;
            }
            let (done, hears) = channel();
            desk.told.push((told, done));
            drop(desk);
            (open.waker)();
            match hears.recv() {
                Ok(true) => NOTHING,
                Ok(false) => Reply::Json(Value::Null),
                Err(_) => GONE,
            }
        }
        (true, "ask") => {
            let Ok(ask) = serde_json::from_slice(&asked.body) else { return ODD };
            let desk = open.desk();
            if desk.gone || number("viewer") != Some(desk.viewer) {
                return GONE;
            }
            drop(desk);
            // One after the other: each answer may change what the next one is about.
            let mut answers = open.answers.lock().unwrap_or_else(PoisonError::into_inner);
            // It may have been closed while this waited. Another page may have come too, such as this one loaded again, but
            // what the user did here before that still counts.
            if open.desk().gone {
                return GONE;
            }
            let Some(answers) = answers.as_mut() else { return UNKNOWN };
            Reply::Json(answers.answer(ask).map_or_else(|why| json!({"error": why}), |ok| json!({"ok": ok})))
        }
        (true, "words") => {
            let Ok(words) = serde_json::from_slice::<Vec<Words>>(&asked.body) else { return ODD };
            let mut desk = open.desk();
            if desk.gone || number("viewer") != Some(desk.viewer) {
                return GONE;
            }
            desk.words = words;
            drop(desk);
            (open.waker)();
            NOTHING
        }
        (true, "copy") if open.clipboard => {
            let Ok(mut clip) = serde_json::from_slice::<Clip>(&asked.body) else { return ODD };
            clip.mark = random();
            let mut desk = open.desk();
            if desk.gone || number("viewer") != Some(desk.viewer) {
                return GONE;
            }
            *open.last.lock().unwrap_or_else(PoisonError::into_inner) = clip.clone();
            desk.copied = Some(clip);
            drop(desk);
            (open.waker)();
            NOTHING
        }
        (true, "paste") if open.clipboard => {
            let viewer = number("viewer");
            let mut desk = open.desk();
            if desk.gone || viewer != Some(desk.viewer) {
                return GONE;
            }
            desk.pastes = Some(Pastes::Asked);
            drop(desk);
            (open.waker)();
            let waits = |desk: &mut Desk| {
                !desk.gone && viewer == Some(desk.viewer) && !matches!(desk.pastes, Some(Pastes::Here(_)))
            };
            let waited = open.turned.wait_timeout_while(open.desk(), CLIPBOARD, waits);
            let (mut desk, _) = waited.unwrap_or_else(PoisonError::into_inner);
            match desk.pastes.take() {
                Some(Pastes::Here(clip)) => Reply::Json(json!(clip)),
                _ => NOTHING,
            }
        }
        (false, "kept") => Reply::Json(open.desk().kept.clone()),
        (true, "busy" | "finished" | "begun") => {
            let mut desk = open.desk();
            if desk.gone || number("viewer") != Some(desk.viewer) {
                return GONE;
            }
            match path {
                "busy" => desk.busy = number("now") == Some(1),
                "finished" => desk.finished = desk.finish,
                _ if matches!(desk.begins, Begins::Told { .. }) => desk.begins = Begins::Ready,
                _ => return ODD,
            }
            drop(desk);
            (open.waker)();
            NOTHING
        }
        (false, "finish") => {
            let viewer = number("viewer");
            let finishes = |desk: &Desk| desk.finish && !desk.finished;
            let begins = |desk: &Desk| matches!(desk.begins, Begins::Asked { .. });
            let waits = |desk: &Desk| !desk.gone && viewer == Some(desk.viewer) && !finishes(desk) && !begins(desk);
            let (mut desk, too_long) = wait(&open, line, waits);
            match desk.begins {
                _ if desk.gone || viewer != Some(desk.viewer) => GONE,
                _ if too_long => NOTHING,
                Begins::Asked { fresh } if !finishes(&desk) => {
                    desk.begins = Begins::Told { fresh };
                    Reply::Json(json!({"begin": {"fresh": fresh}}))
                }
                _ => Reply::Json(json!({})),
            }
        }
        (false, path) => {
            let path = if path.is_empty() { "index.html" } else { path };
            open.assets.iter().find(|asset| asset.path == path).map_or(UNKNOWN, Reply::Asset)
        }
        _ => UNKNOWN,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    const ASSETS: &[Asset] = &[Asset { path: "index.html", mime: "text/html", gzip: b"zipped" }];

    /// The page of a file with `text` in turn 1, and how often the window was woken.
    fn page(text: &str) -> (Server, Page, Arc<AtomicUsize>) {
        let server = Server::start().unwrap();
        let woken = Arc::new(AtomicUsize::new(0));
        let count = woken.clone();
        let wake = move || {
            count.fetch_add(1, Ordering::Relaxed);
        };
        let page = server.page(ASSETS, 1, text, Arc::new(wake), false);
        (server, page, woken)
    }

    /// The status and the body of the answer. `about` are more lines of the head.
    fn ask(server: &Server, method: &str, path: &str, about: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(server.at).unwrap();
        let about = if about.contains("Host:") { about.to_owned() } else { format!("Host: {}\r\n{about}", server.at) };
        let length = body.len();
        write!(stream, "{method} {path} HTTP/1.1\r\n{about}Content-Length: {length}\r\n\r\n{body}").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        assert!(head.contains("default-src 'none'"));
        (head[9..12].parse().unwrap(), body.to_owned())
    }

    fn change(turn: u64) -> String {
        json!({"turn": turn, "before": "b", "after": "a"}).to_string()
    }

    #[test]
    fn a_page_gets_the_file_and_sends_a_change() {
        let (server, page, woken) = page("one");
        let at = format!("/{}/", page.token);
        let to = |path: &str| format!("{at}{path}");
        assert_eq!(ask(&server, "GET", &at, "", ""), (200, "zipped".into()));
        assert_eq!(ask(&server, "GET", &to("../secret"), "", "").0, 404);
        assert_eq!(ask(&server, "POST", &to("open"), "", ""), (200, r#"{"viewer":1,"clipboard":false}"#.into()));
        assert_eq!(ask(&server, "POST", &to("change?viewer=1"), "", &change(1)).0, 400, "it never got turn 1");
        assert_eq!(
            ask(&server, "GET", &to("next?viewer=1"), "", ""),
            (200, r#"{"turn":1,"text":"one","mixed":false}"#.into())
        );
        page.show(1, "one and more", true);
        page.show(2, "two", true);
        assert_eq!(
            ask(&server, "GET", &to("next?viewer=1&after=1"), "", "").1,
            r#"{"turn":2,"text":"two","mixed":true}"#
        );
        assert_eq!(ask(&server, "POST", &to("change?viewer=1"), "", &change(1)).0, 204);
        assert_eq!(woken.load(Ordering::Relaxed), 1);
        let sent = Sent { turn: 1, before: "b".into(), after: "a".into(), open: None };
        assert_eq!(page.sent(), [(sent, "one".to_owned())], "with the text that it was made from");
        assert_eq!(page.sent(), []);
    }

    #[test]
    fn a_question_waits_for_the_next_turn() {
        let (server, page, _) = page("one");
        let at = format!("/{}/", page.token);
        ask(&server, "POST", &format!("{at}open"), "", "");
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| ask(&server, "GET", &format!("{at}next?viewer=1&after=1"), "", ""));
            std::thread::sleep(Duration::from_millis(100));
            assert!(!waits.is_finished());
            page.show(2, "two", true);
            assert_eq!(waits.join().unwrap().1, r#"{"turn":2,"text":"two","mixed":true}"#);
        });
    }

    #[test]
    fn nothing_is_open_after_the_last_change_of_a_page() {
        let (server, page, _) = page("one");
        let at = format!("/{}/", page.token);
        let to = |method: &str, path: &str, body: &str| ask(&server, method, &format!("{at}{path}"), "", body).0;
        to("POST", "open", "");
        to("GET", "next?viewer=1", "");
        to("POST", "busy?viewer=1&now=1", "");
        assert_eq!(to("POST", "change?viewer=1&last=0", &change(1)), 204);
        assert!(page.is_busy().0);
        assert_eq!(to("POST", "change?viewer=1&last=1", &change(1)), 204);
        assert!(!page.is_busy().0);
    }

    #[test]
    fn what_is_open_in_a_page_is_left_of_it() {
        let (server, page, _) = page("one");
        let at = format!("/{}/", page.token);
        let to = |method: &str, path: &str, body: &str| ask(&server, method, &format!("{at}{path}"), "", body).0;
        let words = |text: &str| json!([{"where": "cell B4", "text": text}]).to_string();
        let texts = |all: Vec<Words>| all.into_iter().map(|words| words.text).collect::<Vec<_>>();
        to("POST", "open", "");
        to("GET", "next?viewer=1", "");
        assert_eq!(to("POST", "words?viewer=1", &words("ha")), 204);
        assert_eq!(to("POST", "words?viewer=1", &words("half")), 204);
        assert_eq!((texts(page.words()), texts(page.left(false))), (vec!["half".to_owned()], vec![]));
        // The page is gone without a word, and is there again.
        to("POST", "open", "");
        assert_eq!((page.words().len(), texts(page.left(false))), (0, vec!["half".to_owned()]));
        assert!(page.left(false).is_empty(), "only once");
        assert_eq!(to("POST", "words?viewer=1", &words("late")), 410);
        // This one took it in before it was left.
        to("GET", "next?viewer=2", "");
        to("POST", "words?viewer=2", &words("done"));
        assert_eq!(to("POST", "change?viewer=2&last=1", &change(1)), 204);
        to("POST", "open", "");
        assert!(page.left(false).is_empty());
        assert_eq!(to("POST", "words?viewer=3", "odd"), 400);
        // What is still open comes with a change, so that both are there together.
        let mixed = json!({"turn": 1, "before": "b", "after": "a", "open": [{"where": "a text", "text": "next"}]});
        to("GET", "next?viewer=3", "");
        assert_eq!(to("POST", "change?viewer=3", &mixed.to_string()), 204);
        assert_eq!((texts(page.words()), page.sent().len()), (vec!["next".to_owned()], 1));
        // The file is closed while the page hangs.
        to("POST", "words?viewer=3", &words("way"));
        assert_eq!(texts(page.left(true)), ["way"]);
    }

    #[test]
    fn a_page_is_asked_to_finish_and_heard_until_it_has() {
        let (server, page, woken) = page("one");
        let at = format!("/{}/", page.token);
        let to = |method: &str, path: &str, body: &str| ask(&server, method, &format!("{at}{path}"), "", body).0;
        assert!(!page.is_seen());
        to("POST", "open", "");
        to("GET", "next?viewer=1", "");
        assert!(page.is_seen());
        assert_eq!(to("POST", "busy?viewer=1&now=1", ""), 204);
        assert_eq!((page.is_busy(), woken.load(Ordering::Relaxed)), ((true, false), 1));
        assert_eq!(to("POST", "finished?viewer=1", ""), 204);
        assert_eq!(page.is_busy(), (true, false), "nobody asked it to");
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| to("GET", "finish?viewer=1", ""));
            std::thread::sleep(Duration::from_millis(100));
            assert!(!waits.is_finished());
            page.ask_to_finish(true);
            assert_eq!(waits.join().unwrap(), 200);
        });
        assert_eq!(to("POST", "change?viewer=1", &change(1)), 204, "it is still heard");
        assert_eq!(to("POST", "finished?viewer=1", ""), 204);
        assert!(page.is_busy().1);
        assert_eq!(page.sent().len(), 1);
        page.ask_to_finish(false);
        assert!(!page.is_busy().1, "it goes on when the file is opened again");
        assert_eq!(to("POST", "busy?viewer=2&now=1", ""), 410);
    }

    #[test]
    fn a_page_makes_itself_ready_for_the_keyboard_each_time() {
        let (server, page, _) = page("one");
        let at = format!("/{}/", page.token);
        let to = |method: &str, path: &str| ask(&server, method, &format!("{at}{path}"), "", "");
        assert!(!page.begin(true), "nobody has opened it");
        to("POST", "open");
        assert_eq!(to("GET", "finish?viewer=1"), (200, r#"{"begin":{"fresh":true}}"#.into()));
        assert!(!page.begin(true));
        // The page was loaded again before it was ready.
        to("POST", "open");
        assert_eq!(to("GET", "finish?viewer=2").1, r#"{"begin":{"fresh":true}}"#);
        assert_eq!(to("POST", "begun?viewer=2").0, 204);
        assert!(page.begin(true));
        assert_eq!(to("POST", "begun?viewer=2").0, 400, "nobody asked it to");
        // The user comes back to it.
        assert!(!page.begin(false));
        // Closing comes first.
        page.ask_to_finish(true);
        assert_eq!(to("GET", "finish?viewer=2").1, "{}");
        page.ask_to_finish(false);
        assert_eq!(to("GET", "finish?viewer=2").1, r#"{"begin":{"fresh":false}}"#);
    }

    #[test]
    fn only_the_newest_page_of_an_open_file_is_heard() {
        let (server, page, _) = page("one");
        let at = format!("/{}/", page.token);
        ask(&server, "POST", &format!("{at}open"), "", "");
        ask(&server, "GET", &format!("{at}next?viewer=1"), "", "");
        ask(&server, "POST", &format!("{at}open"), "", "");
        assert_eq!(ask(&server, "POST", &format!("{at}change?viewer=1"), "", &change(1)).0, 410);
        assert_eq!(ask(&server, "GET", &format!("{at}next?viewer=1"), "", "").0, 410);
        assert_eq!(page.sent(), []);
        drop(page);
        assert_eq!(ask(&server, "GET", &format!("{at}next?viewer=2"), "", "").0, 410);
        assert_eq!(ask(&server, "GET", &at, "", "").0, 410);
    }

    /// Says which file it has, and what was asked.
    struct Echo(&'static str, bool);

    impl Answers for Echo {
        fn create(&mut self) -> Result<(), String> {
            self.1 = true;
            Ok(())
        }
        fn answer(&mut self, ask: Value) -> Result<Value, String> {
            if ask == "fail" { Err("no".into()) } else { Ok(json!([self.0, self.1, ask])) }
        }
    }

    #[test]
    fn a_page_asks_about_its_own_file_only() {
        let server = Server::start().unwrap();
        let page = |name, new| {
            server.page(ASSETS, 1, "", Arc::new(|| {}), false).answered_by(Box::new(Echo(name, false)), new)
        };
        let (one, two) = (page("one", true), page("two", false));
        let text = server.page(ASSETS, 1, "a text", Arc::new(|| {}), false);
        for page in [&one, &two, &text] {
            ask(&server, "POST", &format!("/{}/open", page.token), "", "");
        }
        let to = |page: &Page, call: &str, body: &str| {
            ask(&server, "POST", &format!("/{}/{call}?viewer=1", page.token), "", body)
        };
        assert_eq!(to(&one, "ask", "7"), (200, r#"{"ok":["one",true,7]}"#.into()), "made first");
        assert_eq!(to(&two, "ask", "7"), (200, r#"{"ok":["two",false,7]}"#.into()));
        assert_eq!(to(&two, "ask", "\"fail\""), (200, r#"{"error":"no"}"#.into()));
        assert_eq!(to(&text, "ask", "7").0, 404, "a file that is read whole has nobody to ask");
        for odd in ["../", "%2e%2e/"] {
            let across = format!("/{}/{odd}{}/ask?viewer=1", text.token, one.token);
            assert_eq!(ask(&server, "POST", &across, "", "7").0, 404);
        }
        let first = format!("/{}/ask?viewer=1", one.token);
        ask(&server, "POST", &format!("/{}/open", one.token), "", "");
        assert_eq!(ask(&server, "POST", &first, "", "7").0, 410, "another page has the file now");
        for call in ["ask", "tell"] {
            let long = format!("Content-Length: {}\r\n", MOST_WORDS + 1);
            assert_eq!(ask_carelessly(&server, "POST", &format!("/{}/{call}?viewer=1", two.token), &long), 400);
            assert_eq!(to(&two, call, "{").0, 400);
        }
    }

    /// Takes its time.
    struct Slow(Arc<AtomicUsize>);

    impl Answers for Slow {
        fn create(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn answer(&mut self, _: Value) -> Result<Value, String> {
            std::thread::sleep(Duration::from_millis(200));
            Ok(json!(self.0.fetch_add(1, Ordering::Relaxed)))
        }
    }

    #[test]
    fn what_was_asked_in_time_is_done_also_when_the_page_is_loaded_again() {
        let server = Server::start().unwrap();
        let done = Arc::new(AtomicUsize::new(0));
        let page = server.page(ASSETS, 1, "", Arc::new(|| {}), false).answered_by(Box::new(Slow(done.clone())), false);
        let to = |call: &str| ask(&server, "POST", &format!("/{}/{call}", page.token), "", "1").0;
        to("open");
        std::thread::scope(|scope| {
            scope.spawn(|| to("ask?viewer=1"));
            std::thread::sleep(Duration::from_millis(50));
            let second = scope.spawn(|| to("ask?viewer=1"));
            std::thread::sleep(Duration::from_millis(50));
            to("open");
            assert_eq!(second.join().unwrap(), 200);
        });
        assert_eq!((done.load(Ordering::Relaxed), to("ask?viewer=1")), (2, 410));
    }

    #[test]
    fn the_window_is_told_and_keeps_something() {
        let (server, page, woken) = page("one");
        let at = format!("/{}/", page.token);
        assert_eq!(ask(&server, "GET", &format!("{at}kept"), "", ""), (200, "null".into()));
        page.keep(json!({"width": 390}));
        assert_eq!(ask(&server, "GET", &format!("{at}kept"), "", ""), (200, r#"{"width":390}"#.into()));
        assert_eq!(ask(&server, "POST", &format!("{at}tell?viewer=1"), "", "{}").0, 410, "it isn't open yet");
        ask(&server, "POST", &format!("{at}open"), "", "");
        let tell = |what: &str| ask(&server, "POST", &format!("{at}tell?viewer=1"), "", what).0;
        let there = |count: usize| {
            while page.open.desk().told.len() < count {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        std::thread::scope(|scope| {
            for (done, status) in [(true, 204), (false, 200)] {
                let waits = scope.spawn(|| tell(r#"{"say":"hi"}"#));
                there(1);
                std::thread::sleep(Duration::from_millis(50));
                assert!(!waits.is_finished(), "nothing is done yet");
                let told = page.told();
                assert_eq!((told.len(), &told[0].0), (1, &json!({"say": "hi"})));
                told[0].1.send(done).unwrap();
                assert_eq!(waits.join().unwrap(), status);
            }
            assert_eq!(woken.load(Ordering::Relaxed), 2);
            let wait: Vec<_> = (0..MOST_TOLD).map(|_| scope.spawn(|| tell("{}"))).collect();
            there(MOST_TOLD);
            assert_eq!(tell("{}"), 400, "nobody listens");
            drop(page.told());
            wait.into_iter().for_each(|one| assert_eq!(one.join().unwrap(), 410, "nobody did it"));
        });
    }

    #[test]
    fn each_open_file_has_a_server_and_a_closed_one_leaves_its_own() {
        let mut servers = Servers::default();
        let mut page = || servers.page(ASSETS, 1, "", Arc::new(|| {}), true).unwrap();
        let place = |page: &Page| page.address.split('/').nth(2).unwrap().to_owned();
        let (one, two) = (page(), page());
        assert_ne!(place(&one), place(&two));
        let (before, address) = (place(&one), one.address.clone());
        drop(one);
        let three = page();
        assert_eq!(place(&three), before);
        assert_ne!(three.address, address, "the old address leads nowhere");
        assert_ne!(place(&page()), before);
        assert_eq!(servers.all.len(), 3);
        assert!(
            servers.all.iter().all(|server| Arc::ptr_eq(&server.last, &servers.last)),
            "they share what was copied"
        );
    }

    #[test]
    fn nobody_else_gets_in() {
        let (server, page, _) = page("one");
        let at = format!("/{}/", page.token);
        assert_eq!(page.token.len(), 48);
        for (method, path, about) in [
            // A page from elsewhere, and one whose name was made to lead here.
            ("POST", format!("{at}open"), "Origin: https://example.com\r\n".to_owned()),
            ("POST", format!("{at}open"), "Origin: null\r\n".to_owned()),
            ("GET", at.clone(), format!("Host: example.com:{}\r\n", server.at.port())),
            ("GET", at.clone(), format!("Long: {}\r\n", "x".repeat(MOST_HEAD as usize))),
        ] {
            assert_eq!(ask_carelessly(&server, method, &path, &about), 400, "{about:.60}");
        }
        for path in ["/", "/open", "/0000/", "/0000/next?viewer=1"] {
            assert!(matches!(ask(&server, "GET", path, "", "").0, 404 | 410), "{path}");
        }
        assert_eq!(ask(&server, "POST", &format!("{at}open"), &format!("Origin: http://{}\r\n", server.at), "").0, 200);
    }

    /// Only the status: the server may close before it has read everything.
    fn ask_carelessly(server: &Server, method: &str, path: &str, about: &str) -> u16 {
        let mut stream = TcpStream::connect(server.at).unwrap();
        let host = if about.contains("Host:") { String::new() } else { format!("Host: {}\r\n", server.at) };
        let _ = write!(stream, "{method} {path} HTTP/1.1\r\n{host}{about}\r\n");
        let mut status = [0; 12];
        stream.read_exact(&mut status).unwrap();
        std::str::from_utf8(&status[9..]).unwrap().parse().unwrap()
    }

    #[test]
    fn a_page_in_the_window_has_the_clipboard_and_no_other_has() {
        let server = Server::start().unwrap();
        let page = |clipboard| server.page(ASSETS, 1, "", Arc::new(|| {}), clipboard);
        let (inside, second, outside) = (page(true), page(true), page(false));
        let to = |page: &Page, call: &str, body: &str| {
            ask(&server, "POST", &format!("/{}/{call}?viewer=1", page.token), "", body)
        };
        assert_eq!(to(&inside, "paste", "").0, 410, "it isn't open yet");
        for (page, has) in [(&inside, true), (&second, true), (&outside, false)] {
            assert_eq!(to(page, "open", "").1, json!({"viewer": 1, "clipboard": has}).to_string());
        }
        assert_eq!((to(&outside, "copy", r#"{"text": "a"}"#).0, to(&outside, "paste", "").0), (404, 404));
        assert_eq!(to(&inside, "copy", "{").0, 400);
        let cells = Clip { text: "1\n2".into(), html: Some("<b>1</b>".into()), ..Clip::default() };
        assert_eq!(to(&inside, "copy", &json!(cells).to_string()).0, 204);
        let copied = inside.copied().unwrap();
        assert_eq!(Clip { mark: String::new(), ..copied.clone() }, cells);
        assert!(!copied.mark.is_empty() && inside.copied().is_none() && second.copied().is_none());

        // Another page gets what the first one copied as it was, and what somebody else copied as it is.
        let plain = |text: &str| Clip { text: text.into(), ..Clip::default() };
        let back = Clip { mark: copied.mark, ..plain("1\r\n2") };
        for (on_it, gets) in [(back, cells), (plain("1\n2"), plain("1\n2")), (plain("other"), plain("other"))] {
            let answer = std::thread::scope(|scope| {
                let answer = scope.spawn(|| to(&second, "paste", ""));
                while !second.pastes() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(!second.pastes(), "it is asked for once");
                second.pasted(on_it);
                answer.join().unwrap()
            });
            assert_eq!(answer, (200, json!(gets).to_string()));
        }
        second.pasted(plain("nobody asked"));
        assert_eq!(second.open.desk().pastes, None);
    }

    #[test]
    fn what_no_page_shows_any_more_is_forgotten() {
        let (server, page, _) = page("0");
        let at = format!("/{}/", page.token);
        ask(&server, "POST", &format!("{at}open"), "", "");
        let mut after = 0;
        for turn in 1..=50 {
            page.show(turn, &turn.to_string(), false);
            assert_eq!(ask(&server, "GET", &format!("{at}next?viewer=1&after={after}"), "", "").0, 200);
            after = turn;
        }
        assert!(page.open.desk().given.len() <= 3);
        assert!(page.oldest() >= 48);
        // The page is at the latest turn, and what it did to the one before may still come.
        let change = json!({"turn": 49, "before": "49", "after": "49!"}).to_string();
        assert_eq!(ask(&server, "POST", &format!("{at}change?viewer=1"), "", &change).0, 204);
    }
}
