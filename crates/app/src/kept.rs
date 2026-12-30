//! What the window keeps for the next time, in two files of its folder: the settings, and what the parts keep for
//! themselves. Two windows can be open at once: each writes only what it changed into what the other wrote, so for each
//! setting the last change counts.
//!
//! What can't be written, on a full disk for example, is written later ([`Kept::again_what_failed`]). A file that is broken
//! is put aside, and the one from before the last change takes its place.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rune_core::blake3::{self, Hash};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use types::Settings;

/// Its example is `format/settings.json`. The program that delivers to agents reads it too.
const SETTINGS: &str = "settings.json";
/// What each part keeps, by the part's name.
const PARTS: &str = "window.json";
/// A text that is longer has a file of its own beside [`PARTS`], and [`ASIDE`] names it there. What is typed in a file with
/// pictures can be 50 MB, and [`PARTS`] is read and written whole.
const LONG: usize = 1 << 20;
const ASIDE: &str = "in the file";
/// The parts that can have such texts. The text box can't: [`Kept::take`] doesn't know of them. It has [`Kept::keep_file`].
const WITH_LONG: [&str; 1] = [editors::UNSAVED];
/// How the names of the files begin that hold what is attached to a draft. The drafts in [`PARTS`] name them.
const ATTACHED: &str = "draft-";
/// One that no draft names yet can be of a window that is about to say so.
const UNNAMED: Duration = Duration::from_secs(3600);
/// Whoever holds it may read a file and write it again. It is empty.
const LOCK: &str = ".lock";

/// The last change that this window made to each file. When somebody breaks the file after that, it isn't lost: the parts
/// write only what changed, so nobody would write it again.
type Wrote = BTreeMap<&'static str, Written>;

struct Written {
    /// What was in the file before, as its hash.
    over: Hash,
    all: Entries,
}

pub struct Kept {
    folder: PathBuf,
    settings: Settings,
    /// What this window's parts read or kept last. The file can hold what another window kept since.
    parts: Map<String, Value>,
    /// What couldn't be written: for the settings and for each part what the file holds of it, as far as this window knows.
    /// So the next try makes the whole change, and not only what was changed last.
    late_settings: Option<Settings>,
    late: BTreeMap<String, Value>,
    /// What this window wrote last, by the name of the file.
    wrote: Wrote,
    /// Why nothing can be written, for as long as that is so.
    failed: Option<String>,
    /// What to tell the user about the files once the window is open.
    pub problem: Option<String>,
}

/// `~/.config/projectile-committing`, or where `XDG_CONFIG_HOME` puts it.
pub fn folder() -> Result<PathBuf, String> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let config = set("XDG_CONFIG_HOME").filter(|folder| folder.is_absolute());
    let config = config.or_else(|| set("HOME").map(|home| home.join(".config")));
    Ok(config.ok_or("HOME isn't set, so there is no place for the settings.")?.join("projectile-committing"))
}

/// The size that the user picked, for the small windows that open without the main one. They have to open whatever is wrong
/// with the settings, and the main window says that.
pub fn size() -> Option<u16> {
    let file = read(&folder().ok()?.join(SETTINGS)).ok()??;
    settings_of(file).0.size
}

impl Kept {
    /// Reads what is in `folder`. A file that isn't there yet is empty, and one that is broken is put aside. One that can't be
    /// read at all is an error, because nobody knows what is in it. A setting whose value this version doesn't know has the value it starts with, and
    /// stays in the file as it is.
    pub fn read(folder: PathBuf) -> Result<Kept, String> {
        Kept::read_and(folder, only_ours)
    }

    /// `close` is what keeps a file from others.
    fn read_and(folder: PathBuf, close: fn(&Path) -> io::Result<()>) -> Result<Kept, String> {
        let mut problems = Vec::new();
        only_the_users(&folder);
        // An earlier version may have let others read them. A file of somebody else can't be changed, but still be read.
        for file in [SETTINGS, PARTS].map(|name| folder.join(name)) {
            if let Err(problem) = close(&file)
                && problem.kind() != ErrorKind::NotFound
            {
                problems.push(format!("Others may be able to read {}: {problem}.", file.display()));
            }
        }
        for name in [SETTINGS, PARTS] {
            if let Read::Broken(_) = look::<Map<String, Value>>(&folder.join(name))? {
                // Another window can do the same.
                let _lock = lock(&folder)
                    .map_err(|why| format!("{} can't be put right: {why}", folder.join(name).display()))?;
                problems.extend(mend(&folder, &Wrote::new(), name)?.1);
            }
        }
        if folder.is_dir() {
            // Nothing is lost when it doesn't work, and the next window does it.
            lock(&folder).ok().and_then(|_lock| sweep(&folder).ok());
        }
        let (settings, unknown) = settings_of(read(&folder.join(SETTINGS))?.unwrap_or_default());
        let parts = read_parts(&folder)?;
        if !unknown.is_empty() {
            problems.push(format!(
                "{} has values that this version doesn't know, and uses its own for them: {}.",
                folder.join(SETTINGS).display(),
                unknown.join(", ")
            ));
        }
        let problem = (!problems.is_empty()).then(|| problems.join(" "));
        Ok(Kept {
            folder,
            settings,
            parts,
            late_settings: None,
            late: BTreeMap::new(),
            wrote: Wrote::new(),
            failed: None,
            problem,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Takes the settings over, also when they can't be written yet. What another window changed since comes along.
    pub fn change_settings(&mut self, settings: Settings) -> Result<(), String> {
        let before = std::mem::replace(&mut self.settings, settings);
        let before = self.late_settings.take().unwrap_or(before);
        let value = |settings: &Settings| serde_json::to_value(settings).expect("all keys are text");
        match change(&self.folder, &mut self.wrote, SETTINGS, &value(&before), &value(&self.settings)) {
            Ok((merged, mended)) => {
                let Value::Object(merged) = merged else { unreachable!("it holds the settings by their names") };
                (self.settings, _) = settings_of(merged);
                self.tell(mended);
                self.works();
                Ok(())
            }
            Err(why) => {
                self.late_settings = Some(before);
                self.failed = Some(why.clone());
                Err(why)
            }
        }
    }

    /// Takes over what another window changed in the settings since.
    pub fn settings_again(&mut self) -> Result<(), String> {
        // What isn't written yet is only here, and the next try takes in what the other one wrote.
        if self.late_settings.is_none()
            && let Some(file) = read(&self.folder.join(SETTINGS))?
        {
            (self.settings, _) = settings_of(file);
        }
        Ok(())
    }

    /// Whether something isn't written yet, and why.
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Has what this window wrote in the files again, when somebody broke one since.
    pub fn put_right(&mut self) -> Result<(), String> {
        for name in [SETTINGS, PARTS] {
            if let Read::Broken(_) = look::<Entries>(&self.folder.join(name))? {
                let ((), mended) = in_one_step(&self.folder, &mut self.wrote, name, |now| Ok((now, ())))?;
                self.tell(mended);
            }
        }
        Ok(())
    }

    /// Tries again to write what couldn't be written.
    pub fn again_what_failed(&mut self) {
        if self.late_settings.is_some() && self.change_settings(self.settings.clone()).is_err() {
            return;
        }
        for part in self.late.keys().cloned().collect::<Vec<_>>() {
            let what = self.parts[&part].clone();
            if self.keep(&part, what).is_err() {
                return;
            }
        }
    }

    /// Something was written. Nothing is wrong any more once all is.
    fn works(&mut self) {
        if self.late_settings.is_none() && self.late.is_empty() {
            self.failed = None;
        }
    }

    fn tell(&mut self, mended: Option<String>) {
        let all: Vec<String> = self.problem.take().into_iter().chain(mended).collect();
        self.problem = (!all.is_empty()).then(|| all.join(" "));
    }

    pub fn part(&self, part: &str) -> Option<&Value> {
        self.parts.get(part)
    }

    /// Keeps `what` for `part`. What another window changed since stays: objects are merged key by key, all the way down,
    /// and lists entry by entry. So whatever has to stay whole, such as a text with its attachments, must be one value,
    /// a text for example. Otherwise it can end up with one half from each window.
    ///
    /// A key that was there before and isn't in `what` is removed. A part that reads only the keys it knows has to add the
    /// others again, so that a newer version finds them (`projects::kept::with_unknown`).
    ///
    /// Costs a read and a write of the file, whatever the other parts keep, and nothing when `what` is the same as before.
    pub fn keep(&mut self, part: &str, what: Value) -> Result<(), String> {
        let before = self.parts.insert(part.to_owned(), what);
        let late = self.late.remove(part);
        if late.is_none() && before.as_ref() == self.parts.get(part) {
            return Ok(());
        }
        // `null` is what a part has that the file doesn't know.
        let before = late.or(before).unwrap_or(Value::Null);
        match self.write_part(part, Some(&before).filter(|before| !before.is_null())) {
            Ok(mended) => {
                self.tell(mended);
                self.works();
                Ok(())
            }
            Err(why) => {
                self.late.insert(part.to_owned(), before);
                self.failed = Some(why.clone());
                Err(why)
            }
        }
    }

    /// Makes the change from `before` to what this window has of `part`.
    fn write_part(&mut self, part: &str, before: Option<&Value>) -> Result<Option<String>, String> {
        let after = &self.parts[part];
        // Only this part, so that nothing is said about the others.
        let only = |value: Option<&Value>| {
            Value::Object(value.map(|value| (part.to_owned(), value.clone())).into_iter().collect())
        };
        let (before, after) = (only(before), only(Some(after)));
        if !WITH_LONG.contains(&part) {
            return change(&self.folder, &mut self.wrote, PARTS, &before, &after).map(|(_, mended)| mended);
        }
        let (before, after) = (aside(&before), aside(&after));
        let ((), mended) = in_one_step(&self.folder, &mut self.wrote, PARTS, |theirs| {
            // While no other window can let go of the same text.
            after.files.iter().try_for_each(|(name, text)| write_text(&self.folder, name, text))?;
            Ok((merge(&before.rest, &after.rest, theirs), ()))
        })?;
        // Nobody else knows of those that this window has let go of: a name is made of the content, so another window that
        // keeps the same text names the same file.
        let old: Vec<&String> = before.files.keys().filter(|name| !after.files.contains_key(*name)).collect();
        if !old.is_empty() {
            in_one_step(&self.folder, &mut self.wrote, PARTS, |parts| {
                let still = parts.to_string();
                for name in old.into_iter().filter(|name| !still.contains(name.as_str())) {
                    if let Err(problem) = fs::remove_file(self.folder.join(name))
                        && problem.kind() != ErrorKind::NotFound
                    {
                        return Err(format!("{name} can't be removed: {problem}"));
                    }
                }
                Ok((parts, ()))
            })?;
        }
        Ok(mended)
    }

    /// Reads again what `part` keeps, with what another window kept since. The next [`Self::keep`] starts from that.
    pub fn again(&mut self, part: &str) -> Result<Option<Value>, String> {
        // What isn't written yet is only here.
        self.again_what_failed();
        if self.late.contains_key(part) {
            return Ok(self.parts.get(part).cloned());
        }
        let mut parts = read_parts(&self.folder)?;
        let found = parts.remove(part);
        if let Some(found) = &found {
            self.parts.insert(part.to_owned(), found.clone());
        }
        Ok(found)
    }

    /// Changes what `part` keeps in one step: `change` gets what the file holds now, and no other window reads or writes
    /// between that and the end. So what it takes out is this window's alone, such as the drafts of a window that is gone.
    /// When the file can't be written, nothing was taken, and what `change` returned is dropped.
    ///
    /// This window's own copy ([`Self::part`]) gets the same change, and nothing else that others wrote. Don't use it together
    /// with [`Self::keep`] for one part: what that couldn't write yet stays as it is.
    pub fn take<T>(&mut self, part: &str, change: impl FnOnce(&mut Map<String, Value>) -> T) -> Result<T, String> {
        let ((before, after, taken), mended) = in_one_step(&self.folder, &mut self.wrote, PARTS, |file| {
            let mut parts = object(file, PARTS)?;
            let before = parts.remove(part).unwrap_or_else(|| Value::Object(Map::new()));
            let mut entries = object(before.clone(), part)?;
            let taken = change(&mut entries);
            let after = Value::Object(entries);
            parts.insert(part.to_owned(), after.clone());
            Ok((Value::Object(parts), (before, after, taken)))
        })?;
        let own = self.parts.remove(part).unwrap_or_else(|| Value::Object(Map::new()));
        self.parts.insert(part.to_owned(), merge(&before, &after, own));
        if let Some(late) = self.late.get_mut(part) {
            *late = merge(&before, &after, late.take());
        }
        self.tell(mended);
        self.let_go(&before, &after);
        Ok(taken)
    }

    /// Keeps `content` in a file of its own, which is named by it. `known`: that is its name, when it is still there.
    pub fn keep_file(&mut self, known: Option<&str>, content: &str) -> Result<String, String> {
        // Whether it is whole is only looked at when it is read. A link, or one of another size, certainly isn't.
        let is_there = |name: &str| {
            let file = fs::symlink_metadata(self.folder.join(name));
            file.is_ok_and(|file| file.is_file() && file.len() == content.len() as u64)
        };
        if let Some(known) = known.filter(|known| is_there(known)) {
            return Ok(known.to_owned());
        }
        let name = attached(content);
        if !is_there(&name) {
            write_text(&self.folder, &name, content)?;
        }
        Ok(name)
    }

    /// What [`Self::keep_file`] keeps under `name`. `None`: it isn't there, or something else is. An error only says that it
    /// can't be read now.
    pub fn kept_file(&self, name: &str) -> Result<Option<String>, String> {
        // The name comes from a file, so nothing else is read by it.
        if !attached_in(name).contains(name) {
            return Ok(None);
        }
        let file = self.folder.join(name);
        match fs::read_to_string(&file) {
            Ok(content) => Ok((attached(&content) == name).then_some(content)),
            Err(why) if matches!(why.kind(), ErrorKind::NotFound | ErrorKind::InvalidData) => Ok(None),
            Err(why) => Err(format!("{} can't be read: {why}", file.display())),
        }
    }

    /// Removes the files that a change took the last name of. One that stays goes when a window opens ([`sweep`]).
    fn let_go(&self, before: &Value, after: &Value) {
        let (before, after) = (attached_in(&before.to_string()), attached_in(&after.to_string()));
        let gone: Vec<&String> = before.difference(&after).collect();
        if gone.is_empty() {
            return;
        }
        // Another window may have the same one, and names it before this one has the lock, or writes it again after that.
        let Ok(_lock) = lock(&self.folder) else { return };
        let Ok(parts) = fs::read_to_string(self.folder.join(PARTS)) else { return };
        gone.into_iter().filter(|name| !parts.contains(name.as_str())).for_each(|name| {
            fs::remove_file(self.folder.join(name)).ok();
        });
    }
}

/// The name of the file for `content`.
fn attached(content: &str) -> String {
    format!("{ATTACHED}{}.txt", blake3::hash(content.as_bytes()).to_hex())
}

/// The names of such files in `text`.
fn attached_in(text: &str) -> BTreeSet<String> {
    const HASH: usize = 64;
    let all = text.match_indices(ATTACHED).filter_map(|(at, _)| {
        let hash = at + ATTACHED.len();
        let is_hash = text.get(hash..hash + HASH)?.bytes().all(|byte| byte.is_ascii_hexdigit());
        let name = text.get(at..hash + HASH + ".txt".len())?;
        (is_hash && name.ends_with(".txt")).then(|| name.to_owned())
    });
    all.collect()
}

/// Removes the files of drafts that nobody names any more, such as after a crash. Only for whoever holds the lock.
fn sweep(folder: &Path) -> Result<(), String> {
    let why = |problem: io::Error| format!("{} can't be tidied up: {problem}", folder.display());
    let mut named = BTreeSet::new();
    for name in [PARTS.to_owned(), last(PARTS)] {
        match fs::read_to_string(folder.join(name)) {
            Ok(text) => named.extend(attached_in(&text)),
            Err(problem) if problem.kind() == ErrorKind::NotFound => {}
            Err(problem) => return Err(why(problem)),
        }
    }
    for entry in fs::read_dir(folder).map_err(why)? {
        let entry = entry.map_err(why)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // What a window was writing when it ended.
        let is_half =
            name.ends_with(".new") && [SETTINGS, PARTS, ATTACHED, "text-"].iter().any(|ours| name.starts_with(ours));
        let is_ours = is_half || attached_in(&name).contains(&name) && !named.contains(&name);
        let age = entry.metadata().and_then(|file| file.modified()).ok().and_then(|at| at.elapsed().ok());
        if is_ours && age.is_some_and(|age| age > UNNAMED) {
            fs::remove_file(entry.path()).ok();
        }
    }
    Ok(())
}

/// What goes into [`PARTS`], and the long texts by the names of their files.
pub struct Aside {
    pub rest: Value,
    pub files: BTreeMap<String, String>,
}

pub fn aside(value: &Value) -> Aside {
    let mut files = BTreeMap::new();
    let rest = without_long(value, &mut files);
    Aside { rest, files }
}

fn without_long(value: &Value, files: &mut BTreeMap<String, String>) -> Value {
    match value {
        Value::String(text) if text.len() > LONG => {
            let name = format!("text-{}.txt", blake3::hash(text.as_bytes()).to_hex());
            files.insert(name.clone(), text.clone());
            serde_json::json!({ ASIDE: name })
        }
        Value::Array(all) => all.iter().map(|one| without_long(one, files)).collect(),
        Value::Object(all) => {
            Value::Object(all.iter().map(|(key, one)| (key.clone(), without_long(one, files))).collect())
        }
        other => other.clone(),
    }
}

/// What the parts keep, with their long texts.
fn read_parts(folder: &Path) -> Result<Map<String, Value>, String> {
    let file = folder.join(PARTS);
    let mut parts: Map<String, Value> = read(&file)?.unwrap_or_default();
    if parts.values().any(names_long) {
        // Another window may let go of a text between the two, and take its file away.
        let _lock = lock(folder).map_err(|problem| format!("{} can't be read: {problem}", file.display()))?;
        parts = read(&file)?.unwrap_or_default();
        parts.values_mut().try_for_each(|part| with_long(folder, part))?;
    }
    Ok(parts)
}

/// Whether there is a long text in a file of its own somewhere in it.
fn names_long(value: &Value) -> bool {
    match value {
        Value::Array(all) => all.iter().any(names_long),
        Value::Object(all) => all.contains_key(ASIDE) || all.values().any(names_long),
        _ => false,
    }
}

pub fn with_long(folder: &Path, value: &mut Value) -> Result<(), String> {
    if let Some(name) = value.get(ASIDE).and_then(Value::as_str) {
        // Only a name of ours, so that nothing else is read by it.
        if !name.starts_with("text-") || name.contains(['/', '\\']) {
            return Err(format!("{PARTS} names a file that it can't have: {name}"));
        }
        let file = folder.join(name);
        let text =
            fs::read_to_string(&file).map_err(|problem| format!("{} can't be read: {problem}", file.display()))?;
        *value = Value::String(text);
        return Ok(());
    }
    match value {
        Value::Array(all) => all.iter_mut().try_for_each(|one| with_long(folder, one)),
        Value::Object(all) => all.values_mut().try_for_each(|one| with_long(folder, one)),
        _ => Ok(()),
    }
}

fn object(value: Value, name: &str) -> Result<Map<String, Value>, String> {
    match value {
        Value::Object(entries) => Ok(entries),
        other => Err(format!("\"{name}\" should hold entries by their names, and holds this: {other}")),
    }
}

/// The settings in `file`, and the names of those whose value can't be understood.
fn settings_of(file: Map<String, Value>) -> (Settings, Vec<String>) {
    let mut unknown = Vec::new();
    let mut known = Map::new();
    for (name, value) in file {
        let alone = Value::Object([(name.clone(), value.clone())].into_iter().collect());
        match serde_json::from_value::<Settings>(alone) {
            Ok(_) => _ = known.insert(name, value),
            Err(_) => unknown.push(format!("\"{name}\": {value}")),
        }
    }
    let settings = serde_json::from_value(Value::Object(known)).expect("each of them can be read alone");
    (settings, unknown)
}

/// Makes the change from `before` to `after` in the file `name`, and returns what it holds then, and what [`mend`] says.
fn change(
    folder: &Path,
    wrote: &mut Wrote,
    name: &'static str,
    before: &Value,
    after: &Value,
) -> Result<(Value, Option<String>), String> {
    in_one_step(folder, wrote, name, |theirs| {
        let merged = merge(before, after, theirs);
        Ok((merged.clone(), merged))
    })
}

/// Keeps other windows from the files. The system lets go of it when it is closed: when it is dropped, or with the program.
pub fn lock(folder: &Path) -> io::Result<File> {
    make(folder)?;
    let lock = File::create(folder.join(LOCK))?;
    lock.lock()?;
    Ok(lock)
}

/// Reads the file `name`, writes what `change` makes of it, and returns the other thing that it gives, and what [`mend`]
/// says. Other windows wait that long.
fn in_one_step<T>(
    folder: &Path,
    wrote: &mut Wrote,
    name: &'static str,
    change: impl FnOnce(Value) -> Result<(Value, T), String>,
) -> Result<(T, Option<String>), String> {
    let file = folder.join(name);
    let _lock = lock(folder).map_err(|problem| format!("{} can't be written: {problem}", file.display()))?;
    let (old, mended) = mend(folder, wrote, name)?;
    let old = Value::Object(old.unwrap_or_default());
    let (new, given) = change(old.clone())?;
    if new != old {
        // This one can be read, so it is there if somebody breaks the next one.
        keep_last(folder, name);
        write(folder, name, &new)?;
        let Value::Object(all) = new else { unreachable!("the file holds what was in it, by name") };
        wrote.insert(name, Written { over: hash(&old), all });
    }
    Ok((given, mended))
}

fn hash(entries: &Value) -> Hash {
    blake3::hash(entries.to_string().as_bytes())
}

/// The name of the file from before the last change.
fn last(name: &str) -> String {
    format!("{name}.last")
}

/// Has the file `name` a second name, under which it stays when the next one takes its place. Without that there is only no
/// older one, so nothing is said when it doesn't work.
fn keep_last(folder: &Path, name: &str) {
    let last = folder.join(last(name));
    fs::remove_file(&last).ok();
    fs::hard_link(folder.join(name), last).ok();
}

/// What stands in a file, by name.
type Entries = Map<String, Value>;

/// Reads the file `name`. One that is broken is put aside, where the user finds it, and the one from before the last change
/// takes its place, with that change when this window made it. Returns what to tell the user then. Only for whoever holds the lock.
fn mend(folder: &Path, wrote: &Wrote, name: &str) -> Result<(Option<Entries>, Option<String>), String> {
    let file = folder.join(name);
    let why = match look(&file)? {
        Read::Nothing => return Ok((None, None)),
        Read::This(what) => return Ok((Some(what), None)),
        Read::Broken(why) => why,
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    // A second name first: whatever comes between, it is still there. Never one that another broken file has.
    let mut at = now.as_millis();
    let aside = loop {
        let aside = format!("{name}.broken-{at}");
        match fs::hard_link(&file, folder.join(&aside)) {
            Ok(()) => break aside,
            Err(problem) if problem.kind() == ErrorKind::AlreadyExists => at += 1,
            Err(problem) => return Err(format!("{why}, and it can't be put aside: {problem}")),
        }
    };
    let (older, instead) = match (look::<Entries>(&folder.join(last(name)))?, wrote.get(name)) {
        // Nobody else wrote since. Without an older one nobody knows that, and this is still the most that there is.
        (Read::This(older), Some(ours)) if hash(&Value::Object(older.clone())) == ours.over => {
            (Some(ours.all.clone()), "The app uses what it wrote last")
        }
        (Read::Nothing | Read::Broken(_), Some(ours)) => (Some(ours.all.clone()), "The app uses what it wrote last"),
        (Read::This(older), _) => (Some(older), "The app uses them as they were before the last change"),
        (Read::Nothing | Read::Broken(_), None) => (None, "The app begins without them"),
    };
    let older = older.map(|mut older| {
        // Its long texts may be gone since.
        older.retain(|_, part| !names_long(part) || with_long(folder, &mut part.clone()).is_ok());
        older
    });
    let aside = folder.join(aside);
    if let Err(why) = write(folder, name, older.as_ref().unwrap_or(&Map::new())) {
        // The broken one is still there, and the next try gives it such a name again.
        fs::remove_file(&aside).ok();
        return Err(why);
    }
    let what = if name == SETTINGS { "Your settings" } else { "Your drafts and how the window looked" };
    let said = format!("{what} couldn't be read. {instead}. The broken file is kept: {} ({why}).", aside.display());
    Ok((older, Some(said)))
}

/// `theirs` with the change from `before` to `after` made to it. An object changes key by key. A list loses and gets single
/// entries, which are compared as a whole, and keeps an order that only this side changed. Everything else is replaced.
fn merge(before: &Value, after: &Value, theirs: Value) -> Value {
    if before == after {
        return theirs;
    }
    if *before == theirs {
        return after.clone();
    }
    // Whoever knew of nothing took nothing out.
    let nothing = match after {
        Value::Object(_) => Value::Object(Map::new()),
        _ => Value::Array(Vec::new()),
    };
    let before = if before.is_null() && (after.is_object() || after.is_array()) { &nothing } else { before };
    match (before, after, theirs) {
        (Value::Object(before), Value::Object(after), Value::Object(mut theirs)) => {
            for key in before.keys().filter(|key| !after.contains_key(*key)) {
                theirs.remove(key);
            }
            for (key, after) in after {
                let old = before.get(key).unwrap_or(&Value::Null);
                if old == after {
                    continue;
                }
                let merged = match theirs.remove(key) {
                    Some(theirs) => merge(old, after, theirs),
                    None => after.clone(),
                };
                theirs.insert(key.clone(), merged);
            }
            Value::Object(theirs)
        }
        (Value::Array(before), Value::Array(after), Value::Array(mut theirs)) => {
            theirs.retain(|one| after.contains(one) || !before.contains(one));
            // Both may have added the same.
            let new: Vec<Value> =
                after.iter().filter(|one| !before.contains(one) && !theirs.contains(one)).cloned().collect();
            theirs.extend(new);
            if before.iter().filter(|one| after.contains(one)).ne(after.iter().filter(|one| before.contains(one))) {
                let place = |one: &Value| after.iter().position(|known| known == one).unwrap_or(usize::MAX);
                theirs.sort_by_key(place);
            }
            Value::Array(theirs)
        }
        _ => after.clone(),
    }
}

/// What is in a file.
enum Read<T> {
    Nothing,
    This(T),
    /// It isn't what it has to be, and why.
    Broken(String),
}

fn look<T: DeserializeOwned>(file: &Path) -> Result<Read<T>, String> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(problem) if problem.kind() == ErrorKind::NotFound => return Ok(Read::Nothing),
        Err(problem) => return Err(format!("{} can't be read: {problem}", file.display())),
    };
    let what = serde_json::from_slice(&bytes);
    Ok(what
        .map_or_else(|problem| Read::Broken(format!("{} has a mistake in it: {problem}", file.display())), Read::This))
}

fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, String> {
    match look(file)? {
        Read::Nothing => Ok(None),
        Read::This(what) => Ok(Some(what)),
        Read::Broken(why) => Err(why),
    }
}

/// Makes the folder for all of this, which nobody but the user can look into. The one that it is in belongs to others too.
pub fn make(folder: &Path) -> io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    folder.parent().map_or(Ok(()), fs::create_dir_all)?;
    let mut new = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut new, 0o700);
    match new.create(folder) {
        // Another window was faster.
        Err(problem) if problem.kind() == ErrorKind::AlreadyExists && folder.is_dir() => Ok(()),
        made => made,
    }
}

/// Closes the folder to others, when an earlier version made it. A link leads to a folder that the user has for something
/// else too, and one of somebody else is theirs. The files in it are closed anyway, so nothing is said when it doesn't work.
fn only_the_users(folder: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let Ok(there) = fs::symlink_metadata(folder) else { return };
        // SAFETY: It only returns a number.
        let user = unsafe { libc::geteuid() };
        if there.is_dir() && there.uid() == user && there.mode() & 0o077 != 0 {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).ok();
        }
    }
    #[cfg(not(unix))]
    let _ = folder;
}

/// Lets nobody but the user read `file`: it can hold everything that they type.
fn only_ours(file: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut rights = fs::metadata(file)?.permissions();
        if rights.mode() & 0o777 != 0o600 {
            rights.set_mode(0o600);
            fs::set_permissions(file, rights)?;
        }
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

/// A new file that nobody else can read, from its first moment on.
fn create(file: &Path) -> io::Result<File> {
    match fs::remove_file(file) {
        Err(problem) if problem.kind() != ErrorKind::NotFound => return Err(problem),
        _ => {}
    }
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)
}

fn write(folder: &Path, name: &str, what: &impl Serialize) -> Result<(), String> {
    write_text(folder, name, &(serde_json::to_string_pretty(what).expect("all keys are text") + "\n"))
}

/// Writes beside the old file first, so that a crash leaves either the old one or the new one.
pub fn write_text(folder: &Path, name: &str, text: &str) -> Result<(), String> {
    write_bytes(folder, name, text.as_bytes())
}

pub fn write_bytes(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let (file, new) = (folder.join(name), folder.join(format!("{name}.{}.new", std::process::id())));
    let written = make(folder)
        .and_then(|()| create(&new))
        .and_then(|mut to| to.write_all(bytes).and_then(|()| to.sync_all()))
        .and_then(|()| fs::rename(&new, &file));
    if written.is_err() {
        // On a full disk half of it takes the room that is missing. It may not even have been made.
        fs::remove_file(&new).ok();
    }
    written.map_err(|problem| format!("{} can't be written: {problem}", file.display()))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder that no other test has. It isn't there yet.
    pub fn nowhere() -> PathBuf {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("projectile-committing-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        fs::remove_dir_all(&folder).ok();
        folder
    }

    #[test]
    fn what_is_kept_is_there_in_the_next_window() {
        let folder = nowhere();
        let mut kept = Kept::read(folder.clone()).unwrap();
        assert_eq!((kept.settings(), kept.part("projects")), (&Settings::default(), None));
        let silent = Settings { sounds: false, ..Settings::default() };
        kept.change_settings(silent.clone()).unwrap();
        kept.keep("projects", json!({ "groups": [["a", "b"]] })).unwrap();
        kept.keep("text-box", json!("a draft")).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        assert_eq!(next.settings(), &silent);
        assert_eq!(next.part("projects"), Some(&json!({ "groups": [["a", "b"]] })));
        assert_eq!(next.part("text-box"), Some(&json!("a draft")));
        let mut files: Vec<_> = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name()).collect();
        files.sort();
        assert_eq!(files, [LOCK, SETTINGS, PARTS, &last(PARTS)], "nothing half written stays behind");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn two_windows_keep_what_the_other_changed() {
        let folder = nowhere();
        let mut one = Kept::read(folder.clone()).unwrap();
        let mut two = Kept::read(folder.clone()).unwrap();
        let change = |window: &mut Kept, change: fn(&mut Settings)| {
            let mut settings = window.settings().clone();
            change(&mut settings);
            window.change_settings(settings).unwrap();
        };
        change(&mut one, |settings| settings.sounds = false);
        change(&mut two, |settings| settings.less_motion = true);
        assert!(!two.settings().sounds, "it learns of the other's change");
        change(&mut one, |settings| _ = settings.muted.insert("/a".into()));
        change(&mut two, |settings| _ = settings.muted.insert("/b".into()));
        change(&mut one, |settings| _ = settings.muted.remove("/a"));
        // For the same setting the last change counts.
        change(&mut one, |settings| settings.colors = types::Colors::Lighter);
        // A favorite from each window.
        for (window, id) in [(&mut one, "a"), (&mut two, "b")] {
            let mut settings = window.settings().clone();
            settings.favorites.push(types::ModelChoice { provider: "p".into(), id: id.into(), effort: None });
            window.change_settings(settings).unwrap();
        }
        change(&mut two, |settings| settings.sounds = true);
        one.settings_again().unwrap();
        assert_eq!(one.settings(), two.settings(), "also without a change of its own");
        one.keep("projects", json!({ "swapped": true, "strip": ["a"] })).unwrap();
        two.keep("text-box", json!("a draft")).unwrap();
        two.keep("projects", json!({ "looked": 5 })).unwrap();
        // What the first one never heard of isn't gone when it keeps something else.
        one.keep("projects", json!({ "swapped": false, "strip": ["a"] })).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        let muted = ["/b".to_owned()].into();
        let colors = types::Colors::Lighter;
        let favorites = ["a", "b"].map(|id| types::ModelChoice { provider: "p".into(), id: id.into(), effort: None });
        let settings =
            Settings { less_motion: true, muted, colors, favorites: favorites.into(), ..Settings::default() };
        assert_eq!(next.settings(), &settings);
        assert_eq!(next.part("projects"), Some(&json!({ "swapped": false, "strip": ["a"], "looked": 5 })));
        assert_eq!(next.part("text-box"), Some(&json!("a draft")));
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_what_is_kept() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = nowhere();
        let files = [SETTINGS, PARTS].map(|name| folder.join(name));
        let rights = || files.each_ref().map(|file: &PathBuf| fs::metadata(file).unwrap().permissions().mode() & 0o777);
        let mut kept = Kept::read(folder.clone()).unwrap();
        kept.change_settings(Settings { sounds: false, ..Settings::default() }).unwrap();
        kept.keep("text-box", json!("a draft")).unwrap();
        assert_eq!(rights(), [0o600; 2]);
        // Files that are open to others are closed when the window starts.
        files.iter().for_each(|file| fs::set_permissions(file, fs::Permissions::from_mode(0o644)).unwrap());
        Kept::read(folder.clone()).unwrap();
        assert_eq!(rights(), [0o600; 2]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_whose_rights_cannot_be_changed_is_said_and_the_window_opens() {
        let folder = nowhere();
        let settings = Settings { sounds: false, ..Settings::default() };
        Kept::read(folder.clone()).unwrap().change_settings(settings.clone()).unwrap();
        let mut kept = Kept::read_and(folder.clone(), |file| match file.ends_with(SETTINGS) {
            true => Err(ErrorKind::PermissionDenied.into()),
            false => Err(ErrorKind::NotFound.into()),
        })
        .unwrap();
        let problem = kept.problem.clone().expect("the user hears of it");
        assert!(problem.contains(SETTINGS) && !problem.contains(PARTS), "{problem}");
        assert_eq!(kept.settings(), &settings);
        kept.keep("projects", json!(1)).unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    /// The other process of the test below. By itself it does nothing.
    #[test]
    fn takes_entries_for_the_test_of_two_processes() {
        let Some(folder) = std::env::var_os("TAKES_ENTRIES_IN").map(PathBuf::from) else { return };
        let mut kept = Kept::read(folder.clone()).unwrap();
        println!("ready");
        while !folder.join("go").exists() {
            std::thread::yield_now();
        }
        while let Some((name, _)) = kept
            .take("text-box", |entries| {
                let name = entries.keys().next()?.clone();
                entries.remove_entry(&name)
            })
            .unwrap()
        {
            println!("took {name}");
        }
    }

    #[test]
    fn two_processes_never_take_the_same_entry() {
        use std::io::{BufRead as _, BufReader};
        use std::process::{Command, Stdio};
        const ENTRIES: usize = 120;
        let folder = nowhere();
        let mut kept = Kept::read(folder.clone()).unwrap();
        let entries = (0..ENTRIES).map(|at| (format!("draft_{at:03}"), json!(at))).collect();
        kept.keep("text-box", Value::Object(entries)).unwrap();
        kept.keep("projects", json!({ "swapped": true })).unwrap();
        let start = |_| {
            let mut other = Command::new(std::env::current_exe().unwrap());
            other.args(["--exact", "kept::tests::takes_entries_for_the_test_of_two_processes", "--nocapture"]);
            other.env("TAKES_ENTRIES_IN", &folder).stdout(Stdio::piped()).spawn().unwrap()
        };
        let mut processes = [0, 1].map(start);
        let mut said = processes.each_mut().map(|process| BufReader::new(process.stdout.take().unwrap()).lines());
        for lines in &mut said {
            assert!(lines.any(|line| line.unwrap().ends_with("ready")));
        }
        fs::write(folder.join("go"), "").unwrap();
        // Read together, so that neither waits for the reader.
        let taken = std::thread::scope(|scope| {
            let read = said.map(|lines| {
                scope.spawn(|| -> Vec<String> {
                    lines.filter_map(|line| line.unwrap().strip_prefix("took ").map(str::to_owned)).collect()
                })
            });
            read.map(|read| read.join().unwrap())
        });
        processes.iter_mut().for_each(|process| assert!(process.wait().unwrap().success()));
        let mut all = taken.concat();
        all.sort();
        let wanted: Vec<String> = (0..ENTRIES).map(|at| format!("draft_{at:03}")).collect();
        assert_eq!(all, wanted, "each was taken once");
        let next = Kept::read(folder.clone()).unwrap();
        assert_eq!(
            (next.part("text-box"), next.part("projects")),
            (Some(&json!({})), Some(&json!({ "swapped": true })))
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_window_that_took_something_leaves_what_others_write() {
        let folder = nowhere();
        let mut gone = Kept::read(folder.clone()).unwrap();
        gone.keep("text-box", json!({ "old": 1 })).unwrap();
        let mut one = Kept::read(folder.clone()).unwrap();
        let mut two = Kept::read(folder.clone()).unwrap();
        two.keep("text-box", json!({ "old": 1, "two": 2 })).unwrap();
        // It takes the draft over under a name of its own.
        let taken = one.take("text-box", |entries| {
            let old = entries.remove("old");
            entries.insert("one".into(), json!(1));
            old
        });
        assert_eq!(taken, Ok(Some(json!(1))));
        assert_eq!(one.part("text-box"), Some(&json!({ "one": 1 })));
        one.keep("text-box", json!({ "one": 3 })).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        assert_eq!(next.part("text-box"), Some(&json!({ "one": 3, "two": 2 })));
        // What isn't a list of entries is said and left alone.
        one.keep("notes", json!("words")).unwrap();
        assert!(one.take("notes", |_| ()).is_err());
        assert_eq!(Kept::read(folder.clone()).unwrap().part("notes"), Some(&json!("words")));
        fs::remove_dir_all(folder).unwrap();
    }

    /// Two windows move projects on the strip, and hear of each other late or never.
    #[test]
    fn what_a_window_did_not_touch_on_the_strip_stays_as_the_other_left_it() {
        use projects::kept::{Dragged, Item, Kept as Strip, PART, Target};
        let known: Vec<String> = ["a", "b", "c", "d", "e"].map(str::to_owned).into();
        // The same numbers every time, so that a failure can be repeated.
        let mut seed = 7_u64;
        let mut any = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        for round in 0..40 {
            let folder = nowhere();
            let mut windows = [Kept::read(folder.clone()).unwrap(), Kept::read(folder.clone()).unwrap()];
            let mut strips = [Strip::default(), Strip::default()];
            for step in 0..12 {
                let here = any(2);
                // What it aims at is a place on its own strip, as old as that is. Sometimes it takes in what the other did
                // before it moves something, as the window does, and sometimes both do it at the same moment.
                let shown = strips[here].shown(&known);
                let inside = shown.iter().find_map(|item| match item {
                    Item::Folder(folder) => Some(Target::within(folder, any(3).min(folder.projects.len()))),
                    Item::Project(_) => None,
                });
                let between = Target::between(&shown, any(4).min(shown.len()));
                if any(2) == 0
                    && let Some(fresh) = windows[here].again(PART).unwrap()
                {
                    strips[here] = serde_json::from_value(fresh).unwrap();
                }
                let strip = &mut strips[here];
                let before = strip.clone();
                let ids: Vec<u64> = strip.folders.keys().copied().collect();
                let what = Dragged::Project(known[any(5)].clone());
                match any(4) {
                    0 => strip.put(&known, &what, &Target::With(known[any(5)].clone()), round * 100 + step),
                    1 if !ids.is_empty() => strip.ungroup(&known, ids[any(ids.len())]),
                    2 if inside.is_some() => strip.put(&known, &what, inside.as_ref().unwrap(), 0),
                    _ => strip.put(&known, &what, &between, 0),
                }
                let left = Kept::read(folder.clone()).unwrap();
                let left: Strip =
                    left.part(PART).map(|kept| serde_json::from_value(kept.clone()).unwrap()).unwrap_or_default();
                windows[here].keep(PART, serde_json::to_value(&*strip).unwrap()).unwrap();
                let now = Kept::read(folder.clone()).unwrap();
                let now: Strip = serde_json::from_value(now.part(PART).expect("it was kept").clone()).unwrap();
                for home in known.iter().filter(|home| before.places.get(*home) == strip.places.get(*home)) {
                    assert_eq!(now.places.get(home), left.places.get(home), "{home} in round {round}, step {step}");
                }
                let mut shown = Vec::new();
                for item in now.shown(&known) {
                    match item {
                        Item::Project(home) => shown.push(home),
                        Item::Folder(folder) => shown.extend(folder.projects),
                    }
                }
                shown.sort();
                assert_eq!(shown, known, "each project is there once, in round {round}, step {step}");
            }
            fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn two_windows_keep_their_drafts_apart() {
        let folder = nowhere();
        let mut one = Kept::read(folder.clone()).unwrap();
        one.keep("text-box", json!({ "ses_a": "old", "ses_b": "old" })).unwrap();
        let mut two = Kept::read(folder.clone()).unwrap();
        one.keep("text-box", json!({ "ses_a": "from one", "ses_b": "old" })).unwrap();
        // The other sent what was in ses_b, and began something new.
        two.keep("text-box", json!({ "ses_a": "old", "ses_c": "from two" })).unwrap();
        one.keep("text-box", json!({ "ses_a": "from one, longer", "ses_b": "old" })).unwrap();
        let next = Kept::read(folder.clone()).unwrap();
        let drafts = json!({ "ses_a": "from one, longer", "ses_c": "from two" });
        assert_eq!(next.part("text-box"), Some(&drafts));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn many_windows_at_once_lose_nothing() {
        let folder = nowhere();
        // All of them know of nothing at first. One that starts later would have read what another wrote, and take it
        // out again by keeping only its own.
        let all_read = std::sync::Barrier::new(4);
        let write = |window: u32| {
            let mut kept = Kept::read(folder.clone()).unwrap();
            all_read.wait();
            let drafts = |last: u32| (0..=last).map(|at| (format!("ses_{window}_{at}"), json!(at))).collect();
            (0..20).for_each(|last| kept.keep("text-box", Value::Object(drafts(last))).unwrap());
        };
        std::thread::scope(|scope| (0..4).for_each(|window| _ = scope.spawn(move || write(window))));
        let next = Kept::read(folder.clone()).unwrap();
        assert_eq!(next.part("text-box").unwrap().as_object().unwrap().len(), 80);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_setting_that_this_version_does_not_know_stays() {
        let folder = nowhere();
        fs::create_dir_all(&folder).unwrap();
        let text = r#"{ "sounds": true, "from_later": 7, "colors": "high_contrast", "less_motion": true }"#;
        fs::write(folder.join(SETTINGS), text).unwrap();
        let mut kept = Kept::read(folder.clone()).unwrap();
        let problem = kept.problem.clone().expect("the user hears of it");
        assert!(problem.contains(r#""colors": "high_contrast""#) && !problem.contains("sounds"), "{problem}");
        let settings = Settings { less_motion: true, ..Settings::default() };
        assert_eq!(kept.settings(), &settings, "the others hold");
        kept.change_settings(Settings { sounds: false, ..settings.clone() }).unwrap();
        assert_eq!(kept.settings(), &Settings { sounds: false, ..settings });
        let file: Value = serde_json::from_str(&fs::read_to_string(folder.join(SETTINGS)).unwrap()).unwrap();
        assert_eq!((&file["sounds"], &file["from_later"]), (&json!(false), &json!(7)));
        assert_eq!(file["colors"], "high_contrast");
        fs::remove_dir_all(folder).unwrap();
    }

    /// The parts write only what changed, so nobody would write the last change again.
    #[test]
    fn a_window_that_is_open_still_has_its_last_change_when_a_file_breaks() {
        let folder = nowhere();
        let holds = |part: &str| Kept::read(folder.clone()).unwrap().part(part).cloned();
        let mut one = Kept::read(folder.clone()).unwrap();
        let draft = |kept: &mut Kept, words: &str| {
            kept.take("text-box", |drafts| drafts.insert("mine".into(), json!(words))).unwrap();
        };
        draft(&mut one, "first");
        draft(&mut one, "last");
        // Also when it breaks twice, and when there is no older one.
        for (at, older_goes) in [false, false, true].into_iter().enumerate() {
            fs::write(folder.join(PARTS), "").unwrap();
            if older_goes {
                fs::remove_file(folder.join(last(PARTS))).unwrap();
            }
            one.keep("projects", json!({ "looked": at })).unwrap();
            assert!(one.problem.take().unwrap().contains("what it wrote last"));
            assert_eq!(holds("text-box"), Some(json!({ "mine": "last" })));
            assert_eq!(holds("projects"), Some(json!({ "looked": at })));
        }
        // Also when nothing is written any more.
        for name in [SETTINGS, PARTS] {
            fs::write(folder.join(name), "").unwrap();
        }
        one.put_right().unwrap();
        assert!(one.problem.take().is_some());
        assert_eq!(holds("text-box"), Some(json!({ "mine": "last" })));
        let quiet = Settings { sounds: false, ..Settings::default() };
        one.change_settings(quiet.clone()).unwrap();
        fs::write(folder.join(SETTINGS), "{").unwrap();
        one.change_settings(Settings { less_motion: true, ..quiet.clone() }).unwrap();
        assert!(!Kept::read(folder.clone()).unwrap().settings().sounds);

        // Another window wrote since. Its older state counts, and this window doesn't put its own in its place.
        let mut two = Kept::read(folder.clone()).unwrap();
        two.take("text-box", |drafts| drafts.clear()).unwrap();
        two.keep("projects", json!({ "swapped": false })).unwrap();
        fs::write(folder.join(PARTS), "").unwrap();
        one.keep("display", json!(1)).unwrap();
        assert_eq!(holds("text-box"), Some(json!({})), "what the other one took doesn't come back");
        fs::remove_dir_all(folder).unwrap();
    }

    /// It holds drafts, settings and pictures.
    #[cfg(unix)]
    #[test]
    fn nobody_else_can_look_into_the_folder() {
        use std::os::unix::fs::PermissionsExt as _;
        let rights = |folder: &Path| fs::metadata(folder).unwrap().permissions().mode() & 0o777;
        let open = |folder: &Path| fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        let above = nowhere();
        fs::create_dir(&above).unwrap();
        open(&above);
        let folder = above.join("projectile-committing");
        let mut kept = Kept::read(folder.clone()).unwrap();
        assert!(!folder.exists(), "nothing is made before something is kept");
        kept.keep("projects", json!(1)).unwrap();
        assert_eq!((rights(&folder), rights(&above)), (0o700, 0o755));
        // An earlier version left it open.
        open(&folder);
        Kept::read(folder.clone()).unwrap();
        assert_eq!((rights(&folder), rights(&above)), (0o700, 0o755));
        // A link leads to a folder for something else.
        open(&folder);
        let link = above.join("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        assert_eq!(Kept::read(link).unwrap().part("projects"), Some(&json!(1)));
        assert_eq!(rights(&folder), 0o755);
        fs::remove_dir_all(above).unwrap();
    }

    #[test]
    fn a_file_of_a_draft_stays_for_as_long_as_a_draft_names_it() {
        let folder = nowhere();
        let mut one = Kept::read(folder.clone()).unwrap();
        let mut two = Kept::read(folder.clone()).unwrap();
        let there = || {
            let all = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
            all.filter(|name| name.starts_with(ATTACHED)).count()
        };
        let name = one.keep_file(None, "a picture").unwrap();
        assert_eq!(one.keep_file(Some(&name), "a picture"), Ok(name.clone()));
        let names = |kept: &mut Kept, draft: &str, name: Option<&str>| {
            kept.take("text-box", |drafts| match name {
                Some(name) => _ = drafts.insert(draft.into(), json!(format!(r#"{{"stored":"{name}"}}"#))),
                None => _ = drafts.remove(draft),
            })
            .unwrap();
        };
        names(&mut one, "a", Some(&name));
        // The same picture in another window.
        assert_eq!(two.keep_file(None, "a picture"), Ok(name.clone()));
        names(&mut two, "b", Some(&name));
        names(&mut one, "a", None);
        assert_eq!((there(), one.kept_file(&name)), (1, Ok(Some("a picture".into()))));
        names(&mut two, "b", None);
        assert_eq!(there(), 0);
        // It is written again when it went away in between.
        assert_eq!(two.keep_file(Some(&name), "a picture"), Ok(name.clone()));
        assert_eq!(there(), 1);

        // Half of it, or what a failed write left, is no file.
        fs::write(folder.join(&name), "a pic").unwrap();
        one.keep_file(Some(&name), "a picture").unwrap();
        assert_eq!(one.kept_file(&name), Ok(Some("a picture".into())));
        assert!(write_bytes(&folder.join(&name), "x", b"y").is_err());
        #[cfg(unix)]
        {
            // A link of that name isn't the picture either, whatever it leads to.
            let other = folder.join("other");
            fs::rename(folder.join(&name), &other).unwrap();
            std::os::unix::fs::symlink(&other, folder.join(&name)).unwrap();
            one.keep_file(Some(&name), "a picture").unwrap();
            assert!(fs::symlink_metadata(folder.join(&name)).unwrap().is_file());
        }
        let block = folder.join("block");
        fs::create_dir(&block).unwrap();
        fs::write(block.join("in it"), "").unwrap();
        assert!(write_bytes(&folder, "block", b"y").is_err(), "a folder that isn't empty stands there");
        let left = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
        assert_eq!(left.filter(|name| name.ends_with(".new")).count(), 0);

        // Only what is as it was, and nothing outside of the folder.
        fs::write(folder.join(&name), "a pic").unwrap();
        assert_eq!(one.kept_file(&name), Ok(None));
        for odd in ["../secret", "settings.json", &format!("../{name}"), &format!("{name}/../x")] {
            assert_eq!(one.kept_file(odd), Ok(None), "{odd}");
        }

        // A window that crashed may have left some. A new one can be of a window that is about to name it.
        let age = |name: &str, hours: u64| {
            let file = File::options().write(true).open(folder.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600 * hours)).unwrap();
        };
        let (new, old) = (one.keep_file(None, "new").unwrap(), one.keep_file(None, "old").unwrap());
        let used = one.keep_file(None, "used").unwrap();
        names(&mut one, "c", Some(&used));
        let half = |name: &str| {
            let half = format!("{name}.7.new");
            fs::write(folder.join(&half), "ha").unwrap();
            half
        };
        let (halves, just_now) = ([half(&used), half(PARTS), half(SETTINGS)], half(&new));
        halves.iter().for_each(|half| age(half, 2));
        fs::write(folder.join("somebody's.new"), "").unwrap();
        age("somebody's.new", 2);
        [(&name, 2), (&old, 2), (&used, 2), (&new, 0)].into_iter().for_each(|(name, hours)| age(name, hours));
        let next = Kept::read(folder.clone()).unwrap();
        assert!(halves.iter().all(|half| !folder.join(half).exists()));
        assert!(folder.join("somebody's.new").exists() && folder.join(&just_now).exists());
        fs::remove_file(folder.join(just_now)).unwrap();
        assert_eq!(
            (there(), next.kept_file(&new).unwrap().is_some(), next.kept_file(&used).unwrap().is_some()),
            (2, true, true)
        );
        fs::remove_dir_all(folder).unwrap();
    }

    /// The window tries again every few seconds for as long as the disk is full.
    #[cfg(unix)]
    #[test]
    fn a_broken_file_is_put_aside_once_however_often_the_next_one_can_not_be_written() {
        let folder = nowhere();
        let mut kept = Kept::read(folder.clone()).unwrap();
        kept.keep("projects", json!(1)).unwrap();
        fs::write(folder.join(PARTS), "").unwrap();
        let aside = || {
            let all = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
            all.filter(|name| name.contains(".broken-")).count()
        };
        // Where the new one is written first.
        let block = folder.join(format!("{PARTS}.{}.new", std::process::id()));
        fs::create_dir(&block).unwrap();
        for at in 2..6 {
            assert!(kept.keep("projects", json!(at)).is_err());
            assert_eq!((aside(), fs::read(folder.join(PARTS)).unwrap().len()), (0, 0), "it is still where it was");
        }
        fs::remove_dir(&block).unwrap();
        kept.again_what_failed();
        assert_eq!((aside(), kept.failed()), (1, None));
        assert_eq!(Kept::read(folder.clone()).unwrap().part("projects"), Some(&json!(5)));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_broken_file_is_put_aside_and_the_one_before_it_counts() {
        // Empty, cut in half, no text at all, and something else than settings.
        for broken in [&b""[..], b"{ \"sounds\": fal", b"\xff\xfe", b"null", b"[1]"] {
            for name in [SETTINGS, PARTS] {
                let folder = nowhere();
                let aside = || {
                    let all = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().path());
                    all.filter(|file| file.to_string_lossy().contains(".broken-")).collect::<Vec<_>>()
                };
                let mut kept = Kept::read(folder.clone()).unwrap();
                for (muted, draft) in [("/a", "one"), ("/b", "two")] {
                    let mut settings = kept.settings().clone();
                    settings.muted.insert(muted.into());
                    kept.change_settings(settings).unwrap();
                    kept.keep("text-box", json!(draft)).unwrap();
                }
                fs::write(folder.join(name), broken).unwrap();
                let mut next = Kept::read(folder.clone()).expect("the app opens");
                let said = next.problem.clone().expect("the user hears of it");
                let [file] = &aside()[..] else { panic!("one is put aside") };
                assert_eq!(fs::read(file).unwrap(), broken, "nothing of it is lost");
                assert!(said.contains(&*file.file_name().unwrap().to_string_lossy()), "{said}");
                let has = (next.settings().muted.len(), next.part("text-box").cloned());
                let wanted = if name == SETTINGS { (1, "two") } else { (2, "one") };
                assert_eq!(has, (wanted.0, Some(json!(wanted.1))), "how it was before the last change");
                // It happens while a window is open. That one has all it knows, and says so.
                fs::write(folder.join(name), broken).unwrap();
                next.problem = None;
                next.change_settings(Settings { sounds: false, ..next.settings().clone() }).unwrap();
                next.keep("text-box", json!("three")).unwrap();
                assert!(next.problem.is_some() && aside().len() == 2);
                let last = Kept::read(folder.clone()).unwrap();
                assert_eq!((last.settings().sounds, last.part("text-box")), (false, Some(&json!("three"))));
                assert!(last.problem.is_none());
                fs::remove_dir_all(folder).unwrap();
            }
        }
        // The first one is broken, so there is none before it.
        let folder = nowhere();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(PARTS), "").unwrap();
        assert!(Kept::read(folder.clone()).unwrap().problem.unwrap().contains("begins without them"));
        fs::remove_dir_all(folder).unwrap();
    }

    /// A folder stands where the file has to be, as good as a full disk.
    #[test]
    fn what_could_not_be_written_is_written_later_with_all_that_changed_since() {
        let folder = nowhere();
        let mut kept = Kept::read(folder.clone()).unwrap();
        let mut other = Kept::read(folder.clone()).unwrap();
        kept.keep("projects", json!({ "swapped": false, "strip": ["a"] })).unwrap();
        kept.keep("text-box", json!({ "old": "draft" })).unwrap();
        let blocks = |name: &str| folder.join(format!("{name}.{}.new", std::process::id()));
        [SETTINGS, PARTS].iter().for_each(|name| fs::create_dir(blocks(name)).unwrap());
        let sounds = Settings { sounds: false, ..kept.settings().clone() };
        assert!(kept.change_settings(sounds.clone()).is_err() && kept.failed().is_some());
        assert_eq!(kept.settings(), &sounds, "it holds in this window");
        assert!(kept.change_settings(Settings { less_motion: true, ..sounds }).is_err());
        assert!(kept.keep("projects", json!({ "swapped": true, "strip": ["a"] })).is_err());
        // The same again isn't there yet either.
        assert!(kept.keep("projects", json!({ "swapped": true, "strip": ["a"] })).is_err());
        assert!(kept.keep("projects", json!({ "swapped": true, "strip": ["a", "b"] })).is_err());
        assert_eq!(kept.again("projects").unwrap(), Some(json!({ "swapped": true, "strip": ["a", "b"] })));
        [SETTINGS, PARTS].iter().for_each(|name| fs::remove_dir(blocks(name)).unwrap());
        // What another window wrote meanwhile stays.
        other.change_settings(Settings { muted: ["/x".to_owned()].into(), ..Settings::default() }).unwrap();
        other.keep("projects", json!({ "looked": 5 })).unwrap();
        // One change alone brings all the others with it.
        kept.again_what_failed();
        assert_eq!(kept.failed(), None);
        let next = Kept::read(folder.clone()).unwrap();
        let settings = next.settings();
        assert!(!settings.sounds && settings.less_motion && settings.muted.contains("/x"));
        assert_eq!(kept.settings(), settings);
        assert_eq!(next.part("projects"), Some(&json!({ "swapped": true, "strip": ["a", "b"], "looked": 5 })));
        assert_eq!(next.part("text-box"), Some(&json!({ "old": "draft" })));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_long_text_has_a_file_of_its_own() {
        let folder = nowhere();
        let window = || Kept::read(folder.clone()).unwrap();
        let asides = || {
            let files = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
            files.filter(|name| name.starts_with("text-")).count()
        };
        let (long, other) = ("ż".repeat(LONG), "z".repeat(LONG + 1));
        let left =
            |texts: &[&str]| json!(texts.iter().map(|text| json!({"path": "a", "left": text})).collect::<Vec<_>>());
        window().keep(editors::UNSAVED, left(&[&long, "short"])).unwrap();
        assert!(fs::metadata(folder.join(PARTS)).unwrap().len() < 1000);
        #[cfg(unix)]
        for file in fs::read_dir(&folder).unwrap().map(Result::unwrap) {
            use std::os::unix::fs::PermissionsExt as _;
            let name = file.file_name();
            assert!(name == LOCK || file.metadata().unwrap().permissions().mode() & 0o777 == 0o600, "{name:?}");
        }

        // Two windows have it. The first one saves it, and the second one keeps it and another.
        let (mut first, mut second) = (window(), window());
        assert_eq!(first.part(editors::UNSAVED), Some(&left(&[&long, "short"])));
        second.keep(editors::UNSAVED, left(&[&long, "short", &other])).unwrap();
        assert_eq!(asides(), 2);
        first.keep(editors::UNSAVED, left(&["short"])).unwrap();
        assert_eq!((window().part(editors::UNSAVED), asides()), (Some(&left(&["short", &other])), 1));
        window().keep(editors::UNSAVED, json!([])).unwrap();
        assert_eq!(asides(), 0);

        fs::write(folder.join(PARTS), r#"{"editors-unsaved": {"in the file": "../secret"}}"#).unwrap();
        assert!(Kept::read(folder.clone()).err().unwrap().contains("can't have"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_window_opens_while_another_lets_go_of_a_long_text() {
        let folder = nowhere();
        let text = |with: &str| json!([with.repeat(LONG + 1)]);
        let mut other = Kept::read(folder.clone()).unwrap();
        other.keep(editors::UNSAVED, text("a")).unwrap();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let opens = || {
                while !done.load(Ordering::Relaxed) {
                    Kept::read(folder.clone()).map(drop)?;
                }
                Ok::<_, String>(())
            };
            let windows: Vec<_> = (0..3).map(|_| scope.spawn(opens)).collect();
            for with in ["b", "a"].into_iter().cycle().take(60) {
                other.keep(editors::UNSAVED, text(with)).unwrap();
            }
            done.store(true, Ordering::Relaxed);
            windows.into_iter().for_each(|window| assert_eq!(window.join().unwrap(), Ok(())));
        });
        fs::remove_dir_all(folder).unwrap();
    }
}
