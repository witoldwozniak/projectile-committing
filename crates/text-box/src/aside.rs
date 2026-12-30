//! Drafts that were put aside. They are for the whole app, stay when the window closes, and can go into any
//! conversation.

use rune::Tx;

use crate::keep::{self, Broken, MOST};
use crate::menu::{self, Does, Kind, Row, first_line};
use crate::written::Written;
use crate::{TextBoxHost, ready};

pub(crate) fn add_rows<H: TextBoxHost>(s: &H, session: &str) -> Vec<Row> {
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    let mut rows = vec![Row::new("files", "Files…", "Or drop them here, or paste them", Does::PickFiles)];
    if !draft.box_is_empty() {
        let row = Row::new("put", "Save this draft for later", "", Does::PutAside);
        rows.push(Row { tag: crate::keyboard::ASIDE.shown(), ..row });
    }
    if !crate::commands::messages(s, session).is_empty() {
        rows.push(Row { tag: "↑".into(), ..Row::new("earlier", "Earlier messages", "", Does::Menu(Kind::Earlier)) });
    }
    // One that can't be read is said when the list opens.
    let count = keep::aside(s).map_or(1, |aside| aside.len()) + keep::unreadable(s).len();
    if count > 0 {
        rows.push(Row::new("aside", "Saved drafts", count.to_string(), Does::Menu(Kind::Aside)));
    }
    rows
}

pub(crate) fn rows<H: TextBoxHost>(s: &H, words: &str) -> Vec<Row> {
    let search = words.to_lowercase();
    let aside = match keep::aside(s) {
        Ok(aside) => aside,
        Err(why) => return vec![Row { warns: true, ..Row::note("broken", "They can't be read", why) }],
    };
    let found = aside.into_iter().rev().filter(|(_, written)| written.text.to_lowercase().contains(&search));
    let row = |(name, written): (String, Written)| {
        let files = match written.files.len() {
            0 => String::new(),
            1 => written.files[0].name.clone(),
            count => format!("{count} files"),
        };
        Row { tag: files, ..Row::new(name.clone(), first_line(&written.text), "", Does::BringBack(name)) }
    };
    let broken = keep::unreadable(s).into_iter().filter(|(_, words)| words.to_lowercase().contains(&search));
    let broken = broken.map(|(broken, words)| {
        let says = if words.is_empty() { "Nothing in it can be read".into() } else { first_line(&words) };
        let does = Does::Menu(Kind::Broken(broken.clone()));
        Row { warns: true, ..Row::new(format!("broken-{}", broken.name), "Can't be read", says, does) }
    });
    found.map(row).chain(broken).collect()
}

/// What can be done with a draft that can't be read.
pub(crate) fn broken_rows<H: TextBoxHost>(s: &H, broken: &Broken) -> Vec<Row> {
    // Another window may have thrown it away.
    let Some((_, words)) = keep::unreadable(s).into_iter().find(|(one, _)| one == broken) else { return Vec::new() };
    let away = "Another version of the app may be able to read it";
    let away = Row::new("away", "Discard it", away, Does::ThrowAway(broken.clone()));
    if words.is_empty() {
        return vec![away];
    }
    let write =
        Row::new("write", "Put its text here", "It stays in the list until you discard it", Does::Write(words.clone()));
    let shown =
        Row { head: Some("What can be read".into()), whole: true, lines: true, ..Row::note("words", words, "") };
    vec![write, away, shown]
}

pub(crate) fn throw_away<H: TextBoxHost>(s: &mut H, broken: &Broken) {
    if let Err(why) = keep::throw_away(s, broken) {
        s.say(why);
    }
}

/// Puts what is in the text box of `session` aside.
pub(crate) fn put<H: TextBoxHost>(s: &mut H, session: &str) {
    if !ready(s, session) {
        return;
    }
    let mut written = s.text_box().draft(session).expect("it is ready").written();
    if written.is_empty() {
        return;
    }
    if let Err(why) = keep::store(s, written.files.iter_mut()) {
        return s.say(why);
    }
    let mut stored: Vec<_> = written.files.iter().filter(|file| file.stored.0.is_some()).cloned().collect();
    keep::lighter(written.files.iter_mut().filter(|file| file.stored.0.is_some()));
    let size: usize = written.files.iter().filter_map(|file| file.data.as_ref()).map(String::len).sum();
    if size > MOST {
        return s.say("The files are too large to be saved with a draft. Remove them first.".into());
    }
    // Until the saved draft names them, another window that had the same pictures could have removed their files.
    match keep::put_aside(s, &written).and_then(|()| keep::store(s, stored.iter_mut())) {
        Ok(()) => _ = s.text_box_mut().draft_mut(session).expect("it is ready").take(),
        Err(why) => s.say(why),
    }
}

/// Puts the draft `name` back into the text box. What is there makes room.
pub(crate) fn bring_back<H: TextBoxHost>(s: &mut H, session: &str, name: &str) {
    if !ready(s, session) {
        return;
    }
    match keep::take_aside(s, name) {
        Ok(Some((back, lost))) => {
            let draft = s.text_box_mut().draft_mut(session).expect("it is ready");
            let stays = back.files.iter().any(crate::Attached::is_unread);
            draft.bring(back).expect("it is ready");
            if stays && let Err(why) = keep::drop_aside(s, session, name) {
                s.say(why);
            }
            if !lost.is_empty() {
                s.say(keep::missing(&lost));
            }
        }
        // Another text box took it since the list was drawn.
        Ok(None) => {}
        Err(why) => s.say(why),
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
    let names: Option<Vec<String>> = keep::aside(s).ok().map(|aside| aside.into_keys().collect());
    match names.as_deref().filter(|_| keep::unreadable(s).is_empty()) {
        Some([]) => {}
        Some([only]) => bring_back(s, session, only),
        _ => menu::open(s, session, Kind::Aside, tx),
    }
}
