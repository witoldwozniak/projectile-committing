//! What becomes of new files. Each starts in [`FOLDER`] and goes to the project's trash when its conversation has ended.
//! "Keep" moves it into the project before that. The display's plugin does all of it, because the files are where the
//! server is, also while no window is open (`team/config/canvas/trash.ts`).

use std::collections::BTreeMap;

use look::{space, text};
use rune::{El, Tx, col, row};
use serde::Deserialize;
use serde_json::{Value, json};
use types::agents::DisplayRefusal;
use types::{Command, Ticket, Time, Update};

use crate::new::FOLDER;
use crate::{EditorsHost, State};

/// How long a file may take to be saved before it is kept, in seconds.
const SAVES: f64 = 10.0;
const DAY: i64 = 24 * 60 * 60 * 1000;

type Place = (String, String);

#[derive(Default)]
pub struct Temporary {
    asked: BTreeMap<Ticket, Asked>,
    /// The files that are kept as soon as they are saved, on whose display, and until when that may take.
    waits: BTreeMap<Place, (String, f64)>,
    /// The trash that is shown under "+", of which session.
    trash: Option<(String, Vec<Trashed>)>,
}

enum Asked {
    Keep(Place),
    Trash { session: String },
    Back { session: String, directory: String, id: String },
}

/// A file in the trash (format/README.md, "The display").
#[derive(Clone, Deserialize)]
struct Trashed {
    id: String,
    path: String,
    /// When it is deleted.
    until: Time,
}

/// Whether `path` is a new file that goes to the trash one day.
pub fn is_new(path: &str) -> bool {
    path.strip_prefix(FOLDER).is_some_and(|rest| rest.starts_with('/'))
}

fn ask<H: EditorsHost>(s: &mut H, session: &str, directory: &str, method: &str, input: Value, asked: Asked) {
    let (session, directory, method) = (session.to_owned(), directory.to_owned(), method.to_owned());
    let ticket = s.send(Command::Display { session, directory, method, input });
    s.editors_mut().temporary.asked.insert(ticket, asked);
}

/// Moves the file into the project once all that the user did is in it. Its page finishes what is open, such as a cell.
fn keep<H: EditorsHost>(s: &mut H, session: &str, place: &Place, tx: &mut Tx) {
    let until = s.clock() + SAVES;
    let state = s.editors_mut();
    state.temporary.waits.insert(place.clone(), (session.to_owned(), until));
    finish(state, place, true);
    if let Some(file) = state.files.get_mut(place) {
        file.save();
    }
    crate::go(s, tx);
}

#[cfg_attr(target_arch = "wasm32", expect(unused_variables))]
fn finish(state: &State, place: &Place, finish: bool) {
    #[cfg(not(target_arch = "wasm32"))]
    state.page(place).into_iter().filter(|page| page.is_seen()).for_each(|page| page.ask_to_finish(finish));
}

/// Whether nothing of the user's is on its way to the file.
fn is_done(state: &State, place: &Place) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let page = state.page(place).filter(|page| page.is_seen());
        if page.is_some_and(|page| page.is_busy() != (false, true))
            || state.parts.get(place).is_some_and(|p| p.is_saving())
        {
            return false;
        }
    }
    state.files.get(place).is_none_or(|file| file.is_saved() && !file.is_saving())
}

/// Keeps what is saved by now.
pub fn poll<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    let now = s.clock();
    for (place, (session, until)) in s.editors().temporary.waits.clone() {
        let (directory, path) = &place;
        if !s.editors().is_open(directory, path) {
            s.editors_mut().temporary.waits.remove(&place);
        } else if is_done(s.editors(), &place) {
            s.editors_mut().temporary.waits.remove(&place);
            ask(s, &session, directory, "keep", json!({"session": session, "path": path}), Asked::Keep(place.clone()));
        } else if now >= until {
            s.editors_mut().temporary.waits.remove(&place);
            finish(s.editors(), &place, false);
            s.say(format!("{} isn't kept yet, because not all of it is saved. Try again once it is.", name(path)));
        } else {
            tx.wake_after(std::time::Duration::from_secs_f64(until - now));
        }
    }
}

/// Takes in what the plugin answered.
pub fn hear<H: EditorsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    if let Update::Connected = update {
        // No answer comes any more to what was asked before.
        for asked in std::mem::take(&mut s.editors_mut().temporary.asked).into_values() {
            if let Asked::Keep(place) = asked {
                finish(s.editors(), &place, false);
                s.say(format!(
                    "The connection broke while {} was kept. It may be in the project already.",
                    name(&place.1)
                ));
            }
        }
        return;
    }
    let Update::Display { ticket: Some(ticket), answer, .. } = update else { return };
    let Some(asked) = s.editors_mut().temporary.asked.remove(ticket) else { return };
    let answer = answer.as_ref().map_err(|refusal| match refusal {
        DisplayRefusal::NoPlugin => "this OpenCode server doesn't have the plugin of the display.",
        DisplayRefusal::Refused(why) | DisplayRefusal::Failed(why) => why,
    });
    let odd = |answer: &Value| format!("The display's plugin gave an answer that this window doesn't know: {answer}");
    match (asked, answer) {
        // Its tab has the new name by itself.
        (Asked::Keep(_), Ok(_)) => {}
        (Asked::Keep(place), Err(why)) => {
            finish(s.editors(), &place, false);
            s.say(format!("{} isn't kept: {why}", name(&place.1)));
        }
        (Asked::Trash { session }, Ok(answer)) => match Vec::deserialize(&answer["files"]) {
            Ok(files) => s.editors_mut().temporary.trash = Some((session, files)),
            Err(_) => s.say(odd(answer)),
        },
        (Asked::Trash { .. }, Err(why)) => s.say(format!("The trash can't be shown: {why}")),
        (Asked::Back { session, directory, id }, Ok(answer)) => {
            if let Some((_, files)) = &mut s.editors_mut().temporary.trash {
                files.retain(|file| file.id != id);
            }
            match answer["path"].as_str() {
                Some(path) => s.show_file(Some(&session), &directory, path, tx),
                None => s.say(odd(answer)),
            }
        }
        (Asked::Back { .. }, Err(why)) => s.say(format!("The file stays in the trash: {why}")),
    }
}

/// What stands above a new file.
pub fn bar<H: EditorsHost>(s: &H, session: &str, directory: &str, path: &str) -> El {
    let look = s.look();
    let words = "Temporary: it goes to the trash when this conversation ends.";
    let words = rune::text(words).font(text::SMALL).color(look.muted).grow(1.0).min_w(0.0);
    let place = (directory.to_owned(), path.to_owned());
    let temporary = &s.editors().temporary;
    let is_on_its_way = temporary.waits.contains_key(&place)
        || temporary.asked.values().any(|one| matches!(one, Asked::Keep(of) if *of == place));
    let (key, session) = (format!("keep-{directory}/{path}"), session.to_owned());
    let button = if is_on_its_way {
        // As high as the button, so that nothing below it moves.
        look::button(look, &key, "Keeping it…").disabled(true)
    } else {
        look::button(look, &key, "Keep").on_press(move |s: &mut H, tx: &mut Tx| keep(s, &session, &place, tx))
    };
    let bar = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .px(space::L)
        .py(space::XS)
        .fill(look.chat)
        .child(words)
        .child(button);
    col().key(format!("temporary-{directory}/{path}")).w_full().shrink_by(0.0).child(bar).child(look::line_across(look))
}

/// The button for "+" that shows the trash, and what is in it.
pub fn trash<H: EditorsHost>(s: &H, session: &str, directory: &str) -> Vec<El> {
    let look = s.look();
    let of = (session.to_owned(), directory.to_owned());
    let button = look::button(look, "trash", "Trash").on_press({
        let (session, directory) = of.clone();
        move |s: &mut H, _: &mut Tx| {
            let trash = &mut s.editors_mut().temporary.trash;
            if trash.take_if(|(shown, _)| *shown == session).is_none() {
                ask(s, &session, &directory, "trash", json!({}), Asked::Trash { session: session.clone() });
            }
        }
    });
    let Some((_, files)) = s.editors().temporary.trash.as_ref().filter(|(shown, _)| shown == session) else {
        return vec![button];
    };
    let now = s.now();
    let file = |file: &Trashed| {
        let days = ((file.until - now + DAY - 1) / DAY).max(1);
        let words = format!("{}, {days} {} left", name(&file.path), if days == 1 { "day" } else { "days" });
        let ((session, directory), id) = (of.clone(), file.id.clone());
        look::button(look, &format!("back-{id}"), &words).on_press(move |s: &mut H, _: &mut Tx| {
            let asked = Asked::Back { session: session.clone(), directory: directory.clone(), id: id.clone() };
            ask(s, &session, &directory, "back", json!({"session": session, "id": id}), asked);
        })
    };
    let words = if files.is_empty() { "The trash is empty" } else { "In the trash. Click one to take it back" };
    let words = rune::text(words).font(text::SMALL).color(look.muted);
    let files = row().w_full().flex_wrap().gap(space::XS).children(files.iter().map(file));
    vec![button, col().key("in-the-trash").w_full().gap(space::S).child(words).child(files)]
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
