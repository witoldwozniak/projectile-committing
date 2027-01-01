//! What was made in the project and can be opened again, such as a whiteboard. The display's plugin finds it and says what counts
//! (`team/config/canvas/recent.ts`). The window never waits for that: it shows what it knows, and asks again.

use std::collections::HashMap;
use std::time::Duration;

use look::{Kind, Look, space, text};
use rune::{El, TextEdit, Tx, col, row};
use rune_kit::TextInput;
use rune_theme_opencode::icons;
use serde::Deserialize;
use serde_json::{Value, json};
use types::agents::DisplayRefusal;
use types::{Command, Item, Time};

use crate::{Asked, DisplayHost, offers, request, shortcuts};

/// So many stand on the page. The others are behind "All".
const FEW: usize = 5;
/// So many rows are drawn of them. Whoever looks for an older one types its name.
const ROWS: usize = 100;
/// How soon it is asked again while the plugin still looks, in seconds.
const AGAIN: f64 = 1.0;

const ALL: &str = "recent-all";
const FIND: &str = "recent-find";

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct File {
    path: String,
    /// Without its folder and its ending.
    name: String,
    /// What the plugin calls it: a name in `team/config/canvas/kinds.json`.
    kind: String,
    /// When it was changed.
    changed: Time,
}

/// What the plugin says.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Listed {
    files: Vec<File>,
    /// It still looks.
    looking: bool,
    /// Not all of them are here.
    more: bool,
}

#[derive(Default)]
pub struct Recent {
    /// By the folder. What was found before stays there until the next answer.
    known: HashMap<String, Result<Listed, String>>,
    /// The session whose page is on screen, and when its folder is asked about again. `None`: when the page comes again.
    looks: Option<(String, Option<f64>)>,
    /// The session whose page shows all of them.
    all: Option<String>,
    /// What is looked for among them.
    words: TextEdit,
}

impl Recent {
    /// Something may have changed since.
    pub fn gap(&mut self) {
        self.looks = None;
    }

    /// As if the user had pressed "All" and typed `words`.
    pub(crate) fn shows_all(&mut self, session: &str, words: &str) {
        (self.all, self.words) = (Some(session.to_owned()), TextEdit::new(words));
    }

    fn closes(&mut self) {
        (self.all, self.words) = (None, TextEdit::default());
    }
}

/// Asks what there is when the page comes on screen, and for a folder that nothing is known of already before that, so that the
/// rows are there with the page and nothing moves under the pointer.
pub fn need<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    // The phone only reads, and its server doesn't pass this question on.
    if !s.writes() {
        return;
    }
    let (page, now) = (offers::offers(s), s.clock());
    let recent = &mut s.display_mut().recent;
    if recent.all.is_some() && recent.all != page {
        recent.closes();
    }
    if page.is_none() {
        recent.looks = None;
    }
    let Some(session) = page.clone().or_else(|| s.here()) else { return };
    // Before the display is known, nobody knows whether the plugin is there.
    if s.store().offline.is_some() || !s.display().canvases.is_current(&session) {
        return;
    }
    let Some(directory) = s.directory(&session) else { return };
    let state = s.display();
    if state.asked.values().any(|asked| *asked == Asked::Recent(directory.clone())) {
        return;
    }
    let known = state.recent.known.get(&directory);
    let is_due = match &state.recent.looks {
        Some((of, at)) if *of == session => match at {
            Some(at) if now < *at => {
                tx.wake_after(Duration::from_secs_f64(at - now));
                false
            }
            Some(_) => true,
            None => false,
        },
        _ => page.is_some() || known.is_none(),
    };
    if !is_due {
        return;
    }
    if page.is_some() {
        s.display_mut().recent.looks = Some((session.clone(), None));
    }
    let method = "recent".to_owned();
    let command = Command::Display { session, directory: directory.clone(), method, input: json!({}) };
    request(s, command, Asked::Recent(directory));
}

/// The plugin answered about `directory`.
pub fn answered<H: DisplayHost>(s: &mut H, directory: String, answer: &Result<Value, DisplayRefusal>) {
    let listed = match answer {
        Ok(answer) => Listed::deserialize(answer).map_err(|why| format!("The answer can't be read ({why}).")),
        Err(DisplayRefusal::NoPlugin) => Err("A part of the app is missing.".to_owned()),
        Err(DisplayRefusal::Refused(why) | DisplayRefusal::Failed(why)) => Err(why.clone()),
    };
    let again = s.clock() + AGAIN;
    let recent = &mut s.display_mut().recent;
    if let Ok(Listed { looking: true, .. }) = &listed {
        if let Some((_, at)) = &mut recent.looks {
            *at = Some(again);
        }
        // It has less than what was found before.
        if matches!(recent.known.get(&directory), Some(Ok(known)) if !known.files.is_empty()) {
            return;
        }
    }
    recent.known.insert(directory, listed);
}

/// How long ago that was, in a few words.
fn ago(now: Time, then: Time) -> String {
    const MINUTE: Time = 60_000;
    const HOUR: Time = 60 * MINUTE;
    const DAY: Time = 24 * HOUR;
    let past = (now - then).max(0);
    let many = |count: Time, one: &str| format!("{count} {one}{} ago", if count == 1 { "" } else { "s" });
    match past {
        ..MINUTE => "just now".to_owned(),
        MINUTE..HOUR => format!("{} min ago", past / MINUTE),
        HOUR..DAY => format!("{} h ago", past / HOUR),
        _ if past < 2 * DAY => "yesterday".to_owned(),
        _ if past < 60 * DAY => many(past / DAY, "day"),
        _ if past < 730 * DAY => many(past / (30 * DAY), "month"),
        _ => many(past / (365 * DAY), "year"),
    }
}

fn sign(kind: &str) -> Kind {
    match kind {
        "whiteboard" => Kind::Whiteboard,
        "sheet" => Kind::Sheet,
        "presentation" => Kind::Slides,
        "design" => Kind::Design,
        "3D build" => Kind::Build,
        "table of data" => Kind::Data,
        _ => Kind::Document,
    }
}

/// One of `files`. Where its sign and its name don't tell it from another one, its path does.
fn entry<H: DisplayHost>(s: &H, session: &str, file: &File, files: &[File]) -> El {
    let look: &Look = s.look();
    let is_like = |other: &&File| (&other.name, &other.kind) == (&file.name, &file.kind);
    let name = if files.iter().filter(is_like).nth(1).is_some() { &file.path } else { &file.name };
    // An agent may have chosen it, so letters that nobody sees are spelled out.
    let name = look::unseen::spelled(name);
    let when = ago(s.now(), file.changed);
    let says = format!("{name}, {}, changed {when}", file.kind);
    let key = format!("recent-{}", file.path);
    let when = rune::text(when).font(text::SMALL).color(look.muted).nowrap().shrink_by(0.0);
    let when = row().grow(1.0).shrink_by(0.0).child(rune::spacer()).child(when);
    let (session, path) = (session.to_owned(), file.path.clone());
    let entry = look::entry(look, &key, &says, sign(&file.kind).glyph(), &name, false).child(when);
    entry.on_press(move |s: &mut H, tx: &mut Tx| open(s, &session, &path, tx))
}

/// Opens the file. One that has a tab comes to the front, at whatever lines it is.
fn open<H: DisplayHost>(s: &mut H, session: &str, path: &str, tx: &mut Tx) {
    s.display_mut().recent.closes();
    let is = |item: &Item| matches!(item, Item::File { path: one, .. } if one == path);
    let canvas = s.display().canvases.get(session);
    let tab = canvas.and_then(|canvas| canvas.tabs().find(|tab| is(&tab.item)));
    let item = tab.map_or_else(|| Item::File { path: path.to_owned(), lines: None }, |tab| tab.item.clone());
    shortcuts::bring(s, session, item, tx);
}

/// The group on the page of what can be opened. `None`: there is nothing.
pub fn group<H: DisplayHost>(s: &H, session: &str) -> Option<El> {
    let look: &Look = s.look();
    let known = s.display().recent.known.get(&s.directory(session)?)?;
    let group = col().key("recent").role("group").label("Recent").w_full().child(look::entries_heading(look, "Recent"));
    let listed = match known {
        Ok(listed) => listed,
        Err(why) => {
            let words = format!("They couldn't be listed. They are in Files. {why}");
            let words = rune::text(words).font(text::SMALL).color(look.muted).wrap();
            return Some(group.child(row().w_full().px(space::S).child(words.grow(1.0).min_w(0.0))));
        }
    };
    if listed.files.is_empty() {
        return None;
    }
    let few = listed.files.iter().take(FEW).map(|file| entry(s, session, file, &listed.files));
    let all = (listed.files.len() > FEW || listed.more).then(|| {
        let session = session.to_owned();
        look::quiet_entry(look, ALL, "All recent files", "All").on_press(move |s: &mut H, tx: &mut Tx| {
            s.display_mut().recent.shows_all(&session, "");
            tx.focus_when_shown(FIND, false);
        })
    });
    Some(group.children(few).children(all))
}

/// Whether `file` has each of these words in its name, its folders or its kind.
fn fits(file: &File, words: &str) -> bool {
    let all = format!("{} {}", file.path, file.kind).to_lowercase();
    words.to_lowercase().split_whitespace().all(|word| all.contains(word))
}

/// All of them with a search, in place of the page. `None`: the page is there.
pub fn all<H: DisplayHost>(s: &H, session: &str) -> Option<El> {
    let look: &Look = s.look();
    let recent = &s.display().recent;
    recent.all.as_ref().filter(|of| *of == session)?;
    let listed = recent.known.get(&s.directory(session)?)?.as_ref().ok()?;
    let words = recent.words.text.trim();
    let found: Vec<&File> = listed.files.iter().filter(|file| fits(file, words)).collect();
    let button = look::icon_button(look, "recent-back", "Back", &icons::ARROW_LEFT).on_press(back::<H>);
    let first = found.first().map(|file| file.path.clone());
    let of = session.to_owned();
    let field = TextInput::new(&recent.words)
        .label("Find a recent file")
        .placeholder("Find a recent file")
        .width(None)
        .on_edit(|s: &mut H| &mut s.display_mut().recent.words)
        .on_submit(move |s: &mut H, tx: &mut Tx| {
            // Without words nobody has said which one.
            if let Some(path) = first.as_ref().filter(|_| !s.display().recent.words.text.trim().is_empty()) {
                open(s, &of, path, tx);
            }
        })
        .build(&look.kit())
        .key(FIND);
    let field =
        row().w_full().items_center().gap(space::XS).pb(space::S).child(button).child(field.grow(1.0).min_w(0.0));
    let rows = found.iter().take(ROWS).map(|file| entry(s, session, file, &listed.files));
    let note = if found.is_empty() {
        Some("No recent file is called that. Files has all of the project.")
    } else if found.len() > ROWS {
        Some("There are more. Type a part of the name.")
    } else if listed.more {
        Some("Not all are here. Files has all of the project.")
    } else {
        None
    };
    let note = note.map(|note| {
        let words = rune::text(note).role("status").font(text::SMALL).color(look.muted).wrap();
        row().w_full().px(space::S).py(space::S).child(words.grow(1.0).min_w(0.0))
    });
    let list =
        col().key("all-recent").role("group").label("Recent").w_full().child(field).children(rows).children(note);
    Some(list.on_escape(back::<H>))
}

/// To the page again, where the keyboard was.
fn back<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    s.display_mut().recent.closes();
    tx.focus_when_shown(ALL, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_said_in_a_few_words_how_long_ago_something_was() {
        const MINUTE: Time = 60_000;
        const DAY: Time = 24 * 60 * MINUTE;
        for (past, words) in [
            (-5 * MINUTE, "just now"),
            (59_999, "just now"),
            (MINUTE, "1 min ago"),
            (3 * 60 * MINUTE, "3 h ago"),
            (DAY, "yesterday"),
            (2 * DAY, "2 days ago"),
            (59 * DAY, "59 days ago"),
            (60 * DAY, "2 months ago"),
            (730 * DAY, "2 years ago"),
        ] {
            assert_eq!(ago(10_000 * DAY, 10_000 * DAY - past), words);
        }
    }

    /// The plugin and this name the kinds alike, and each has its own sign.
    #[test]
    fn every_kind_of_the_plugin_has_its_sign() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../team/config/canvas/kinds.json");
        let kinds: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut signs: Vec<Kind> = kinds.iter().map(|kind| sign(kind["name"].as_str().unwrap())).collect();
        signs.sort();
        assert_eq!(signs, Kind::ALL);
    }

    #[test]
    fn the_answer_of_the_plugin_is_read() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../format/display/recent.json");
        let example: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let listed = Listed::deserialize(&example["response"]["body"]["output"]).unwrap();
        let names: Vec<(&str, Kind)> = listed.files.iter().map(|file| (&*file.name, sign(&file.kind))).collect();
        assert_eq!(names, [("Harbor", Kind::Whiteboard), ("costs", Kind::Sheet)]);
        assert!(!listed.looking && !listed.more);
        assert!(example["request"]["path"].as_str().unwrap().contains("canvas/recent?"));
    }
}
