//! Copies of what the user typed and no file has, for the next window when this one crashes. The window writes them
//! (`crates/app/src/crash.rs`), and this says what changed. When the window closes as it should, [`crate::to_keep`] has the
//! same.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::comment::Words;
use crate::files::{Id, Left};
use crate::shared::Unsaved;
use crate::{DisplayHost, Kept};

/// Makes the copy. It can be large, so whoever writes it calls this away from drawing.
pub type Make = Box<dyn FnOnce() -> Value + Send>;

const COMMENTS: &str = "comments";

/// What the window has a copy of.
#[derive(Default)]
pub struct Copies {
    files: HashMap<Id, Arc<Vec<Unsaved>>>,
    comments: Arc<Vec<Words>>,
}

/// What a [`Make`] makes: one of the two.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Copy {
    #[serde(default)]
    unsaved: Vec<Left>,
    #[serde(default)]
    comments: Vec<Words>,
}

/// Whether [`changed`] may have something: something isn't saved, or a copy is there.
pub fn waits<H: DisplayHost>(s: &H) -> bool {
    let state = s.display();
    let copies = &state.copies;
    let is_kept = !copies.files.is_empty() || !copies.comments.is_empty();
    is_kept || !state.comments.is_empty() || state.files.unsaved().next().is_some()
}

/// What changed since this was last asked, by names that stay the same. `None`: it is saved, so the copy can go.
pub fn changed<H: DisplayHost>(s: &mut H) -> Vec<(String, Option<Make>)> {
    let state = s.display_mut();
    let (copies, files) = (&mut state.copies, &state.files);
    let mut changed: Vec<(String, Option<Make>)> = Vec::new();
    let name = |(directory, path): &Id| format!("file {directory}\0{path}");
    copies.files.retain(|id, _| {
        let stays = files.unsaved().any(|(one, _)| one == id);
        changed.extend((!stays).then(|| (name(id), None)));
        stays
    });
    for (id, shared) in files.unsaved() {
        // Only looks, so that a large text is copied only when it changed.
        if copies.files.get(id).is_some_and(|known| shared.is_kept(known)) {
            continue;
        }
        let kept = Arc::new(shared.to_keep());
        copies.files.insert(id.clone(), kept.clone());
        let (directory, path) = id.clone();
        let make = move || {
            let left =
                |unsaved: &Unsaved| Left { directory: directory.clone(), path: path.clone(), unsaved: unsaved.clone() };
            json!({"unsaved": kept.iter().map(left).collect::<Vec<_>>()})
        };
        changed.push((name(id), Some(Box::new(make))));
    }
    let comments = state.comments.to_keep();
    if comments != *copies.comments {
        copies.comments = Arc::new(comments);
        let kept = copies.comments.clone();
        let make = (!kept.is_empty()).then(|| Box::new(move || json!({ "comments": *kept })) as Make);
        changed.push((COMMENTS.to_owned(), make));
    }
    changed
}

/// Takes in the copy of a window that crashed. `Err`: it can't be read.
pub fn take_over<H: DisplayHost>(s: &mut H, copy: Value) -> Result<(), String> {
    let Copy { unsaved, comments } = serde_json::from_value(copy).map_err(|why| why.to_string())?;
    crate::take_in(s, Kept { unsaved, comments, ..Kept::default() });
    Ok(())
}
