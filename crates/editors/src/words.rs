//! What somebody was typing in a page and that is in no change yet, such as in a cell that is open. A page sends it about
//! half a second after it changed (`web/words.ts`), and the window has a copy of it. When the page or the window is gone
//! before it was taken in, it stands above the file, to be copied. Nobody can put it back by itself: the cell may have moved.

use std::collections::BTreeMap;

use look::{space, text};
use rune::{El, Tx, col, row};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{EditorsHost, State};

type Place = (String, String);

/// The name under which the window keeps what [`to_keep`] gives.
pub const OPEN: &str = "editors-open";

/// So many letters are shown of the words, and of what they were typed in. All of the words are copied.
const SHOWN: usize = 160;
const PLACE: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    /// What it was typed in, such as "cell B4".
    #[serde(rename = "where")]
    pub place: String,
    pub text: String,
}

/// Words whose page is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub directory: String,
    pub path: String,
    #[serde(flatten)]
    pub words: Words,
}

impl Found {
    fn is_of(&self, directory: &str, path: &str) -> bool {
        self.directory == directory && self.path == path
    }
}

/// What is open in the pages now.
pub(crate) fn typed(state: &State) -> BTreeMap<Place, Vec<Words>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let parts = state.parts.iter().filter_map(|(place, part)| Some((place, part.page.as_ref()?)));
        let pages = state.pages.iter().chain(parts).map(|(place, page)| (place.clone(), page.words()));
        pages.filter(|(_, words)| !words.is_empty()).collect()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = state;
        BTreeMap::new()
    }
}

/// `words` of the file at `place` belong to nobody any more.
pub(crate) fn found(state: &mut State, place: &Place, words: Vec<Words>) {
    for words in words {
        let one = Found { directory: place.0.clone(), path: place.1.clone(), words };
        if !state.found.contains(&one) {
            state.found.push(one);
        }
    }
}

/// All of it, for the next window. A page that finished in time has nothing open any more.
pub fn to_keep(state: &State) -> Value {
    let typed = typed(state).into_iter().flat_map(|((directory, path), all)| {
        all.into_iter().map(move |words| Found { directory: directory.clone(), path: path.clone(), words })
    });
    json!(state.found.iter().cloned().chain(typed).collect::<Vec<_>>())
}

/// Takes in what an earlier window left.
pub(crate) fn take_in<H: EditorsHost>(s: &mut H, all: Vec<Found>) {
    let known = s.editors().found.len();
    for Found { directory, path, words } in all {
        found(s.editors_mut(), &(directory, path), vec![words]);
    }
    let mut names: Vec<&str> = s.editors().found[known..].iter().map(|one| &*one.path).collect();
    names.dedup();
    if !names.is_empty() {
        let names = names.join(", ");
        s.say(format!(
            "You were in the middle of writing something. It stands above the file when you open it, also under \"+\" on the \
             display: {names}"
        ));
    }
}

/// The first `most` letters.
fn begin(text: &str, most: usize) -> String {
    let mut letters = text.chars();
    let mut begins: String = letters.by_ref().take(most).collect();
    if letters.next().is_some() {
        begins.push('…');
    }
    begins
}

/// The files in `directory` that something is left of and that aren't open. Such a file may be gone, so that nothing else
/// leads to it.
pub fn left(state: &State, directory: &str) -> Vec<String> {
    let of = state.found.iter().filter(|one| one.directory == directory && !state.is_open(directory, &one.path));
    let mut paths: Vec<String> = of.map(|one| one.path.clone()).collect();
    paths.sort();
    paths.dedup();
    paths
}

/// What stands above the file: the first words that are left of it.
pub(crate) fn bar<H: EditorsHost>(s: &H, directory: &str, path: &str) -> Option<El> {
    let look = s.look();
    let one = s.editors().found.iter().find(|one| one.is_of(directory, path))?.clone();
    let name = path.rsplit('/').next().unwrap_or(path);
    let (begins, place) = (begin(&one.words.text, SHOWN), begin(&one.words.place, PLACE));
    let says = format!(
        "This was open in {} of {name} and may not be in the file: {}",
        look::unseen::spelled(&place),
        look::unseen::spelled(&begins)
    );
    let says = rune::text(says).font(text::BODY).color(look.text).wrap_anywhere().w_full();
    let copies = one.words.text.clone();
    let copy = look::button(look, &format!("words-copy-{path}"), "Copy").fill(look.selected);
    let copy = copy.on_press(move |_: &mut H, tx: &mut Tx| tx.copy(copies.clone()));
    let forget = look::button(look, &format!("words-forget-{path}"), "Forget it").fill(look.selected);
    let forget = forget.on_press(move |s: &mut H, _: &mut Tx| {
        let found = &mut s.editors_mut().found;
        found.iter().position(|known| *known == one).map(|at| found.remove(at));
    });
    let buttons = row().shrink_by(0.0).gap(space::S).child(copy).child(forget);
    let bar = row().flex_wrap().w_full().items_center().gap(space::S).px(space::L).py(space::S).fill(look.raised);
    let bar = bar.role("alert").child(col().grow(1.0).min_w(260.0).child(says)).child(buttons);
    Some(col().key(format!("words-{path}")).w_full().shrink_by(0.0).child(bar).child(look::line_across(look)))
}
