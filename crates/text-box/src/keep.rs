//! What stays when the window closes, also when it crashes: what was written and not sent, by session, and the drafts that
//! were put aside.
//!
//! Several windows write to the same place, and what they keep is merged name by name. So each draft has a name that no
//! other window writes to, and is one text, because half of one and half of another make no draft. A window takes over
//! what windows that closed left behind, and leaves the drafts of open ones alone.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use rune::{FileHandle, Tx};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::draft::{Draft, Saved};
use crate::written::{Attached, Written};
use crate::{TextBoxHost, files, window};

/// The name that this crate keeps things under.
const PART: &str = "text-box";
/// Seconds from the last change until it is kept, and the most from the first one.
const AFTER: f64 = 1.0;
const AT_MOST: f64 = 10.0;
/// The most that the files of one draft may hold, in base64: every change writes all drafts to one file.
pub(crate) const MOST: usize = 2 << 20;

/// Every draft is JSON in a text. One that can't be read stays as it is: another version of this program may know it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Put aside. A later one's name comes last.
    aside: BTreeMap<String, Value>,
    /// Not sent, by session and window.
    drafts: BTreeMap<String, Value>,
    #[serde(flatten)]
    unknown: Map<String, Value>,
}

/// What was kept. An error must not be taken for nothing: the next change would overwrite it.
fn kept<H: TextBoxHost>(s: &H) -> Result<Kept, String> {
    let read = |value: &Value| serde_json::from_value(value.clone());
    let kept = s.kept(PART).map(read).transpose();
    kept.map(Option::unwrap_or_default).map_err(|why| format!("The drafts of an earlier window can't be read: {why}"))
}

fn change<H: TextBoxHost>(s: &mut H, change: impl FnOnce(&mut Kept)) -> Result<(), String> {
    let mut kept = kept(s)?;
    let before = kept.clone();
    change(&mut kept);
    if kept != before {
        s.keep(PART, json!(kept));
    }
    Ok(())
}

fn one<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    let text = value.as_str().ok_or("it isn't a text")?;
    serde_json::from_str(text).map_err(|why| why.to_string())
}

fn text(what: &impl Serialize) -> Value {
    serde_json::to_string(what).expect("all keys are text").into()
}

/// The drafts that were put aside, by name, and how many of them can't be read.
pub(crate) fn aside<H: TextBoxHost>(s: &H) -> Result<(BTreeMap<String, Written>, usize), String> {
    let all = kept(s)?.aside;
    let count = all.len();
    let read: BTreeMap<_, _> = all.into_iter().filter_map(|(name, value)| Some((name, one(&value).ok()?))).collect();
    let broken = count - read.len();
    Ok((read, broken))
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

/// Takes the draft `name` out of those that were put aside. It may be gone already.
pub(crate) fn take_aside<H: TextBoxHost>(s: &mut H, name: &str) -> Result<Option<Written>, String> {
    let Some(value) = kept(s)?.aside.remove(name) else { return Ok(None) };
    let written = one(&value)?;
    change(s, |kept| _ = kept.aside.remove(name))?;
    Ok(Some(written))
}

/// What has to be written.
pub(crate) struct Keeping {
    /// The name of this window, and how to find out whether another is open.
    pub window: String,
    pub is_open: fn(&str) -> bool,
    /// The drafts of the last window were taken in.
    restored: bool,
    changed: BTreeSet<String>,
    /// When the first of these changes came, and the last one.
    since: Option<(f64, f64)>,
    /// They can't be read, and it was said.
    broken: bool,
}

impl Default for Keeping {
    fn default() -> Keeping {
        Keeping {
            window: window::this(),
            is_open: window::is_open,
            restored: false,
            changed: BTreeSet::new(),
            since: None,
            broken: false,
        }
    }
}

impl Keeping {
    /// The draft of `session` changed, or is gone.
    pub fn note(&mut self, session: &str) {
        self.changed.insert(session.to_owned());
    }
}

/// Keeps what changed a moment ago. Returns whether something is drawn that wasn't.
pub(crate) fn poll<H: TextBoxHost>(s: &mut H, tx: &mut Tx) -> bool {
    let restored = restore(s);
    let now = s.clock();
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
    let due = (last + AFTER).min(first + AT_MOST);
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
    // What is kept from now on is this window's, and must not be taken for what another one left.
    restore(s);
    let state = s.text_box_mut();
    // One that changed since the last frame counts too.
    for draft in state.drafts.values_mut().filter(|draft| draft.touched) {
        draft.touched = false;
        state.keeping.note(&draft.session);
    }
    state.keeping.since = None;
    let changed = std::mem::take(&mut state.keeping.changed);
    if changed.is_empty() || state.keeping.broken {
        return;
    }
    for session in &changed {
        let begun = s.store().session(session).is_some();
        s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.begun |= begun);
    }
    let state = s.text_box_mut();
    let window = &state.keeping.window;
    let drafts: Vec<(String, Option<Value>)> = changed
        .into_iter()
        .map(|session| {
            let saved = state.drafts.get(&session).and_then(Draft::to_save).map(lighter);
            let saved = saved.map(|mut saved| {
                saved.window.clone_from(window);
                text(&saved)
            });
            (format!("{session} {window}"), saved)
        })
        .collect();
    let done = change(s, |kept| {
        for (name, saved) in drafts {
            match saved {
                Some(saved) => _ = kept.drafts.insert(name, saved),
                None => _ = kept.drafts.remove(&name),
            }
        }
    });
    if let Err(why) = done {
        // Once is enough: it would come back with every word that is typed.
        not_kept(s, &why);
    }
}

/// Nothing can be kept any more, because it would take the place of what can't be read.
fn not_kept<H: TextBoxHost>(s: &mut H, why: &str) {
    s.text_box_mut().keeping.broken = true;
    s.say(format!("{why}. They are left as they are, so what you write now is gone when the window closes."));
}

/// Without the content of large files. Those that came from this computer are read again from there.
fn lighter(mut saved: Saved) -> Saved {
    let mut room = MOST;
    for file in saved.all_files() {
        let size = file.file.data.as_ref().map_or(0, String::len);
        match room.checked_sub(size) {
            Some(left) => room = left,
            None => file.file.data = None,
        }
    }
    saved
}

/// Takes in what windows that closed left behind, once. Returns whether there was anything.
pub fn restore<H: TextBoxHost>(s: &mut H) -> bool {
    if std::mem::replace(&mut s.text_box_mut().keeping.restored, true) {
        return false;
    }
    let kept = match kept(s) {
        Ok(kept) => kept,
        Err(why) => {
            not_kept(s, &why);
            return true;
        }
    };
    let keeping = &s.text_box().keeping;
    let of_others = |value: &Value| {
        // Even one that can't be read otherwise tells whose it is.
        let whose = one::<Value>(value).ok();
        let whose = whose.as_ref().and_then(|draft| draft["window"].as_str());
        whose.is_some_and(|whose| whose != keeping.window && (keeping.is_open)(whose))
    };
    let mut left = kept.drafts;
    left.retain(|_, value| !of_others(value));
    if left.is_empty() {
        return false;
    }
    let (mut lost, mut broken, mut taken) = (Vec::new(), Vec::new(), Vec::new());
    for (name, value) in left {
        let saved: Saved = match one(&value) {
            Ok(saved) => saved,
            Err(why) => {
                broken.push(why);
                continue;
            }
        };
        let session = saved.session.clone();
        let state = s.text_box_mut();
        state.keeping.note(&session);
        let directory = saved.directory().to_owned();
        let draft = state.drafts.entry(session.clone()).or_insert_with(|| Draft::new(session.clone(), directory));
        draft.load(saved);
        for files in draft.all_files() {
            files.retain_mut(|file| fill(file, &mut lost));
        }
        // The harness may have told already what it has.
        let has = s.store().talk(&session).map(crate::ids_of).unwrap_or_default();
        let has: Vec<&str> = has.iter().map(String::as_str).collect();
        s.text_box_mut().draft_mut(&session).expect("just made").arrived(&has);
        taken.push(name);
    }
    // They are this window's now. The next one to open must see that, and they must never be there twice.
    if let Err(why) = change(s, |kept| kept.drafts.retain(|name, _| !taken.contains(name))) {
        not_kept(s, &why);
    }
    save(s);
    let mut says = Vec::new();
    if let Some(why) = broken.first() {
        let count = if broken.len() == 1 { "A draft".to_owned() } else { format!("{} drafts", broken.len()) };
        says.push(format!("{count} of an earlier window can't be read and is left as it is ({why})."));
    }
    if !lost.is_empty() {
        let names = lost.join(", ");
        says.push(format!(
            "These files of a draft couldn't be kept while the window was closed. Add them again: {names}"
        ));
    }
    if !says.is_empty() {
        s.say(says.join(" "));
    }
    true
}

/// Reads a file again that was kept by its path only. Returns whether it is here.
fn fill(file: &mut Attached, lost: &mut Vec<String>) -> bool {
    if file.file.data.is_some() {
        return true;
    }
    // Before the first frame nobody waits for it, and there are few that are this large.
    let read = file.path.as_ref().map(|path| FileHandle::from_path(path).read_bytes());
    match read {
        Some(Ok(bytes)) => file.file.data = Some(files::base64(&bytes)),
        Some(Err(_)) | None => lost.push(file.file.name.clone()),
    }
    file.file.data.is_some()
}
