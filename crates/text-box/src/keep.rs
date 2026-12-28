//! What stays when the window closes, also when it crashes: what was written and not sent, by session, and the drafts that
//! were put aside. A second window writes to the same place. The window merges what both keep, name by name, so each
//! draft has a name of its own there.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use rune::{FileHandle, Tx};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::draft::{Draft, Saved};
use crate::written::{Attached, Written};
use crate::{TextBoxHost, files};

/// The name that this crate keeps things under.
const PART: &str = "text-box";
/// Seconds from the last change until it is kept, and the most from the first one.
const AFTER: f64 = 1.0;
const AT_MOST: f64 = 10.0;
/// The most that the files of one draft may hold, in base64: every change writes all drafts to one file.
pub(crate) const MOST: usize = 2 << 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Kept {
    /// Put aside. A later one's name comes last.
    pub aside: BTreeMap<String, Written>,
    /// Not sent, by session.
    drafts: BTreeMap<String, Saved>,
}

/// What was kept. An error must not be taken for nothing: the next change would overwrite it.
pub(crate) fn kept<H: TextBoxHost>(s: &H) -> Result<Kept, String> {
    let read = |value: &serde_json::Value| serde_json::from_value(value.clone());
    let kept = s.kept(PART).map(read).transpose();
    kept.map(Option::unwrap_or_default).map_err(|why| format!("The drafts of an earlier window can't be read: {why}"))
}

pub(crate) fn change<H: TextBoxHost>(s: &mut H, change: impl FnOnce(&mut Kept)) -> Result<(), String> {
    let mut kept = kept(s)?;
    let before = kept.clone();
    change(&mut kept);
    if kept != before {
        s.keep(PART, json!(kept));
    }
    Ok(())
}

/// What has to be written.
#[derive(Default)]
pub(crate) struct Keeping {
    /// The drafts of the last window were taken in.
    restored: bool,
    changed: BTreeSet<String>,
    /// When the first of these changes came, and the last one.
    since: Option<(f64, f64)>,
    /// They can't be read, and it was said.
    broken: bool,
}

impl Keeping {
    /// The draft of `session` changed, or is gone.
    pub fn note(&mut self, session: &str) {
        self.changed.insert(session.to_owned());
    }
}

/// Keeps what changed a moment ago. Returns whether something is drawn that wasn't.
pub(crate) fn poll<H: TextBoxHost>(s: &mut H, tx: &mut Tx) -> bool {
    let restored = !std::mem::replace(&mut s.text_box_mut().keeping.restored, true) && restore(s);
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
    let drafts: Vec<(String, Option<Saved>)> = changed
        .into_iter()
        .map(|session| {
            let saved = state.drafts.get(&session).and_then(Draft::to_save).map(lighter);
            (session, saved)
        })
        .collect();
    let done = change(s, |kept| {
        for (session, saved) in drafts {
            match saved {
                Some(saved) => _ = kept.drafts.insert(session, saved),
                None => _ = kept.drafts.remove(&session),
            }
        }
    });
    if let Err(why) = done {
        // Once is enough: it would come back with every word that is typed.
        s.text_box_mut().keeping.broken = true;
        s.say(why);
    }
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

/// Takes in what an earlier window kept. Returns whether there was anything.
fn restore<H: TextBoxHost>(s: &mut H) -> bool {
    let kept = match kept(s) {
        Ok(kept) => kept,
        Err(why) => {
            s.text_box_mut().keeping.broken = true;
            s.say(why);
            return true;
        }
    };
    let any = !kept.drafts.is_empty();
    let mut lost = Vec::new();
    for (session, saved) in kept.drafts {
        let state = s.text_box_mut();
        let directory = saved.directory().to_owned();
        let draft = state.drafts.entry(session.clone()).or_insert_with(|| Draft::new(session.clone(), directory));
        draft.load(saved);
        draft.touched = false;
        for files in draft.all_files() {
            files.retain_mut(|file| fill(file, &mut lost));
        }
    }
    if !lost.is_empty() {
        let names = lost.join(", ");
        s.say(format!("These files of a draft couldn't be kept while the window was closed. Add them again: {names}"));
    }
    any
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
