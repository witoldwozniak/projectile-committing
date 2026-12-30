//! What stays when the window crashes or is killed: copies of all that was typed on the display and that no file has, and of
//! what is written in fields (`fields.rs`). When the window closes as it should, `App::quit` keeps what is on the display in
//! `window.json`, and its copies go. Those of the fields are the only ones, so they stay for the next window.
//!
//! Each window has a folder of its own for them beside `window.json`, with one file for each thing. So only what changed is
//! written, and a thread of its own does that. The window holds a lock on the folder for as long as it lives, whatever ends
//! it. A folder that nobody holds is of a window that is gone, and the next one takes over what is in it. It deletes that
//! only once it has written copies of its own.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use host::{Field, Host as _};
use rune::{Tx, Waker};
use serde_json::{Value, json};

use crate::app::App;
use crate::{fields, kept};

/// Seconds between two looks at what changed. A look compares texts and copies nothing.
const EVERY: f64 = 0.7;
/// One that took long to write rests this many times as long, so that a large file isn't written all the time.
const RESTS: u32 = 10;
/// But no longer than this, because what was typed meanwhile is in no copy. The disk may only have been busy.
const LONGEST_REST: Duration = Duration::from_secs(5);
/// How long to wait when nothing could be written: the disk may be full.
const AGAIN: Duration = Duration::from_secs(10);

/// In the window's folder: the folders of all windows.
const FOLDER: &str = "unsaved";
/// How the names of the copies of fields begin.
const FIELDS: &str = "fields";
/// In the folder of a window. The window holds it.
const LOCK: &str = ".lock";

type Make = Box<dyn FnOnce() -> Value + Send>;

enum Message {
    /// `None`: it is saved, so the copy goes.
    Copy(String, Option<Make>),
    /// What earlier windows left, in these folders and in `window.json`, is in this window now. Its copies came before this.
    TookOver(Vec<Dead>),
    /// The window closes. Whether all copies are still needed, or only those of the fields.
    End(bool),
}

enum Said {
    /// They can't be written, and why.
    Failed(String),
    /// After that, they can be written again.
    Works,
    /// All that was taken over has copies here.
    Written,
}

/// The copies of this window.
#[derive(Default)]
pub struct Copies {
    /// When to look the next time.
    next: f64,
    took_over: bool,
    /// What it took over from, until that is handed on.
    dead: Vec<Dead>,
    /// The fields as they were handed on last.
    fields: BTreeMap<String, Field>,
    writer: Option<Writer>,
    /// Why no copies can be written.
    failed: Option<String>,
}

#[cfg(test)]
impl Copies {
    /// What the system does when the process ends. Here the thread would live on for a moment, and so would the lock: a
    /// program that another test starts just now has it too, until it runs.
    pub fn ends_with_the_process(&mut self) {
        let Some(Writer { to, thread, .. }) = self.writer.take() else { return };
        drop(to);
        let Some(folder) = thread.join().unwrap() else { return };
        let start = Instant::now();
        loop {
            let lock = File::create(folder.join(LOCK)).unwrap();
            if lock.try_lock().is_ok() {
                // By itself, because such a program has this one too.
                return lock.unlock().unwrap();
            }
            assert!(start.elapsed() < Duration::from_secs(30), "somebody holds {}", folder.display());
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

struct Writer {
    to: Sender<Message>,
    said: Receiver<Said>,
    /// Gives the window's folder, which nobody holds then.
    thread: JoinHandle<Option<PathBuf>>,
}

/// The folder of a window that isn't there any more. This one holds it now.
struct Dead {
    folder: PathBuf,
    /// Those that were read.
    files: Vec<PathBuf>,
    _lock: File,
}

/// Takes over what windows that crashed left. Does it once, so call it as soon as there is a connection to save it with, and
/// before what is in `window.json` is taken in: that can be older.
pub fn take_over(s: &mut App) {
    if std::mem::replace(&mut s.crash.took_over, true) {
        return;
    }
    let (found, problem) = dead(s.kept.folder());
    let mut problems: Vec<String> = problem.into_iter().collect();
    for (mut dead, copies) in found {
        for (file, copy) in copies {
            let taken = copy.and_then(|(name, what)| match name.split_once(' ') {
                Some(("display", _)) => display::copies::take_over(s, what),
                Some(("editors", _)) => editors::copies::take_over(s, what),
                Some((FIELDS, name)) => fields::take_over(s, name, what),
                _ => Err(format!("nobody knows \"{name}\"")),
            });
            match taken {
                Ok(()) => dead.files.push(file),
                Err(why) => problems.push(format!("{} can't be read, and stays there: {why}.", file.display())),
            }
        }
        s.crash.dead.push(dead);
    }
    if !problems.is_empty() {
        tell(s, format!("Something that you typed the last time may be missing. {}", problems.join(" ")));
    }
}

/// All that earlier windows left is taken in, also from `window.json`. It goes as soon as this window has copies of it.
pub fn took_over(s: &mut App) {
    let dead = std::mem::take(&mut s.crash.dead);
    if !dead.is_empty() || waits(s) {
        look(s, false);
        send(s, Message::TookOver(dead));
    }
}

fn waits(s: &App) -> bool {
    let display = display::copies::waits(s) || editors::copies::waits(&s.display.editors.state);
    display || fields::written(s, false) != s.crash.fields
}

/// Has copies written of what changed. Returns whether something is to be said, or no more.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let before = s.crash.failed.clone();
    let said: Vec<Said> = s.crash.writer.iter().flat_map(|writer| writer.said.try_iter()).collect();
    for said in said {
        match said {
            Said::Failed(why) => s.crash.failed = Some(why),
            Said::Works => s.crash.failed = None,
            Said::Written => {
                display::copied(s);
                editors::copies::written(s);
            }
        }
    }
    // Asked once, because it goes on.
    let now = s.clock();
    if now < s.crash.next {
        left(s).into_iter().for_each(|left| tx.wake_after(Duration::from_secs_f64(left)));
    } else {
        s.crash.next = now + EVERY;
        look(s, false);
    }
    s.crash.failed != before
}

/// In how many seconds the window looks again, also when nothing else happens. `None`: there is nothing to copy.
pub fn left(s: &App) -> Option<f64> {
    waits(s).then(|| (s.crash.next - s.clock()).max(0.0))
}

/// Hands on what changed since the last look. `closes`: it is the last one.
fn look(s: &mut App, closes: bool) {
    look_at_fields(s, closes);
    let shown = display::copies::changed(s).into_iter().map(|(name, make)| (format!("display {name}"), make));
    let edited = editors::copies::changed(&mut s.display.editors.state);
    let edited = edited.into_iter().map(|(name, make)| (format!("editors {name}"), make));
    let changed: Vec<_> = shown.chain(edited).collect();
    changed.into_iter().for_each(|(name, make)| send(s, Message::Copy(name, make)));
}

fn look_at_fields(s: &mut App, closes: bool) {
    let written = fields::written(s, closes);
    let before = std::mem::replace(&mut s.crash.fields, written.clone());
    let gone = before.keys().filter(|name| !written.contains_key(*name)).map(|name| (name.clone(), None));
    let gone: Vec<(String, Option<Make>)> = gone.collect();
    let new = written.into_iter().filter(|(name, field)| before.get(name) != Some(field));
    let new = new.map(|(name, field)| (name, Some(Box::new(move || json!(field)) as Make)));
    let changed: Vec<_> = new.chain(gone).collect();
    changed.into_iter().for_each(|(name, make)| send(s, Message::Copy(format!("{FIELDS} {name}"), make)));
}

/// The window closes. `kept`: what is on the display is in `window.json`.
pub fn end(s: &mut App, kept: bool) {
    if kept {
        look_at_fields(s, true)
    } else {
        look(s, true)
    }
    let Some(Writer { to, said, thread }) = s.crash.writer.take() else { return };
    // When the thread is gone, it wrote what it could.
    to.send(Message::End(!kept)).ok();
    thread.join().ok();
    // One that failed before may have worked after all.
    let last = said.try_iter().filter(|said| !matches!(said, Said::Written)).last();
    if let Some(Said::Failed(why)) = last {
        crate::app::last_words(&format!("What you typed and wasn't sent or saved may be lost. {why}"));
    }
}

fn send(s: &mut App, message: Message) {
    let writer = match s.crash.writer.take() {
        Some(writer) => writer,
        None => match start(s.kept.folder(), s.waker.clone()) {
            Ok(writer) => writer,
            Err(why) => return s.crash.failed = Some(why),
        },
    };
    match writer.to.send(message) {
        Ok(()) => s.crash.writer = Some(writer),
        // The next copy starts another one.
        Err(_) => s.crash.failed = Some("What writes the copies broke.".to_owned()),
    }
}

/// Why there are no copies of what is written in fields, for as long as that is so. Nobody else has that.
pub fn unkept(s: &App) -> Option<&str> {
    s.crash.failed.as_deref().filter(|_| !s.crash.fields.is_empty())
}

/// What to say for as long as nothing can be written. Other messages come and go meanwhile.
pub fn trouble(s: &App) -> Option<String> {
    let why = s.crash.failed.as_ref()?;
    Some(format!("What you type isn't kept for the next time now, so send or save it before you close the app. {why}"))
}

/// Beside what is said already.
fn tell(s: &mut App, words: String) {
    let before = s.problem.take().filter(|before| !before.contains(&words));
    s.say(before.map_or(words.clone(), |before| format!("{before} {words}")));
}

fn start(folder: &Path, waker: Option<Waker>) -> Result<Writer, String> {
    let ((to, messages), (say, said)) = (channel(), channel());
    let mut writes = Writes::new(
        folder.to_owned(),
        Box::new(move |what| {
            // The window may be gone.
            say.send(what).ok();
            waker.iter().for_each(|waker| waker());
        }),
    );
    let thread = std::thread::Builder::new().name("copies".to_owned()).spawn(move || {
        writes.run(&messages);
        writes.own.take().map(|(folder, _)| folder)
    });
    Ok(Writer { to, said, thread: thread.map_err(|why| format!("No thread started for it: {why}."))? })
}

/// What the thread has.
struct Writes {
    /// The window's folder, where [`FOLDER`] is.
    folder: PathBuf,
    /// This window's own, once there was something to write, with the lock.
    own: Option<(PathBuf, File)>,
    /// What isn't written yet, by name. `None`: it goes.
    pending: BTreeMap<String, Option<Value>>,
    /// The names of the copies that are there.
    there: BTreeSet<String>,
    /// The long texts that each copy has in files of their own.
    long: HashMap<String, BTreeSet<String>>,
    /// Those that rest, and until when.
    rests: HashMap<String, Instant>,
    /// Nothing could be written, and when to try again.
    failed: Option<(String, Instant)>,
    /// Where earlier windows left something, until this one has copies of it. `None`: nothing waits for that.
    dead: Option<Vec<Dead>>,
    say: Box<dyn Fn(Said) + Send>,
}

impl Writes {
    fn new(folder: PathBuf, say: Box<dyn Fn(Said) + Send>) -> Writes {
        Writes {
            folder,
            own: None,
            pending: BTreeMap::new(),
            there: BTreeSet::new(),
            long: HashMap::new(),
            rests: HashMap::new(),
            failed: None,
            dead: None,
            say,
        }
    }

    fn run(&mut self, messages: &Receiver<Message>) {
        loop {
            let message = match self.due() {
                Some(due) => match messages.recv_timeout(due.saturating_duration_since(Instant::now())) {
                    Ok(message) => Some(message),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match messages.recv() {
                    Ok(message) => Some(message),
                    Err(_) => return,
                },
            };
            // Of several copies of the same, only the last one is written.
            for message in message.into_iter().chain(messages.try_iter().collect::<Vec<_>>()) {
                match message {
                    Message::Copy(name, make) => _ = self.pending.insert(name, make.map(|make| make())),
                    Message::TookOver(dead) => self.dead.get_or_insert_default().extend(dead),
                    Message::End(needed) => return self.end(needed),
                }
            }
            self.write(Instant::now());
        }
    }

    /// The names of what waits to be written, or else of what goes. What somebody typed can move from one copy to another,
    /// such as from an open cell into its file. So nothing goes before all is written: it would be in neither.
    fn next(&self) -> Vec<&String> {
        let writes: Vec<_> = self.pending.iter().filter(|(_, what)| what.is_some()).map(|(name, _)| name).collect();
        if writes.is_empty() { self.pending.keys().collect() } else { writes }
    }

    /// Until when `name` waits, if it does. What goes takes no time, so it needs no rest.
    fn rest(&self, name: &str) -> Option<Instant> {
        self.rests.get(name).copied().filter(|_| self.pending.get(name).is_some_and(Option::is_some))
    }

    /// When there is something to do without another message.
    fn due(&self) -> Option<Instant> {
        let rests = |name: &String| self.rest(name).unwrap_or_else(Instant::now);
        let first = self.next().into_iter().map(rests).min()?;
        Some(self.failed.as_ref().map_or(first, |(_, again)| first.max(*again)))
    }

    fn write(&mut self, now: Instant) {
        if self.failed.as_ref().is_some_and(|(_, again)| now < *again) {
            return;
        }
        self.rests.retain(|_, until| now < *until);
        let awake = |name: &&String| self.rest(name).is_none_or(|until| now >= until);
        let names: Vec<String> = self.next().into_iter().filter(awake).cloned().collect();
        for name in names {
            let what = self.pending.remove(&name).expect("it is there");
            let start = Instant::now();
            if let Err(why) = self.put(&name, what.as_ref()) {
                self.pending.insert(name, what);
                if self.failed.as_ref().is_none_or(|(before, _)| *before != why) {
                    (self.say)(Said::Failed(why.clone()));
                }
                self.failed = Some((why, Instant::now() + AGAIN));
                return;
            }
            if self.failed.take().is_some() {
                (self.say)(Said::Works);
            }
            if what.is_some() {
                self.rests.insert(name, Instant::now() + rest_after(start.elapsed()));
            }
        }
        if self.pending.is_empty()
            && let Some(dead) = self.dead.take()
        {
            for dead in dead {
                if let Err(why) = dead.delete() {
                    (self.say)(Said::Failed(why));
                }
            }
            (self.say)(Said::Written);
        }
    }

    fn put(&mut self, name: &str, what: Option<&Value>) -> Result<(), String> {
        let file = format!("{}.json", &rune_core::blake3::hash(name.as_bytes()).to_hex()[..32]);
        let Some(what) = what else {
            // Nothing was written yet.
            let Some((folder, _)) = &self.own else { return Ok(()) };
            remove(&folder.join(file))?;
            self.there.remove(name);
            self.long.remove(name);
            return self.tidy();
        };
        if self.own.is_none() {
            self.own = Some(own(&self.folder)?);
        }
        let (folder, _) = self.own.as_ref().expect("just made");
        let aside = kept::aside(what);
        for (long, text) in &aside.files {
            // A name is made of the text, so one that is there has the same.
            if !self.long.values().any(|all| all.contains(long)) {
                kept::write_text(folder, long, text)?;
            }
        }
        let text = json!({"name": name, "what": aside.rest}).to_string();
        kept::write_text(folder, &file, &text)?;
        self.there.insert(name.to_owned());
        self.long.insert(name.to_owned(), aside.files.into_keys().collect());
        self.tidy()
    }

    /// Deletes the long texts that no copy has any more.
    fn tidy(&self) -> Result<(), String> {
        let Some((folder, _)) = &self.own else { return Ok(()) };
        for file in list(folder)? {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if name.starts_with("text-") && !self.long.values().any(|all| all.contains(&name)) {
                remove(&file)?;
            }
        }
        Ok(())
    }

    fn end(&mut self, needed: bool) {
        if !needed {
            let is_field = |name: &str| name.split_once(' ').is_some_and(|(part, _)| part == FIELDS);
            self.pending.retain(|name, _| is_field(name));
            let others = self.there.iter().filter(|name| !is_field(name)).map(|name| (name.clone(), None));
            self.pending.extend(others);
        }
        // Whatever rests or failed gets its last chance.
        self.rests.clear();
        self.failed = None;
        self.write(Instant::now());
        // Then what goes.
        self.write(Instant::now());
        // What couldn't be written is only where it was taken over from, if it is anywhere.
        if !self.there.is_empty() || !self.pending.is_empty() {
            return;
        }
        let own = self.own.as_ref().map(|(folder, _)| folder);
        let removed = own.map_or(Ok(()), |own| {
            fs::remove_dir_all(own).map_err(|why| format!("{} can't be removed: {why}.", own.display()))
        });
        // What was taken over is in `window.json` too.
        let dead = self.dead.take().into_iter().flatten().map(|dead| dead.delete());
        for why in dead.chain([removed]).filter_map(Result::err) {
            crate::app::last_words(&why);
        }
    }
}

impl Dead {
    /// Deletes what was read, and the folder when nothing else is left in it.
    fn delete(&self) -> Result<(), String> {
        self.files.iter().try_for_each(|file| remove(file))?;
        let is_copy = |file: &PathBuf| file.extension().is_some_and(|end| end == "json");
        if list(&self.folder)?.iter().any(is_copy) {
            return Ok(());
        }
        fs::remove_dir_all(&self.folder).map_err(|why| format!("{} can't be removed: {why}.", self.folder.display()))
    }
}

/// How long a copy rests that took so long to write.
fn rest_after(took: Duration) -> Duration {
    (took * RESTS).min(LONGEST_REST)
}

/// Makes a folder for this window. No other window looks for folders meanwhile.
fn own(folder: &Path) -> Result<(PathBuf, File), String> {
    let all = folder.join(FOLDER);
    let make = || {
        let _others = kept::lock(folder)?;
        let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let own = all.join(format!("{}-{}", started.as_nanos(), std::process::id()));
        fs::create_dir_all(&own)?;
        let lock = File::create(own.join(LOCK))?;
        lock.lock()?;
        Ok((own, lock))
    };
    make().map_err(|why: std::io::Error| format!("{} can't be written: {why}", all.display()))
}

/// A copy by its file, with its name.
type Found = (PathBuf, Result<(String, Value), String>);

/// The folders of windows that aren't there any more, with what is in them, and why others can't be looked at.
fn dead(folder: &Path) -> (Vec<(Dead, Vec<Found>)>, Option<String>) {
    let all = folder.join(FOLDER);
    if !all.exists() {
        return (Vec::new(), None);
    }
    let _others = match kept::lock(folder) {
        Ok(lock) => lock,
        Err(why) => return (Vec::new(), Some(format!("{} can't be read: {why}.", all.display()))),
    };
    let mut folders = match list(&all) {
        Ok(folders) => folders,
        Err(why) => return (Vec::new(), Some(why)),
    };
    // The names begin with when the window was opened. What is newer comes first.
    folders.sort();
    let (mut found, mut problems) = (Vec::new(), Vec::new());
    for folder in folders.into_iter().rev() {
        let lock = match File::create(folder.join(LOCK)) {
            Ok(lock) => lock,
            Err(why) => {
                problems.push(format!("{} can't be read: {why}.", folder.display()));
                continue;
            }
        };
        match lock.try_lock() {
            Ok(()) => {}
            // That window is open.
            Err(TryLockError::WouldBlock) => continue,
            Err(TryLockError::Error(why)) => {
                problems.push(format!("Nobody can tell whose {} is: {why}.", folder.display()));
                continue;
            }
        }
        match list(&folder) {
            Ok(files) => {
                let copies = files.into_iter().filter(|file| file.extension().is_some_and(|end| end == "json"));
                let copies = copies.map(|file| (file.clone(), copy(&folder, &file))).collect();
                found.push((Dead { folder, files: Vec::new(), _lock: lock }, copies));
            }
            Err(why) => problems.push(why),
        }
    }
    (found, (!problems.is_empty()).then(|| problems.join(" ")))
}

fn copy(folder: &Path, file: &Path) -> Result<(String, Value), String> {
    let text = fs::read_to_string(file).map_err(|why| why.to_string())?;
    let mut copy: Value = serde_json::from_str(&text).map_err(|why| why.to_string())?;
    kept::with_long(folder, &mut copy)?;
    let name = copy["name"].as_str().ok_or("it has no name")?.to_owned();
    Ok((name, copy["what"].take()))
}

fn list(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let read = fs::read_dir(folder).and_then(|all| all.map(|one| Ok(one?.path())).collect());
    read.map_err(|why: std::io::Error| format!("{} can't be read: {why}.", folder.display()))
}

fn remove(file: &Path) -> Result<(), String> {
    match fs::remove_file(file) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{} can't be removed: {why}.", file.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// What the thread does, without the thread, and what it said.
    fn writes() -> (Writes, Arc<Mutex<Vec<String>>>) {
        let said = Arc::new(Mutex::new(Vec::new()));
        let hears = said.clone();
        let say = move |what| {
            hears.lock().unwrap().push(match what {
                Said::Failed(why) => why,
                Said::Works => "works".to_owned(),
                Said::Written => "written".to_owned(),
            });
        };
        (Writes::new(kept::tests::nowhere(), Box::new(say)), said)
    }

    fn put(writes: &mut Writes, name: &str, what: Option<Value>) {
        writes.pending.insert(name.to_owned(), what);
    }

    fn files(writes: &Writes, begins: &str) -> Vec<(PathBuf, std::time::SystemTime)> {
        let named = |file: &PathBuf| file.file_name().unwrap().to_string_lossy().starts_with(begins);
        let all = list(&writes.own.as_ref().unwrap().0).unwrap().into_iter().filter(named);
        all.map(|file| (file.clone(), fs::metadata(&file).unwrap().modified().unwrap())).collect()
    }

    #[test]
    fn of_a_long_text_only_what_changed_is_written() {
        let (mut writes, _) = writes();
        let base = "base ".repeat(400_000);
        let copy = |text: &str| Some(json!({"text": format!("{base}{text}"), "base": base}));
        put(&mut writes, "a", copy("1"));
        writes.write(Instant::now());
        let before = files(&writes, "text-");
        assert_eq!(before.len(), 2);
        std::thread::sleep(Duration::from_millis(20));
        writes.rests.clear();
        put(&mut writes, "a", copy("2"));
        writes.write(Instant::now());
        let after = files(&writes, "text-");
        assert_eq!(after.len(), 2, "the old text is gone");
        assert_eq!(
            after.iter().filter(|one| before.contains(one)).count(),
            1,
            "what it was made from stayed as it was"
        );
        // Two can have the same. It goes with the last one.
        put(&mut writes, "b", copy("2"));
        put(&mut writes, "a", None);
        writes.rests.clear();
        writes.write(Instant::now());
        let names = |files: &[(PathBuf, _)]| files.iter().map(|(file, _)| file.clone()).collect::<Vec<_>>();
        assert_eq!(names(&files(&writes, "text-")), names(&after));
        put(&mut writes, "b", None);
        writes.rests.clear();
        writes.write(Instant::now());
        assert_eq!((files(&writes, "text-").len(), files(&writes, "").len()), (0, 1), "only the lock is left");
    }

    #[test]
    fn one_that_took_long_rests_and_holds_no_other_up() {
        let (mut writes, _) = writes();
        let now = Instant::now();
        writes.rests.insert("large".into(), now + Duration::from_secs(5));
        put(&mut writes, "large", Some(json!(1)));
        assert_eq!(writes.due(), Some(now + Duration::from_secs(5)));
        put(&mut writes, "small", Some(json!(2)));
        writes.write(now);
        assert_eq!(writes.pending.keys().collect::<Vec<_>>(), ["large"]);
        writes.write(now + Duration::from_secs(5));
        assert!(writes.pending.is_empty() && writes.due().is_none());
        // The window closes, and nothing may wait any more.
        writes.rests.insert("large".into(), Instant::now() + Duration::from_secs(5));
        put(&mut writes, "large", Some(json!(3)));
        writes.end(true);
        assert!(writes.pending.is_empty());
    }

    #[test]
    fn a_copy_goes_only_when_what_was_in_it_is_in_another_one() {
        let (mut writes, _) = writes();
        let now = Instant::now();
        put(&mut writes, "editors words a", Some(json!("half")));
        writes.write(now);
        writes.rests.clear();
        // It was taken in. The file is large, and its last copy took long.
        let later = now + Duration::from_secs(5);
        writes.rests.insert("editors file a".into(), later);
        put(&mut writes, "editors file a", Some(json!("half a word")));
        put(&mut writes, "editors words a", None);
        writes.write(now);
        assert_eq!((files(&writes, "").len(), writes.due()), (2, Some(later)), "the lock and the words");
        writes.write(later);
        assert_eq!(files(&writes, "").len(), 3, "both, for a moment");
        writes.write(writes.due().expect("the words still go"));
        assert_eq!((files(&writes, "").len(), writes.due()), (2, None), "the lock and the file");
    }

    /// A computer that is busy can take seconds for the smallest file, and then the copy rests for half a minute.
    #[test]
    fn a_copy_that_nobody_needs_goes_at_once_and_the_next_one_still_rests() {
        let (mut writes, _) = writes();
        let now = Instant::now();
        put(&mut writes, "large", Some(json!(1)));
        writes.write(now);
        let later = now + Duration::from_secs(30);
        writes.rests.insert("large".into(), later);
        put(&mut writes, "large", None);
        assert!(writes.due().unwrap() < later);
        writes.write(now);
        assert_eq!((files(&writes, "").len(), writes.due()), (1, None), "only the lock");
        put(&mut writes, "large", Some(json!(2)));
        assert_eq!(writes.due(), Some(later));
        let seconds = Duration::from_secs_f64;
        let rests = [0.01, 0.4, 4.0].map(|took| rest_after(seconds(took)));
        assert_eq!(rests, [0.1, 4.0, 5.0].map(seconds));
    }

    #[test]
    fn a_window_that_crashed_keeps_its_copies_until_all_of_ours_are_written() {
        let (mut writes, said) = writes();
        let folder = writes.folder.join("dead");
        fs::create_dir_all(&folder).unwrap();
        let lock = File::create(folder.join(LOCK)).unwrap();
        writes.dead = Some(vec![Dead { folder: folder.clone(), files: Vec::new(), _lock: lock }]);
        let later = Instant::now() + Duration::from_secs(5);
        writes.rests.insert("large".into(), later);
        put(&mut writes, "large", Some(json!(1)));
        put(&mut writes, "small", Some(json!(2)));
        writes.write(Instant::now());
        assert!(folder.exists() && said.lock().unwrap().is_empty(), "the large one may only be there");
        writes.write(later);
        assert!(!folder.exists() && *said.lock().unwrap() == ["written"]);
    }

    #[test]
    fn of_several_windows_that_crashed_the_newest_comes_first() {
        let folder = kept::tests::nowhere();
        for name in ["1798508590063649690-9", "1798508661816184745-3", "1798508600000000000-7"] {
            fs::create_dir_all(folder.join(FOLDER).join(name)).unwrap();
        }
        let names = dead(&folder).0.into_iter().map(|(dead, _)| dead.folder.file_name().unwrap().to_owned());
        assert_eq!(
            names.collect::<Vec<_>>(),
            ["1798508661816184745-3", "1798508600000000000-7", "1798508590063649690-9"]
        );
    }

    #[test]
    fn only_fields_stay_when_the_window_closes_and_what_was_taken_over_waits_for_them() {
        let dead = |writes: &Writes| {
            let folder = writes.folder.join("dead");
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("one.json"), "{}").unwrap();
            let lock = File::create(folder.join(LOCK)).unwrap();
            Dead { files: vec![folder.join("one.json")], folder, _lock: lock }
        };
        let (mut writes, _) = writes();
        put(&mut writes, "editors a", Some(json!(1)));
        writes.write(Instant::now());
        put(&mut writes, "editors b", Some(json!(2)));
        put(&mut writes, "fields c", Some(json!(3)));
        writes.dead = Some(vec![dead(&writes)]);
        writes.end(false);
        assert_eq!(writes.there.iter().collect::<Vec<_>>(), ["fields c"]);
        assert_eq!(
            (files(&writes, "").len(), writes.folder.join("dead").exists()),
            (2, false),
            "the lock and the field"
        );
        // It can't be written, so it may only be where it came from.
        let (mut writes, said) = self::writes();
        fs::create_dir_all(&writes.folder).unwrap();
        fs::write(writes.folder.join(FOLDER), "").unwrap();
        put(&mut writes, "fields c", Some(json!(3)));
        writes.dead = Some(vec![dead(&writes)]);
        writes.end(false);
        assert!(writes.folder.join("dead").join("one.json").exists() && said.lock().unwrap().len() == 1);
    }

    #[test]
    fn a_full_disk_is_tried_again_and_nothing_taken_over_goes_before() {
        let (mut writes, said) = writes();
        fs::create_dir_all(&writes.folder).unwrap();
        let blocks = writes.folder.join(FOLDER);
        fs::write(&blocks, "").unwrap();
        let folder = writes.folder.join("dead");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("one.json"), "{}").unwrap();
        let lock = File::create(folder.join(LOCK)).unwrap();
        writes.dead = Some(vec![Dead { folder: folder.clone(), files: vec![folder.join("one.json")], _lock: lock }]);
        put(&mut writes, "a", Some(json!(1)));
        writes.write(Instant::now());
        let (_, again) = writes.failed.clone().unwrap();
        writes.write(again - Duration::from_secs(1));
        writes.write(again);
        assert_eq!((said.lock().unwrap().len(), folder.exists()), (1, true), "said once, and still there");
        fs::remove_file(blocks).unwrap();
        writes.write(writes.due().unwrap());
        assert!(!folder.exists() && writes.failed.is_none());
        assert_eq!(said.lock().unwrap()[1..], ["works", "written"]);
    }
}
