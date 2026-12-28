//! Drafts that were put aside. They are for the whole app, stay when the window closes, and can go into any
//! conversation.

use rune::Tx;

use crate::keep::{self, MOST};
use crate::menu::{self, Does, Kind, Row, first_line};
use crate::written::Written;
use crate::{TextBoxHost, ready};

pub(crate) fn add_rows<H: TextBoxHost>(s: &H, session: &str) -> Vec<Row> {
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    let mut rows = vec![Row::new("files", "Files…", "Or drop them here, or paste them", Does::PickFiles)];
    if !draft.box_is_empty() {
        let row = Row::new("put", "Put this draft aside", "", Does::PutAside);
        rows.push(Row { tag: crate::keyboard::ASIDE.shown(), ..row });
    }
    if !crate::commands::messages(s, session).is_empty() {
        rows.push(Row { tag: "↑".into(), ..Row::new("earlier", "Earlier messages", "", Does::Menu(Kind::Earlier)) });
    }
    // One that can't be read is said when the list opens.
    let count = keep::kept(s).map_or(1, |kept| kept.aside.len());
    if count > 0 {
        rows.push(Row::new("aside", "Drafts put aside", count.to_string(), Does::Menu(Kind::Aside)));
    }
    rows
}

pub(crate) fn rows<H: TextBoxHost>(s: &H, words: &str) -> Vec<Row> {
    let search = words.to_lowercase();
    let kept = match keep::kept(s) {
        Ok(kept) => kept,
        Err(why) => return vec![Row { warns: true, ..Row::note("broken", "They can't be read", why) }],
    };
    let found = kept.aside.into_iter().rev().filter(|(_, written)| written.text.to_lowercase().contains(&search));
    let row = |(name, written): (String, Written)| {
        let files = match written.files.len() {
            0 => String::new(),
            1 => written.files[0].name.clone(),
            count => format!("{count} files"),
        };
        Row { tag: files, ..Row::new(name.clone(), first_line(&written.text), "", Does::BringBack(name)) }
    };
    found.map(row).collect()
}

/// Puts what is in the text box of `session` aside.
pub(crate) fn put<H: TextBoxHost>(s: &mut H, session: &str) {
    if !ready(s, session) {
        return;
    }
    let written = s.text_box().draft(session).expect("it is ready").written();
    if written.is_empty() {
        return;
    }
    let size: usize = written.files.iter().filter_map(|file| file.data.as_ref()).map(String::len).sum();
    if size > MOST {
        return s.say("The files are too large to be put aside. Take them off first.".into());
    }
    let now = s.now();
    let kept = keep::change(s, |kept| {
        // Two can be put aside within a moment.
        let mut names = (0..).map(|nth: u32| format!("{now:013}-{nth:03}"));
        let name = names.find(|name| !kept.aside.contains_key(name)).expect("numbers don't run out");
        kept.aside.insert(name, written);
    });
    match kept {
        Ok(()) => _ = s.text_box_mut().draft_mut(session).expect("it is ready").take(),
        Err(why) => s.say(why),
    }
}

/// Puts the draft `name` back into the text box. What is there makes room.
pub(crate) fn bring_back<H: TextBoxHost>(s: &mut H, session: &str, name: &str) {
    if !ready(s, session) {
        return;
    }
    let mut back = None;
    if let Err(why) = keep::change(s, |kept| back = kept.aside.remove(name)) {
        return s.say(why);
    }
    // Another text box may have taken it since the list was drawn.
    if let Some(back) = back {
        let draft = s.text_box_mut().draft_mut(session).expect("it is ready");
        draft.bring(back).expect("it is ready");
    }
}

/// Ctrl+S: puts the draft aside. In an empty text box it brings back the only one, or lists them.
pub(crate) fn toggle<H: TextBoxHost>(s: &mut H, session: &str, tx: &mut Tx) {
    if !ready(s, session) {
        return;
    }
    if !s.text_box().draft(session).expect("it is ready").box_is_empty() {
        return put(s, session);
    }
    let names: Option<Vec<String>> = keep::kept(s).ok().map(|kept| kept.aside.into_keys().collect());
    match names.as_deref() {
        Some([]) => {}
        Some([only]) => bring_back(s, session, only),
        _ => menu::open(s, session, Kind::Aside, tx),
    }
}
