//! Drafts that were put aside. They are for the whole app, stay when the window closes, and can go into any
//! conversation.

use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::TextBoxHost;
use crate::menu::{self, Does, Kind, Row, first_line};
use crate::written::{Written, join};

/// The name that this crate keeps things under.
const PART: &str = "text-box";
/// The most that the files of one draft may hold, in base64: every change writes all drafts to a file.
const MOST: usize = 2 << 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The latest one first.
    aside: Vec<Written>,
}

/// What was kept. An error must not be taken for nothing: the next change would overwrite it.
fn kept<H: TextBoxHost>(s: &H) -> Result<Kept, String> {
    let read = |value: &serde_json::Value| serde_json::from_value(value.clone());
    let kept = s.kept(PART).map(read).transpose();
    kept.map(Option::unwrap_or_default).map_err(|why| format!("The drafts that were put aside can't be read: {why}"))
}

pub(crate) fn add_rows<H: TextBoxHost>(s: &H, session: &str) -> Vec<Row> {
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    let mut rows = vec![Row::new("files", "Files…", "Or drop them here, or paste them", Does::PickFiles)];
    if !draft.is_empty() {
        let row = Row::new("put", "Put this draft aside", "", Does::PutAside);
        rows.push(Row { tag: crate::keyboard::ASIDE.shown(), ..row });
    }
    if !crate::commands::messages(s, session).is_empty() {
        rows.push(Row { tag: "↑".into(), ..Row::new("earlier", "Earlier messages", "", Does::Menu(Kind::Earlier)) });
    }
    // One that can't be read is said when the list opens.
    let count = kept(s).map_or(1, |kept| kept.aside.len());
    if count > 0 {
        rows.push(Row::new("aside", "Drafts put aside", count.to_string(), Does::Menu(Kind::Aside)));
    }
    rows
}

pub(crate) fn rows<H: TextBoxHost>(s: &H, words: &str) -> Vec<Row> {
    let search = words.to_lowercase();
    let kept = match kept(s) {
        Ok(kept) => kept,
        Err(why) => return vec![Row { warns: true, ..Row::note("broken", "They can't be read", why) }],
    };
    let all = kept.aside.into_iter().enumerate();
    let found = all.filter(|(_, written)| written.text.to_lowercase().contains(&search));
    let row = |(at, written): (usize, Written)| {
        let files = match written.files.len() {
            0 => String::new(),
            1 => written.files[0].name.clone(),
            count => format!("{count} files"),
        };
        Row { tag: files, ..Row::new(at.to_string(), first_line(&written.text), "", Does::BringBack(at)) }
    };
    found.map(row).collect()
}

/// Puts what is in the text box of `session` aside.
pub(crate) fn put<H: TextBoxHost>(s: &mut H, session: &str) {
    let mut kept = match kept(s) {
        Ok(kept) => kept,
        Err(why) => return s.say(why),
    };
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    let size: usize = draft.files.iter().filter_map(|file| file.data.as_ref()).map(String::len).sum();
    if size > MOST {
        return s.say("The files are too large to be put aside. Take them off first.".into());
    }
    let written = draft.take();
    draft.problem = None;
    kept.aside.insert(0, written);
    s.keep(PART, json!(kept));
}

/// Puts the draft at `at` back into the text box, behind what is there.
pub(crate) fn bring_back<H: TextBoxHost>(s: &mut H, session: &str, at: usize) {
    let mut kept = match kept(s) {
        Ok(kept) => kept,
        Err(why) => return s.say(why),
    };
    // Another text box may have taken it since the list was drawn.
    if at >= kept.aside.len() {
        return;
    }
    let back = kept.aside.remove(at);
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    let here = draft.written();
    draft.set(join([here, back]));
    s.keep(PART, json!(kept));
}

/// Ctrl+S: puts the draft aside. In an empty text box it brings back the only one, or lists them.
pub(crate) fn toggle<H: TextBoxHost>(s: &mut H, session: &str, tx: &mut Tx) {
    let empty = s.text_box().draft(session).is_some_and(crate::Draft::is_empty);
    match kept(s) {
        _ if !empty => put(s, session),
        Ok(kept) if kept.aside.is_empty() => {}
        Ok(kept) if kept.aside.len() == 1 => bring_back(s, session, 0),
        _ => menu::open(s, session, Kind::Aside, tx),
    }
}
