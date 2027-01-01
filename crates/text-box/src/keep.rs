//! What stays when the window closes, also when it crashes: what was written and not sent, by session, and the drafts that
//! were put aside.
//!
//! Several windows write to the same place, and what they keep is merged name by name. So each draft has a name that no
//! other window writes to, and is one text, because half of one and half of another make no draft. A window takes over
//! what windows that closed left behind, and leaves the drafts of open ones alone. It puts its name on them in one step, in
//! which no other window reads or writes ([`TextBoxHost::take`]), so each goes to one window.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use host::Place;
use rune::{FileHandle, Tx};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use types::ModelChoice;
use types::agents::PermissionMode;

use crate::draft::{Comes, Draft, Saved};
use crate::written::{Attached, Stored, Written};
use crate::{TextBoxHost, files, window};

/// The name that this crate keeps things under.
const PART: &str = "text-box";
/// Seconds from the last change until it is kept, and the most from the first one.
const AFTER: f64 = 1.0;
const AT_MOST: f64 = 10.0;
/// Seconds until it is looked again whether another window closed.
const LOOK: f64 = 10.0;
/// The content of a file that is longer than this, in base64, is kept in a file of its own: every change writes all drafts to
/// one file.
const LARGE: usize = 64 << 10;
/// The most that the other files of one draft may hold, where the window has no place for such files.
pub(crate) const MOST: usize = 2 << 20;

/// Every draft is JSON in a text. One that can't be read stays as it is: another version of this program may know it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Put aside. A later one's name comes last.
    aside: BTreeMap<String, Value>,
    /// Not sent, by session and window.
    drafts: BTreeMap<String, Value>,
    /// What was picked last in each project, by its folder: [`Last`].
    picked: BTreeMap<String, Value>,
    #[serde(flatten)]
    unknown: Map<String, Value>,
}

/// Reads what is kept. An error must not be taken for nothing: the next change would overwrite it.
fn read(entries: Value) -> Result<Kept, String> {
    serde_json::from_value(entries).map_err(|why| format!("The drafts of an earlier window can't be read ({why})."))
}

/// What this window knows of it. Others can have changed it since.
fn kept<H: TextBoxHost>(s: &H) -> Result<Kept, String> {
    s.kept(PART).cloned().map_or(Ok(Kept::default()), read)
}

fn change<H: TextBoxHost, T>(s: &mut H, change: impl FnOnce(&mut Kept) -> T) -> Result<T, String> {
    let changed = s.take(PART, |entries| {
        let mut kept = read(Value::Object(entries.clone()))?;
        let before = kept.clone();
        let given = change(&mut kept);
        if kept != before {
            let Value::Object(after) = json!(kept) else { unreachable!("it has names") };
            *entries = after;
        }
        Ok(given)
    });
    changed.and_then(|given| given)
}

fn one<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    let text = value.as_str().ok_or("it isn't a text")?;
    serde_json::from_str(text).map_err(|why| why.to_string())
}

fn text(what: &impl Serialize) -> Value {
    serde_json::to_string(what).expect("all keys are text").into()
}

/// The drafts that were put aside, by name. One that can't be read is among [`unreadable`].
pub(crate) fn aside<H: TextBoxHost>(s: &H) -> Result<BTreeMap<String, Written>, String> {
    Ok(kept(s)?.aside.into_iter().filter_map(|(name, value)| Some((name, one(&value).ok()?))).collect())
}

/// What the user picked last in a project. A new conversation there starts with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Last {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelChoice>,
    /// What the settings said when the model was picked. Once they say something else, that is newer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instead_of: Option<ModelChoice>,
    /// Never full access: that is picked for each conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionMode>,
    #[serde(flatten)]
    unknown: Map<String, Value>,
}

/// It is asked for with every frame, so the drafts beside it aren't read.
pub(crate) fn last<H: TextBoxHost>(s: &H, home: &str) -> Last {
    let kept = s.kept(PART).and_then(|kept| kept.get("picked")?.get(home));
    // Whoever loses it picks again, so one that another version wrote is no reason to stop.
    let last: Last = kept.and_then(|kept| one(kept).ok()).unwrap_or_default();
    // Nobody can give an agent all rights by writing a file.
    Last { permissions: last.permissions.map(carried), ..last }
}

/// The permissions that go over into a new conversation.
fn carried(mode: PermissionMode) -> PermissionMode {
    if mode == PermissionMode::FullAccess { PermissionMode::AskFirst } else { mode }
}

pub(crate) fn remember<H: TextBoxHost>(s: &mut H, home: &str, picks: impl FnOnce(&mut Last)) -> Result<(), String> {
    change(s, |kept| {
        let mut last: Last = kept.picked.get(home).and_then(|kept| one(kept).ok()).unwrap_or_default();
        picks(&mut last);
        last.permissions = last.permissions.map(carried);
        kept.picked.insert(home.to_owned(), text(&last));
    })
}

/// Where a draft is that can't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    aside: bool,
    pub(crate) name: String,
}

/// The drafts that can't be read, with what of their words can.
pub(crate) fn unreadable<H: TextBoxHost>(s: &H) -> Vec<(Broken, String)> {
    let Ok(kept) = kept(s) else { return Vec::new() };
    let keeping = &s.text_box().keeping;
    let aside = kept.aside.into_iter().filter(|(_, value)| one::<Written>(value).is_err());
    let drafts = kept.drafts.into_iter().filter(|(_, value)| one::<Saved>(value).is_err());
    // An open window looks after its own, and it may well be a version that knows them.
    let drafts = drafts.filter(|(_, value)| !whose(value).is_some_and(|whose| (keeping.is_open)(&whose)));
    let named = |aside| move |(name, value): (String, Value)| (Broken { aside, name }, words_in(&value));
    aside.map(named(true)).chain(drafts.map(named(false))).collect()
}

pub(crate) fn throw_away<H: TextBoxHost>(s: &mut H, broken: &Broken) -> Result<(), String> {
    change(s, |kept| {
        let place = if broken.aside { &mut kept.aside } else { &mut kept.drafts };
        place.remove(&broken.name);
    })
}

/// The window that a draft belongs to. Even one that can't be read otherwise tells it.
fn whose(value: &Value) -> Option<String> {
    one::<Value>(value).ok()?["window"].as_str().map(str::to_owned)
}

/// Whatever somebody wrote in `value`, a paragraph for each text.
fn words_in(value: &Value) -> String {
    fn texts(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(entries) => {
                for (name, value) in entries {
                    match value.as_str().filter(|_| name == "text") {
                        Some(text) => found.push(text.trim().to_owned()),
                        None => texts(value, found),
                    }
                }
            }
            Value::Array(all) => all.iter().for_each(|value| texts(value, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    match (value.as_str(), one::<Value>(value)) {
        (_, Ok(inside)) => texts(&inside, &mut found),
        // It was cut off. The words may still be in it, among files that nobody can read.
        (Some(cut), Err(_)) if cut.trim_start().starts_with('{') => {
            for part in cut.split("\"text\":\"").skip(1) {
                found.push(read_as_far_as_possible(part));
            }
        }
        (Some(plain), Err(_)) => found.push(plain.trim().to_owned()),
        (None, Err(_)) => texts(value, &mut found),
    }
    found.retain(|text| !text.is_empty());
    found.join("\n\n")
}

/// The text of a JSON string that begins with `rest`, whether it ends or not.
fn read_as_far_as_possible(rest: &str) -> String {
    let mut escaped = false;
    let end = rest.char_indices().find(|(_, letter)| {
        let ends = *letter == '"' && !escaped;
        escaped = *letter == '\\' && !escaped;
        ends
    });
    let whole = end.map_or(rest, |(at, _)| &rest[..at]);
    // An escaped letter can be cut in half.
    let cuts = whole.char_indices().map(|(at, _)| at).chain([whole.len()]).rev().take(12);
    let mut read = cuts.filter_map(|at| serde_json::from_str::<String>(&format!("\"{}\"", &whole[..at])).ok());
    read.next().unwrap_or_default().trim().to_owned()
}

/// Puts `written` aside.
pub(crate) fn put_aside<H: TextBoxHost>(s: &mut H, written: &Written) -> Result<(), String> {
    let now = s.now();
    change(s, |kept| {
        // Two can be put aside within a moment.
        let mut names = (0..).map(|nth: u32| format!("{now:013}-{nth:03}"));
        let name = names.find(|name| !kept.aside.contains_key(name)).expect("numbers don't run out");
        kept.aside.insert(name, text(written));
    })
}

/// The draft `name` of those that were put aside, and the names of its files that nobody has any more. It is taken out, unless
/// one of its files can't be read now: that file goes with the last draft that names it, so [`drop_aside`] follows once
/// another one does. `None`: another window has taken it already.
pub(crate) fn take_aside<H: TextBoxHost>(s: &mut H, name: &str) -> Result<Option<(Written, Vec<String>)>, String> {
    let taken = change(s, |kept| {
        let written: Result<Written, String> = one(kept.aside.get(name)?);
        // Its files go with it, so they are read first.
        let has_files = written.as_ref().is_ok_and(|written| written.files.iter().any(|file| file.stored.0.is_some()));
        (written.is_ok() && !has_files).then(|| kept.aside.remove(name));
        Some(written.map(|written| (written, has_files)))
    })?;
    let Some((mut written, has_files)) = taken.transpose()? else { return Ok(None) };
    if !has_files {
        return Ok(Some((written, Vec::new())));
    }
    let mut lost = Vec::new();
    written.files.retain_mut(|file| {
        take_stored(s, file);
        fill(file, &mut lost)
    });
    let stays = written.files.iter().any(Attached::is_unread);
    // Another window may have taken it meanwhile.
    let is_ours =
        change(s, |kept| if stays { kept.aside.contains_key(name) } else { kept.aside.remove(name).is_some() })?;
    Ok(is_ours.then_some((written, lost)))
}

/// The draft `name` that was put aside is in the text box of `session` now, with files that can't be read. Once it is kept
/// there, it goes.
pub(crate) fn drop_aside<H: TextBoxHost>(s: &mut H, session: &str, name: &str) -> Result<(), String> {
    s.text_box_mut().keeping.note(session);
    save(s);
    match &s.text_box().keeping.failed {
        Some(why) => Err(why.clone()),
        None => change(s, |kept| _ = kept.aside.remove(name)),
    }
}

/// Tries once more to read the files in the draft of `session` that couldn't be read. Returns whether one was, or is lost.
pub(crate) fn read_again<H: TextBoxHost>(s: &mut H, session: &str) -> bool {
    let Some(mut draft) = s.text_box_mut().drafts.remove(session) else { return false };
    let (mut lost, mut read) = (Vec::new(), false);
    for files in draft.all_files() {
        files.retain_mut(|file| {
            let was = file.is_unread();
            if was {
                take_stored(s, file);
            }
            let stays = !was || fill(file, &mut lost);
            read |= was && !file.is_unread();
            stays
        });
    }
    s.text_box_mut().drafts.insert(session.to_owned(), draft);
    if !lost.is_empty() {
        s.text_box_mut().keeping.note(session);
        s.say(missing(&lost));
    }
    read
}

/// What to say when `files` can't go out, because one of them can't be read.
pub(crate) fn unread(files: &[Attached]) -> Option<String> {
    let name = &files.iter().find(|file| file.is_unread())?.name;
    Some(format!("{name} can't be read now. The app goes on trying. To send the message without it, take it off."))
}

/// What has to be written.
pub(crate) struct Keeping {
    /// The name of this window, and how to find out whether another is open.
    pub window: String,
    pub is_open: fn(&str) -> bool,
    /// When it was last looked for drafts of windows that closed, and whether another window has some.
    looked: Option<f64>,
    others: bool,
    /// When files that couldn't be read are tried again.
    reads: Option<f64>,
    /// Drafts of others that this window took in. They are kept with its own from the next time on.
    taken: Vec<String>,
    /// Drafts that can't be read and were told of.
    told: BTreeSet<String>,
    changed: BTreeSet<String>,
    /// When the first of these changes came, and the last one.
    since: Option<(f64, f64)>,
    /// Why nothing could be kept the last time. It is said once, and tried again.
    failed: Option<String>,
    /// When it is tried again.
    again: Option<f64>,
    /// All that was ever written, in the tests.
    #[cfg(test)]
    pub written: Vec<Value>,
    /// The files of their own, in a test that has a place for them, and whether another window removes them with the next
    /// change.
    #[cfg(test)]
    pub files: Option<BTreeMap<String, String>>,
    #[cfg(test)]
    pub loses_files: bool,
}

impl Default for Keeping {
    fn default() -> Keeping {
        Keeping {
            window: window::this(),
            is_open: window::is_open,
            looked: None,
            others: false,
            reads: None,
            taken: Vec::new(),
            told: BTreeSet::new(),
            changed: BTreeSet::new(),
            since: None,
            failed: None,
            again: None,
            #[cfg(test)]
            written: Vec::new(),
            #[cfg(test)]
            files: None,
            #[cfg(test)]
            loses_files: false,
        }
    }
}

impl Keeping {
    /// The draft of `session` changed, or is gone.
    pub fn note(&mut self, session: &str) {
        self.changed.insert(session.to_owned());
    }
}

/// Tries now and then to read the files that couldn't be read. Returns whether one was.
fn reads<H: TextBoxHost>(s: &mut H, now: f64, tx: &mut Tx) -> bool {
    let state = s.text_box_mut();
    let with = state.drafts.values_mut().filter_map(|draft| {
        let is_unread = draft.all_files().flatten().any(|file| file.is_unread());
        is_unread.then(|| draft.session.clone())
    });
    let with: Vec<String> = with.collect();
    let due = state.keeping.reads.filter(|_| !with.is_empty());
    // They were tried just before they came here.
    let next = due.filter(|due| now < *due).unwrap_or(now + LOOK);
    state.keeping.reads = (!with.is_empty()).then_some(next);
    if with.is_empty() {
        return false;
    }
    tx.wake_after(Duration::from_secs_f64(next - now));
    if due.is_none_or(|due| now < due) {
        return false;
    }
    with.iter().filter(|session| read_again(s, session)).count() > 0
}

/// Keeps what changed a moment ago. Returns whether something is drawn that wasn't.
pub(crate) fn poll<H: TextBoxHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.clock();
    let keeping = &s.text_box().keeping;
    let due = keeping.looked.is_none_or(|looked| now >= looked + LOOK);
    let restored = due && restore(s);
    let restored = reads(s, now, tx) || restored;
    let keeping = &s.text_box().keeping;
    // A window that is alone isn't woken for it. It looks when something happens in it.
    if let Some(looked) = keeping.looked.filter(|_| keeping.others) {
        tx.wake_after(Duration::from_secs_f64(looked + LOOK - now));
    }
    let state = s.text_box_mut();
    let mut touched = false;
    for draft in state.drafts.values_mut().filter(|draft| draft.touched) {
        draft.touched = false;
        touched = true;
        state.keeping.note(&draft.session);
    }
    let keeping = &mut state.keeping;
    if keeping.changed.is_empty() {
        return restored;
    }
    let (first, last) = keeping.since.unwrap_or((now, now));
    let last = if touched { now } else { last };
    let due = (last + AFTER).min(first + AT_MOST).max(keeping.again.unwrap_or(now));
    if now >= due {
        save(s);
    } else {
        keeping.since = Some((first, last));
        tx.wake_after(Duration::from_secs_f64(due - now));
    }
    restored
}

/// Keeps all that changed, right now.
pub fn save<H: TextBoxHost>(s: &mut H) {
    let now = s.clock();
    let state = s.text_box_mut();
    // One that changed since the last frame counts too.
    for draft in state.drafts.values_mut().filter(|draft| draft.touched) {
        draft.touched = false;
        state.keeping.note(&draft.session);
    }
    state.keeping.since = None;
    let changed = std::mem::take(&mut state.keeping.changed);
    let taken = std::mem::take(&mut state.keeping.taken);
    if changed.is_empty() && taken.is_empty() {
        return;
    }
    for session in &changed {
        let begun = s.store().session(session).is_some();
        s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.begun |= begun);
    }
    let window = s.text_box().keeping.window.clone();
    let mut stored = Ok(());
    let mut drafts: Vec<(String, Option<Value>)> = Vec::new();
    for session in &changed {
        // The draft remembers where its files are, so that each is written once.
        if let Some(mut draft) = s.text_box_mut().drafts.remove(session) {
            stored = stored.and(store(s, draft.all_files().flatten()));
            s.text_box_mut().drafts.insert(session.clone(), draft);
        }
        let mut saved = s.text_box().drafts.get(session).and_then(Draft::to_save);
        if let Some(saved) = &mut saved {
            // Also those of messages that are on their way.
            stored = stored.and(store(s, saved.all_files()));
            saved.window.clone_from(&window);
            lighter(saved.all_files());
        }
        drafts.push((format!("{session} {window}"), saved.map(|saved| text(&saved))));
    }
    let done = change(s, |kept| {
        kept.drafts.retain(|name, _| !taken.contains(name));
        for (name, saved) in drafts {
            match saved {
                Some(saved) => _ = kept.drafts.insert(name, saved),
                None => _ = kept.drafts.remove(&name),
            }
        }
    });
    // Another window with the same file may have let go of it right before this one named it.
    for session in &changed {
        if let Some(mut draft) = s.text_box_mut().drafts.remove(session) {
            stored = stored.and(store(s, draft.all_files().flatten()));
            s.text_box_mut().drafts.insert(session.clone(), draft);
        }
    }
    // The words are kept, whatever became of the files.
    let done = done.and(stored);
    let keeping = &mut s.text_box_mut().keeping;
    match done {
        Ok(()) => (keeping.failed, keeping.again) = (None, None),
        Err(why) => {
            keeping.changed.extend(changed);
            keeping.taken.extend(taken);
            // Not with the next word that is typed: the disk may be full.
            keeping.again = Some(now + AT_MOST);
            keeping.since = Some((now, now));
            failed(s, why);
        }
    }
}

/// How it is said that what was written can't be kept. The window takes that back once [`unkept`] says nothing any more.
pub const UNKEPT: &str = "What you write isn't kept for the time after this window closes.";

/// Why what was written can't be kept, for as long as that is so.
pub fn unkept(state: &crate::State) -> Option<&str> {
    state.keeping.failed.as_deref()
}

fn failed<H: TextBoxHost>(s: &mut H, why: String) {
    if s.text_box_mut().keeping.failed.replace(why.clone()).as_ref() != Some(&why) {
        s.say(format!("{UNKEPT} {why}"));
    }
}

/// Has the content of large files kept in files of their own. An error is about the first one that couldn't be.
pub(crate) fn store<'a, H: TextBoxHost>(
    s: &mut H,
    files: impl Iterator<Item = &'a mut Attached>,
) -> Result<(), String> {
    let mut all = Ok(());
    for file in files {
        let Some(content) = file.file.data.as_ref().filter(|content| content.len() > LARGE) else { continue };
        match s.keep_file(file.stored.0.as_deref(), content) {
            Some(Ok(name)) => file.stored = Stored(Some(name)),
            Some(Err(why)) => {
                file.stored = Stored(None);
                all = all.and(Err(why));
            }
            None => {}
        }
    }
    all
}

/// Takes out the content of files that have a file of their own, and of others that are too large. Those that came from this
/// computer are read again from there.
pub(crate) fn lighter<'a>(files: impl Iterator<Item = &'a mut Attached>) {
    let mut room = MOST;
    for file in files {
        if file.stored.0.is_some() {
            file.file.data = None;
            continue;
        }
        let size = file.file.data.as_ref().map_or(0, String::len);
        match room.checked_sub(size) {
            Some(left) => room = left,
            None => file.file.data = None,
        }
    }
}

/// Takes in what windows that closed left behind. Returns whether there was anything. The window does it when it opens and
/// when the person comes back to it, and this crate now and then.
pub fn restore<H: TextBoxHost>(s: &mut H) -> bool {
    let now = s.clock();
    let keeping = &mut s.text_box_mut().keeping;
    keeping.looked = Some(now);
    let (window, is_open) = (keeping.window.clone(), keeping.is_open);
    let found = change(s, |kept| {
        let (mut others, mut left, mut broken) = (false, Vec::new(), Vec::new());
        for (name, value) in &mut kept.drafts {
            let whose = whose(value);
            if whose.as_ref() == Some(&window) {
                continue;
            }
            if whose.is_some_and(|whose| is_open(&whose)) {
                others = true;
                continue;
            }
            match (one::<Saved>(value), one::<Value>(value)) {
                (Ok(saved), Ok(mut whole)) => {
                    // From here on it is this window's, whatever happens to it next.
                    whole["window"] = window.clone().into();
                    *value = text(&whole);
                    left.push((name.clone(), saved));
                }
                (Err(why), _) | (_, Err(why)) => broken.push((name.clone(), why)),
            }
        }
        (others, left, broken)
    });
    let (others, left, broken) = match found {
        Ok(found) => found,
        Err(why) => {
            failed(s, why);
            return true;
        }
    };
    let keeping = &mut s.text_box_mut().keeping;
    keeping.others = others;
    let broken: Vec<String> =
        broken.into_iter().filter(|(name, _)| keeping.told.insert(name.clone())).map(|(_, why)| why).collect();
    if left.is_empty() && broken.is_empty() {
        return false;
    }
    let mut lost = Vec::new();
    for (name, mut saved) in left {
        s.text_box_mut().keeping.taken.push(name);
        saved.all_files().for_each(|file| take_stored(s, file));
        let session = saved.session.clone();
        let state = s.text_box_mut();
        state.keeping.note(&session);
        let directory = saved.directory().to_owned();
        let comes = match s.text_box().draft(&session) {
            None if s.place() != Place::Session(session.clone()) => Comes::First,
            _ => Comes::Beside(crate::choice::now(s, &session).permissions),
        };
        let state = s.text_box_mut();
        let draft = state.drafts.entry(session.clone()).or_insert_with(|| Draft::new(session.clone(), directory));
        draft.load(saved, comes);
        for files in draft.all_files() {
            files.retain_mut(|file| fill(file, &mut lost));
        }
        // The harness may have told already what it has.
        let has = s.store().talk(&session).map(crate::ids_of).unwrap_or_default();
        let has: Vec<&str> = has.iter().map(String::as_str).collect();
        s.text_box_mut().draft_mut(&session).expect("just made").arrived(&has);
    }
    save(s);
    let mut says = Vec::new();
    if let Some(why) = broken.first() {
        let count = if broken.len() == 1 { "A draft".to_owned() } else { format!("{} drafts", broken.len()) };
        says.push(format!("{count} of another window can't be read ({why}). It is under + in \"Saved drafts\"."));
    }
    if !lost.is_empty() {
        says.push(missing(&lost));
    }
    if !says.is_empty() {
        s.say(says.join(" "));
    }
    true
}

/// What to say about files of a draft that nobody has any more.
pub(crate) fn missing(lost: &[String]) -> String {
    let names = lost.join(", ");
    format!("These files of a draft couldn't be kept while the window was closed. Add them again: {names}")
}

/// Puts the content back into `file` from the file of its own. When that can't be read now, it stays named. When it is
/// gone, it doesn't.
fn take_stored<H: TextBoxHost>(s: &H, file: &mut Attached) {
    if let (None, Some(name)) = (&file.file.data, &file.stored.0)
        && let Ok(found) = s.kept_file(name)
    {
        if found.is_none() {
            file.stored = Stored(None);
        }
        file.file.data = found;
    }
}

/// Reads a file again whose content isn't here, from where it came from. Returns whether it is here, or may be read later.
fn fill(file: &mut Attached, lost: &mut Vec<String>) -> bool {
    if file.file.data.is_some() {
        return true;
    }
    // Before the first frame nobody waits for it, and there are few that are this large.
    let read = file.path.as_ref().map(|path| FileHandle::from_path(path).read_bytes());
    match read {
        Some(Ok(bytes)) => file.file.data = Some(files::base64(&bytes)),
        Some(Err(_)) | None if file.is_unread() => return true,
        Some(Err(_)) | None => lost.push(file.file.name.clone()),
    }
    file.file.data.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_are_read_from_what_can_not_be_read() {
        let data = "QUJD".repeat(500_000);
        let file = format!(r#"{{"written":{{"text":"See \"it\"\nżółw","files":[{{"name":"a.png","data":"{data}"#);
        for (kept, words) in [
            (Value::from(file), "See \"it\"\nżółw"),
            (r#"{"written":{"text":"cut \u01"#.into(), "cut"),
            (r#"{"written":{"text":"cut \"#.into(), "cut"),
            (r#"{"window":"old"#.into(), ""),
            (r#"{"written":{"text":"one"},"unsent":[{"written":{"text":" two "}}],"text":""}"#.into(), "one\n\ntwo"),
            ("plain words".into(), "plain words"),
            (json!({ "text": "not in a text" }), "not in a text"),
            (json!(7), ""),
        ] {
            assert_eq!(words_in(&kept), words);
        }
    }
}
