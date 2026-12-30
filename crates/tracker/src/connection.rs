//! The connection to the running tracker. One thread listens to what changes, another one sends what the window changes,
//! one after the other.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;
use types::tracker::{Access, Change, FORMAT, KINDS, Record, Save, Tracker, Update};
use types::{Refusal, Ticket, Waker};

use crate::http::{self, Answer, Broken};

/// How long to wait before listening again.
const AGAIN: Duration = Duration::from_secs(1);
/// How long a change is tried before it is given up. A tracker that stopped is back within seconds.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long to wait between two tries.
const PAUSE: Duration = Duration::from_millis(200);

/// Where the running tracker says how to reach it: `tracker.json` in the data folder.
pub fn access_file() -> Result<PathBuf, String> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let data = set("XDG_DATA_HOME").filter(|folder| folder.is_absolute());
    let data = data.or_else(|| set("HOME").map(|home| home.join(".local/share")));
    Ok(data.ok_or("HOME isn't set, so the app can't find its tasks.")?.join("projectile-committing/tracker.json"))
}

/// The tracker, as the window uses it. It connects again by itself, also to one that was started anew.
pub struct Connection {
    tickets: u64,
    changes: Sender<(Ticket, Change)>,
    news: Receiver<Update>,
    /// What the threads need, until they are started.
    start: Option<(Shared, Receiver<(Ticket, Change)>)>,
}

/// What both threads work with.
#[derive(Clone)]
struct Shared {
    access: PathBuf,
    news: Sender<Update>,
    seen: Arc<Mutex<Seen>>,
}

/// What the window was told, to say that a change is done only after the window has it.
#[derive(Default)]
struct Seen {
    revision: u64,
    ids: HashSet<String>,
    waiting: Vec<(Ticket, Until)>,
    reach: Reach,
}

/// Whether a change can be sent. The window writes only to a tracker that it can also read.
#[derive(Clone)]
enum Reach {
    There(Access),
    Not(Offline),
}

impl Default for Reach {
    fn default() -> Reach {
        Reach::Not(Offline { why: "Tasks aren't loaded yet.".into(), for_now: true })
    }
}

/// Why the window hears nothing.
#[derive(Clone, Debug, PartialEq)]
struct Offline {
    why: String,
    /// It may be over within seconds. Otherwise something has to be done first, and nobody should wait for it.
    for_now: bool,
}

enum Until {
    Revision(u64),
    Gone(String),
}

impl Connection {
    /// `access` is the file from [`access_file`]. Nothing is read before [`Tracker::connect`].
    pub fn new(access: PathBuf) -> Connection {
        let (changes, to_send) = channel();
        let (tell, news) = channel();
        let shared = Shared { access, news: tell, seen: Arc::default() };
        Connection { tickets: 0, changes, news, start: Some((shared, to_send)) }
    }
}

impl Tracker for Connection {
    fn connect(&mut self, waker: Waker) {
        let (shared, to_send) = self.start.take().expect("the window connects once");
        let (listens, wakes) = (shared.clone(), waker.clone());
        thread::spawn(move || listen(&listens, &wakes));
        thread::spawn(move || {
            for (ticket, change) in to_send {
                match make(&shared, change) {
                    Ok(until) => shared.wait(ticket, until),
                    Err(why) => shared.tell(Update::Refused { ticket, why }),
                };
                waker();
            }
        });
    }

    fn send(&mut self, change: Change) -> Ticket {
        self.tickets += 1;
        let ticket = Ticket(self.tickets);
        self.changes.send((ticket, change)).expect("the thread that sends runs as long as the window");
        ticket
    }

    fn poll(&mut self) -> Vec<Update> {
        self.news.try_iter().collect()
    }
}

impl Shared {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().expect("no thread stops while it holds this")
    }

    /// Whether anybody still listens.
    fn tell(&self, update: Update) -> bool {
        self.news.send(update).is_ok()
    }

    /// Says that a change is done, at once or when the window has seen it.
    fn wait(&self, ticket: Ticket, until: Until) -> bool {
        let mut seen = self.seen();
        let done = match &until {
            // The tracker has it, and nobody can say when the window will hear of it.
            _ if matches!(seen.reach, Reach::Not(_)) => true,
            Until::Revision(revision) => *revision <= seen.revision,
            Until::Gone(id) => !seen.ids.contains(id),
        };
        if done {
            return self.tell(Update::Done(ticket));
        }
        seen.waiting.push((ticket, until));
        true
    }

    /// Passes on that `id` was removed, as the tracker at `access` said when it refused a change. The window may not
    /// have heard of it: it was before the list, or the news is still on its way.
    fn gone(&self, access: &Access, id: String, revision: u64) {
        let seen = self.seen();
        // The numbers of another tracker may be from an older file.
        if matches!(&seen.reach, Reach::There(now) if now == access) {
            self.tell(Update::Removed { id, revision });
        }
    }

    /// Nothing comes in any more. What the tracker had confirmed until then is done, whether the window heard of it or not.
    fn lost(&self, offline: Offline, news: bool) -> bool {
        let heard = !news || self.tell(Update::Offline(offline.why.clone()));
        let mut seen = self.seen();
        seen.reach = Reach::Not(offline);
        let waiting = std::mem::take(&mut seen.waiting);
        waiting.into_iter().fold(heard, |heard, (ticket, _)| self.tell(Update::Done(ticket)) && heard)
    }

    /// Passes on what the tracker told up to `revision`, and then says which changes are done with it.
    fn pass_on(&self, revision: u64, update: Update) -> bool {
        let mut seen = self.seen();
        let about = match &update {
            Update::All(records) => {
                seen.ids = records.iter().map(|record| record.id.clone()).collect();
                None
            }
            Update::Record(record) => {
                seen.ids.insert(record.id.clone());
                Some(record.id.clone())
            }
            Update::Removed { id, .. } => {
                seen.ids.remove(id);
                Some(id.clone())
            }
            Update::Offline(_) | Update::Done(_) | Update::Refused { .. } => {
                unreachable!("the tracker doesn't tell this")
            }
        };
        seen.revision = revision;
        let mut heard = self.tell(update);
        let Seen { ids, waiting, .. } = &mut *seen;
        waiting.retain(|(ticket, until)| {
            let waits = match until {
                Until::Revision(wanted) => *wanted > revision,
                // One that was made again since is heard of too, and only as it is now.
                Until::Gone(id) => ids.contains(id) && about.as_ref() != Some(id),
            };
            if !waits {
                heard &= self.tell(Update::Done(*ticket));
            }
            waits
        });
        heard
    }
}

// Listening

fn listen(shared: &Shared, waker: &Waker) {
    let mut said = None;
    loop {
        let Err(offline) = hear(shared, waker, &mut said) else { return };
        let news = said.as_ref() != Some(&offline);
        if !shared.lost(offline.clone(), news) {
            return;
        }
        said = Some(offline);
        waker();
        thread::sleep(AGAIN);
    }
}

/// Something that ends by itself, as when the tracker is started again.
fn for_now(why: String) -> Offline {
    Offline { why, for_now: true }
}

/// Something that somebody has to change first.
fn lasting(why: String) -> Offline {
    Offline { why, for_now: false }
}

/// Lists everything, and then passes on each change. It ends well only when the window is gone.
fn hear(shared: &Shared, waker: &Waker, said: &mut Option<Offline>) -> Result<(), Offline> {
    let access = read(&shared.access)?;
    let token = &access.tokens.window;
    let open = || http::open(&access).map_err(|e| for_now(e.to_string()));

    let (line, health) = open()?;
    let health: Health = serde_json::from_str(&health).map_err(|e| lasting(unreadable(&e)))?;
    if health.format != FORMAT {
        return Err(lasting(format!(
            "The part of the app that keeps tasks is of another version than this window (format {}, and here {FORMAT}). Close the app and open it again.",
            health.format
        )));
    }
    let list: List = answer(line.call(token, "GET", "/v1/records", "").map_err(|e| for_now(e.to_string()))?)?;
    let mut records = Vec::new();
    for record in list.records {
        records.extend(known(record)?);
    }
    // Before the list is passed on, because the window may send a change as soon as it has the list.
    shared.seen().reach = Reach::There(access.clone());
    if !shared.pass_on(list.revision, Update::All(records)) {
        return Ok(());
    }
    *said = None;
    waker();

    let changes = open()?.0.call(token, "GET", &format!("/v1/changes?after={}", list.revision), "");
    let changes = changes.map_err(|e| for_now(e.to_string()))?;
    if changes.status != 200 {
        return Err(for_now(refused(changes).message));
    }
    for line in changes.lines() {
        let line = line.map_err(|e| for_now(Broken::Midway(e).to_string()))?;
        // The number is in the data too, and each change is one line.
        let Some(data) = line.strip_prefix("data: ") else { continue };
        let changed: Changed = serde_json::from_str(data).map_err(|e| lasting(unreadable(&e)))?;
        let update = match changed.record {
            None => Update::Removed { id: changed.id, revision: changed.revision },
            Some(record) => match known(record)? {
                Some(record) => Update::Record(Box::new(record)),
                // Nobody waits for one of these, because the window can't make it.
                None => continue,
            },
        };
        if !shared.pass_on(changed.revision, update) {
            return Ok(());
        }
        waker();
    }
    Err(for_now("The part of the app that keeps tasks stopped.".into()))
}

#[derive(Deserialize)]
struct Health {
    format: u32,
}

/// Like [`types::tracker::List`] and [`types::tracker::Changed`], but one record at a time can be left out.
#[derive(Deserialize)]
struct List {
    revision: u64,
    records: Vec<Value>,
}

#[derive(Deserialize)]
struct Changed {
    revision: u64,
    id: String,
    record: Option<Value>,
}

/// A record of a kind that this window knows. A newer tracker can have others, and those are left out: nothing here could
/// show them. A known kind that can't be read is an error, because then something would be missing without a word.
fn known(record: Value) -> Result<Option<Record>, Offline> {
    let kind = record["kind"].as_str().unwrap_or_default();
    if !kind.is_empty() && !KINDS.contains(&kind) {
        return Ok(None);
    }
    let id = record["id"].as_str().unwrap_or_default().to_owned();
    let read = serde_json::from_value(record);
    read.map(Some)
        .map_err(|e| lasting(format!("One of the saved tasks or notes can't be read by this window, {id}: {e}.")))
}

fn read(access: &Path) -> Result<Access, Offline> {
    let text = match std::fs::read_to_string(access) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(lasting("The part of the app that keeps tasks isn't running.".into()));
        }
        Err(e) => return Err(lasting(format!("{} can't be read: {e}.", access.display()))),
    };
    serde_json::from_str(&text).map_err(|e| lasting(format!("{} can't be read: {e}.", access.display())))
}

fn answer<T: for<'a> Deserialize<'a>>(answer: Answer) -> Result<T, Offline> {
    if answer.status != 200 {
        return Err(for_now(refused(answer).message));
    }
    let text = answer.text().map_err(|e| for_now(Broken::Midway(e).to_string()))?;
    serde_json::from_str(&text).map_err(|e| lasting(unreadable(&e)))
}

fn unreadable(e: &serde_json::Error) -> String {
    format!("The saved tasks can't be read by this window: {e}.")
}

/// What the tracker says about a call that it didn't carry out.
struct Refused {
    status: u16,
    /// The name of the problem, for a program.
    error: String,
    message: String,
    /// The number of the removal, when the record is gone.
    removed: Option<u64>,
}

fn refused(answer: Answer) -> Refused {
    let status = answer.status;
    let problem = answer.text().ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or_default();
    let message = match problem["message"].as_str() {
        Some(message) => message.to_owned(),
        None => format!("The part of the app that keeps tasks refused it (status {status})."),
    };
    let error = problem["error"].as_str().unwrap_or_default().to_owned();
    Refused { status, error, message, removed: problem["removed"].as_u64() }
}

// Changing

/// Makes one change. Sending it again is safe: the tracker knows a change that it has made already.
fn make(shared: &Shared, change: Change) -> Result<Until, Refusal> {
    let (id, method, from, body) = match change {
        Change::Save { id, content, revision } => {
            let body = serde_json::to_string(&Save { revision, content }).expect("a record can be written");
            (id, "PUT", String::new(), body)
        }
        Change::Remove { id, revision } => (id, "DELETE", format!("?revision={revision}"), String::new()),
    };
    if !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
        return Err(Refusal::Failed(format!("\"{id}\" is no id of a record.")));
    }
    // Whether the tracker may have made it.
    let mut unsure = false;
    let start = Instant::now();
    loop {
        let reach = shared.seen().reach.clone();
        let (why, give_up) = match reach {
            Reach::Not(offline) => (offline.why, !offline.for_now),
            Reach::There(access) => {
                let path = format!("/v1/records/{id}{from}");
                let answered =
                    http::open(&access).and_then(|(line, _)| line.call(&access.tokens.window, method, &path, &body));
                let answered = answered.and_then(|answer| match answer.status {
                    200 => Ok(Ok(answer.text().map_err(Broken::Midway)?)),
                    204 => Ok(Ok(String::new())),
                    _ => Ok(Err(answer)),
                });
                match answered {
                    Ok(Ok(_)) if method == "DELETE" => return Ok(Until::Gone(id)),
                    Ok(Ok(text)) => {
                        let saved: Result<Saved, _> = serde_json::from_str(&text);
                        let saved = saved.map_err(|e| Refusal::Unsure(unreadable(&e)))?;
                        return Ok(Until::Revision(saved.revision));
                    }
                    Ok(Err(answer)) => {
                        let refused = refused(answer);
                        if refused.error != "unsure" {
                            if let Some(revision) = refused.removed {
                                shared.gone(&access, id, revision);
                            }
                            let kind = if refused.status == 409 { Refusal::Changed } else { Refusal::Failed };
                            return Err(kind(refused.message));
                        }
                        unsure = true;
                        (refused.message, false)
                    }
                    Err(e) => {
                        unsure |= matches!(e, Broken::Midway(_));
                        (e.to_string(), false)
                    }
                }
            }
        };
        if give_up || start.elapsed() > PATIENCE {
            return Err(if unsure { Refusal::Unsure(why) } else { Refusal::Failed(why) });
        }
        thread::sleep(PAUSE);
    }
}

#[derive(Deserialize)]
struct Saved {
    revision: u64,
}

#[cfg(test)]
mod tests;
