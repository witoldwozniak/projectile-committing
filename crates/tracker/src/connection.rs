//! The connection to the running tracker. One thread listens to what changes, another one sends what the window changes,
//! one after the other.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use types::tracker::{Access, Change, FORMAT, KINDS, Record, Save, Tracker, Update};
use types::{Refusal, Ticket, Waker};

use crate::http::{self, Answer, Broken};

/// How long to wait before the next try.
const AGAIN: Duration = Duration::from_secs(1);
/// How often a change is sent before it is given up. A tracker that stopped is back within seconds.
const TRIES: u32 = 5;

/// Where the running tracker says how to reach it: `tracker.json` in the data folder.
pub fn access_file() -> Result<PathBuf, String> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let data = set("XDG_DATA_HOME").filter(|folder| folder.is_absolute());
    let data = data.or_else(|| set("HOME").map(|home| home.join(".local/share")));
    Ok(data.ok_or("HOME isn't set, so the work tracker can't be found.")?.join("projectile-committing/tracker.json"))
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
                match make(&shared.access, change) {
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
            Until::Revision(revision) => *revision <= seen.revision,
            Until::Gone(id) => !seen.ids.contains(id),
        };
        if done {
            return self.tell(Update::Done(ticket));
        }
        seen.waiting.push((ticket, until));
        true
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
            Update::Removed(id) => {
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

/// Why the window hears nothing. The first try after a break has nothing to say yet.
type Offline = String;

fn listen(shared: &Shared, waker: &Waker) {
    let mut said = None;
    loop {
        let why = match hear(shared, waker, &mut said) {
            Ok(()) => return,
            Err(why) => why,
        };
        if said.as_ref() != Some(&why) {
            if !shared.tell(Update::Offline(why.clone())) {
                return;
            }
            said = Some(why);
            waker();
        }
        thread::sleep(AGAIN);
    }
}

/// Lists everything, and then passes on each change. It ends well only when the window is gone.
fn hear(shared: &Shared, waker: &Waker, said: &mut Option<Offline>) -> Result<(), Offline> {
    let access = read(&shared.access)?;
    let get = |path: &str| http::call(&access.url, &access.tokens.window, "GET", path, "").map_err(|e| broken(&e));

    let health: Health = answer(get("/v1/health")?)?;
    if health.format != FORMAT {
        return Err(format!(
            "The work tracker speaks version {} of the format and this window version {FORMAT}. Update the older one.",
            health.format
        ));
    }
    let list: List = answer(get("/v1/records")?)?;
    let mut records = Vec::new();
    for record in list.records {
        records.extend(known(record)?);
    }
    if !shared.pass_on(list.revision, Update::All(records)) {
        return Ok(());
    }
    *said = None;
    waker();

    let changes = get(&format!("/v1/changes?after={}", list.revision))?;
    if changes.status != 200 {
        return Err(refused(changes));
    }
    for line in changes.lines() {
        let line = line.map_err(|e| broken(&Broken::Midway(e)))?;
        // The number is in the data too, and each change is one line.
        let Some(data) = line.strip_prefix("data: ") else { continue };
        let changed: Changed = serde_json::from_str(data).map_err(|e| unreadable(&e))?;
        let update = match changed.record {
            None => Update::Removed(changed.id),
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
    Err("The work tracker stopped.".into())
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
    read.map(Some).map_err(|e| format!("The work tracker has a record that this window can't read, {id}: {e}."))
}

fn read(access: &Path) -> Result<Access, Offline> {
    let text = match std::fs::read_to_string(access) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("The work tracker isn't running.".into()),
        Err(e) => return Err(format!("{} can't be read: {e}.", access.display())),
    };
    serde_json::from_str(&text).map_err(|e| format!("{} can't be read: {e}.", access.display()))
}

fn answer<T: for<'a> Deserialize<'a>>(answer: Answer) -> Result<T, Offline> {
    if answer.status != 200 {
        return Err(refused(answer));
    }
    let text = answer.text().map_err(|e| broken(&Broken::Midway(e)))?;
    serde_json::from_str(&text).map_err(|e| unreadable(&e))
}

fn unreadable(e: &serde_json::Error) -> Offline {
    format!("The work tracker answered something that this window can't read: {e}.")
}

fn broken(e: &Broken) -> Offline {
    match e {
        Broken::Nobody(e) => format!("The work tracker can't be reached: {e}."),
        Broken::Midway(e) => format!("The connection to the work tracker broke: {e}."),
    }
}

/// What the tracker says about a call that it didn't carry out.
fn refused(answer: Answer) -> String {
    let status = answer.status;
    let message = answer.text().ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
    match message.as_ref().and_then(|problem| problem["message"].as_str()) {
        Some(message) => message.to_owned(),
        None => format!("The work tracker refused it with status {status}."),
    }
}

// Changing

/// Makes one change. Sending it again is safe: the tracker knows a change that it has made already.
fn make(access: &Path, change: Change) -> Result<Until, Refusal> {
    let (id, method, body) = match change {
        Change::Save { id, content, revision } => {
            let body = serde_json::to_string(&Save { revision, content }).expect("a record can be written");
            (id, "PUT", body)
        }
        Change::Remove { id } => (id, "DELETE", String::new()),
    };
    if !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
        return Err(Refusal::Failed(format!("\"{id}\" is no id of a record.")));
    }
    let mut sent = false;
    let mut why = String::new();
    for tried in 0..TRIES {
        if tried > 0 {
            thread::sleep(AGAIN);
        }
        // Read each time: a tracker that was started again is somewhere else.
        let access = match read(access) {
            Ok(access) => access,
            // Nobody starts it again either.
            Err(why) if !sent => return Err(Refusal::Failed(format!("{why} Nothing was saved."))),
            Err(now) => {
                why = now;
                continue;
            }
        };
        let answered = http::call(&access.url, &access.tokens.window, method, &format!("/v1/records/{id}"), &body);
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
                let changed = answer.status == 409;
                let why = refused(answer);
                return Err(if changed { Refusal::Changed(why) } else { Refusal::Failed(why) });
            }
            Err(e) => {
                sent |= matches!(e, Broken::Midway(_));
                why = broken(&e);
            }
        }
    }
    Err(if sent { Refusal::Unsure(why) } else { Refusal::Failed(format!("{why} Nothing was saved.")) })
}

#[derive(Deserialize)]
struct Saved {
    revision: u64,
}

#[cfg(test)]
mod tests;
