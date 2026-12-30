//! What somebody was typing in a page and that is in no change yet, such as in a cell that is open. A page sends it about
//! half a second after it changed (`web/words.ts`), and the window has a copy of it. When the page or the window is gone
//! before it was taken in, it stands above the file, to be copied. Nobody can put it back by itself: the cell may have moved.

use std::collections::BTreeMap;

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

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
/// Fewer letters are in a file by chance, so it isn't searched for them.
const FEWEST: usize = 4;
/// A larger file isn't searched either. The user reads for themselves then.
#[cfg(not(target_arch = "wasm32"))]
const LARGEST: u64 = 16 << 20;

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
    /// How often they were in the file already while they were typed.
    #[serde(default)]
    was: usize,
}

impl Found {
    /// `text` is the file as the window has it, if it does. What is on the disk can be older, so [`Self::with_disk`] looks
    /// there as well.
    pub(crate) fn new(place: &Place, words: Words, text: Option<&str>) -> Found {
        let was = text.map_or(0, |text| times(&words.text, text));
        Found { directory: place.0.clone(), path: place.1.clone(), words, was }
    }

    /// Reads the file, so not while drawing.
    pub(crate) fn with_disk(mut self) -> Found {
        self.was = self.was.max(self.on_disk());
        self
    }

    fn on_disk(&self) -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let file = Path::new(&self.directory).join(&self.path);
            let is_small = std::fs::metadata(&file).is_ok_and(|about| about.is_file() && about.len() <= LARGEST);
            if is_small && !crate::leads_out(&self.directory, &self.path) {
                return std::fs::read_to_string(&file).map_or(0, |text| times(&self.words.text, &text));
            }
        }
        0
    }

    /// Whether they were taken in just before the end: they are in the file once more than while they were typed.
    fn is_in(&self, state: &State) -> bool {
        let here = state.file(&self.directory, &self.path).map_or(0, |file| times(&self.words.text, file.text()));
        here.max(self.on_disk()) > self.was
    }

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

/// How often `words` are in the text of a file, however it writes them.
fn times(words: &str, text: &str) -> usize {
    let words = words.trim();
    if words.chars().count() < FEWEST {
        return 0;
    }
    let json = json!(words).to_string();
    let html = words.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let ways = [words, json.trim_matches('"'), &html, &words.replace('"', "\"\"")];
    ways.into_iter().map(|way| text.matches(way).count()).max().unwrap_or(0)
}

/// `words` of the file at `place` belong to nobody any more.
#[cfg(not(target_arch = "wasm32"))]
pub fn found(state: &mut State, place: &Place, words: Vec<Words>) {
    let text = state.files.get(place).map(|file| file.text());
    let all: Vec<_> = words.into_iter().map(|words| Found::new(place, words, text)).collect();
    all.into_iter().for_each(|one| add(state, one));
}

/// The file at `from` is at `to` in the same folder now, and what is left of it goes along. That of its page may only come
/// later, when the page is closed.
pub fn moved(state: &mut State, from: &Place, to: &str) {
    state.found.iter_mut().filter(|one| one.is_of(&from.0, &from.1)).for_each(|one| one.path = to.to_owned());
    state.moved.insert(from.clone(), to.to_owned());
}

fn add(state: &mut State, mut one: Found) {
    if let Some(to) = state.moved.get(&(one.directory.clone(), one.path.clone())) {
        one.path.clone_from(to);
    }
    let is_known = |known: &Found| known.is_of(&one.directory, &one.path) && known.words == one.words;
    if !state.found.iter().any(is_known) {
        state.found.push(one);
    }
}

/// All of it, for the next window. A page that finished in time has nothing open any more.
pub fn to_keep(state: &State) -> Value {
    let typed = typed(state).into_iter().flat_map(|(place, all)| {
        let text = state.files.get(&place).map(|file| file.text());
        all.into_iter().map(move |words| Found::new(&place, words, text).with_disk())
    });
    json!(state.found.iter().cloned().chain(typed).collect::<Vec<_>>())
}

/// Takes in what an earlier window left. [`settle`] says what there is, once the files are here too.
pub(crate) fn take_in(state: &mut State, all: Vec<Found>) {
    let known = state.found.len();
    all.into_iter().for_each(|one| add(state, one));
    state.unsettled |= state.found.len() > known;
}

/// Compares what was taken in with the files. A crash can come right after the user finished: then nothing is lost, and
/// nothing is said.
pub(crate) fn settle<H: EditorsHost>(s: &mut H) {
    if !std::mem::take(&mut s.editors_mut().unsettled) {
        return;
    }
    let found = std::mem::take(&mut s.editors_mut().found);
    let left: Vec<Found> = found.into_iter().filter(|one| !one.is_in(s.editors())).collect();
    let mut names: Vec<&str> = left.iter().map(|one| &*one.path).collect();
    names.dedup();
    let names = names.join(", ");
    s.editors_mut().found = left;
    if !names.is_empty() {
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
    let (begins, place, name) = (begin(&one.words.text, SHOWN), begin(&one.words.place, PLACE), begin(name, PLACE));
    let says = format!(
        "This was open in {} of {} and may not be in the file: {}",
        look::unseen::spelled(&place),
        look::unseen::spelled(&name),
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
