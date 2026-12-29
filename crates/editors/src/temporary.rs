//! What becomes of new files. Each starts in [`FOLDER`] and goes to the project's trash when its conversation has ended.
//! "Keep" moves it into the project before that. The display's plugin does all of it, because the files are where the
//! server is, also while no window is open (`team/config/canvas/trash.ts`).

use std::collections::BTreeMap;
use std::time::Duration;

use host::Place;
use look::{space, text};
use rune::{El, Tx, col, row};
use serde::Deserialize;
use serde_json::{Value, json};
use types::agents::DisplayRefusal;
use types::{Command, Ticket, Time, Update};

use crate::new::FOLDER;
use crate::{EditorsHost, Stands, State};

/// How long a file may take to be saved before it is kept, in seconds.
const SAVES: f64 = 10.0;
/// How often the window looks into the trash, and how soon after a conversation has ended, in seconds.
const LOOKS: f64 = 10.0 * 60.0;
const SOON: f64 = 3.0;
/// How many names a notice has at most.
const NAMED: usize = 5;
const DAY: i64 = 24 * 60 * 60 * 1000;

/// The folder of a file, and its path there.
type At = (String, String);

#[derive(Default)]
pub struct Temporary {
    asked: BTreeMap<Ticket, Asked>,
    /// The files that are kept as soon as they are saved, on whose display, and until when that may take.
    waits: BTreeMap<At, (String, f64)>,
    /// The files that were moved, and how long their tabs may take to follow.
    moved: BTreeMap<At, f64>,
    /// The trash of each folder, as it was last asked for.
    trash: BTreeMap<String, Trash>,
    /// The session that has it open under "+".
    open: Option<String>,
    /// For which folder it was last asked for by itself, and when it is again.
    looks: Option<(String, f64)>,
}

enum Asked {
    /// `until`: how long its editor stays out of sight for it. `None`: it took longer, and the editor is back.
    Keep {
        place: At,
        until: Option<f64>,
    },
    /// The user wants to see it, or nobody asked.
    Trash {
        directory: String,
        wanted: bool,
    },
    Back {
        session: String,
        directory: String,
        id: String,
    },
}

/// The trash of a project (format/README.md, "The display").
#[derive(Deserialize)]
struct Trash {
    /// Where it is.
    folder: String,
    /// How many days a file stays there once the user knows of it.
    days: f64,
    files: Vec<Trashed>,
    /// The new files in this folder, whoever made them. No search finds them, because Git doesn't see them.
    new: Vec<New>,
}

#[derive(Deserialize)]
struct New {
    path: String,
    /// Which issue or report leads to it. It never goes to the trash then.
    linked: Option<String>,
}

#[derive(Deserialize)]
struct Trashed {
    id: String,
    path: String,
    /// When it is deleted. `None`: the user doesn't know of it yet.
    until: Option<Time>,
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

/// Whether the file is on its way into the project. Its editor isn't drawn then: what somebody typed now would go into the
/// old file.
pub fn is_moving(state: &State, place: &At) -> bool {
    let Temporary { waits, moved, asked, .. } = &state.temporary;
    waits.contains_key(place)
        || moved.contains_key(place)
        || asked.values().any(|one| matches!(one, Asked::Keep { place: of, until: Some(_) } if of == place))
}

/// Moves the file into the project once all that the user did is in it. Its page finishes what is open, such as a cell.
fn keep<H: EditorsHost>(s: &mut H, session: &str, place: &At, tx: &mut Tx) {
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
fn finish(state: &State, place: &At, finish: bool) {
    #[cfg(not(target_arch = "wasm32"))]
    state.page(place).into_iter().filter(|page| page.is_seen()).for_each(|page| page.ask_to_finish(finish));
}

/// Whether nothing of the user's is on its way to the file.
fn is_done(state: &State, place: &At) -> bool {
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

/// Looks from time to time what is in the trash of the project that is open, so that [`notice`] can tell of it.
fn look<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    let Place::Session(session) = s.place() else { return };
    let Some(directory) = s.store().session(&session).map(|session| session.directory.clone()) else { return };
    let now = s.clock();
    if let Some((of, at)) = &s.editors().temporary.looks
        && *of == directory
        && now < *at
    {
        return tx.wake_after(Duration::from_secs_f64(at - now));
    }
    s.editors_mut().temporary.looks = Some((directory.clone(), now + LOOKS));
    ask(s, &session, &directory, "trash", json!({}), Asked::Trash { directory: directory.clone(), wanted: false });
}

/// Whether it can't be saved without the user, who has to see its editor for that.
fn needs_the_user(state: &State, place: &At) -> bool {
    let stands = state.files.get(place).map(|file| file.stands());
    matches!(stands, Some(Stands::Unsaved(_) | Stands::Torn { .. } | Stands::Shut(_)))
}

/// Brings back the editors of files whose move takes too long.
fn come_back<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    let now = s.clock();
    let mut late = Vec::new();
    for asked in s.editors_mut().temporary.asked.values_mut() {
        let Asked::Keep { place, until } = asked else { continue };
        match *until {
            Some(at) if now >= at => {
                *until = None;
                late.push(place.clone());
            }
            Some(at) => tx.wake_after(Duration::from_secs_f64(at - now)),
            None => {}
        }
    }
    for place in late {
        finish(s.editors(), &place, false);
        s.say(format!(
            "Moving {} into the project takes long. You can go on in it. What you change is saved once that is answered.",
            name(&place.1)
        ));
    }
}

/// Nothing moves the file any more.
fn let_go(state: &mut State, place: &At) {
    finish(state, place, false);
    if let Some(file) = state.files.get_mut(place) {
        file.held = false;
    }
}

/// Keeps what is saved by now.
pub fn poll<H: EditorsHost>(s: &mut H, tx: &mut Tx) {
    look(s, tx);
    come_back(s, tx);
    let now = s.clock();
    let state = s.editors_mut();
    let mut moved = std::mem::take(&mut state.temporary.moved);
    moved.retain(|(directory, path), until| now < *until && state.is_open(directory, path));
    moved.values().for_each(|until| tx.wake_after(Duration::from_secs_f64(until - now)));
    state.temporary.moved = moved;
    for (place, (session, until)) in s.editors().temporary.waits.clone() {
        let (directory, path) = &place;
        if !s.editors().is_open(directory, path) {
            s.editors_mut().temporary.waits.remove(&place);
        } else if is_done(s.editors(), &place) {
            s.editors_mut().temporary.waits.remove(&place);
            let asked = Asked::Keep { place: place.clone(), until: Some(now + SAVES) };
            ask(s, &session, directory, "keep", json!({"session": session, "path": path}), asked);
            if let Some(file) = s.editors_mut().files.get_mut(&place) {
                file.held = true;
            }
        } else if now >= until || needs_the_user(s.editors(), &place) {
            s.editors_mut().temporary.waits.remove(&place);
            finish(s.editors(), &place, false);
            s.say(format!("{} isn't kept yet, because not all of it is saved. Try again once it is.", name(path)));
        } else {
            tx.wake_after(Duration::from_secs_f64(until - now));
        }
    }
}

/// Takes in what the plugin answered.
pub fn hear<H: EditorsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    let now = s.clock();
    let ended = match update {
        Update::Gone(_) => true,
        Update::Session(session) => session.archived.is_some(),
        _ => false,
    };
    if ended && let Some((_, at)) = &mut s.editors_mut().temporary.looks {
        // The plugin hears of it now too, and needs a moment.
        *at = at.min(now + SOON);
    }
    if let Update::Connected = update {
        s.editors_mut().temporary.looks = None;
        // No answer comes any more to what was asked before.
        for asked in std::mem::take(&mut s.editors_mut().temporary.asked).into_values() {
            if let Asked::Keep { place, .. } = asked {
                let_go(s.editors_mut(), &place);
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
        // Its tab gets the new name by itself.
        (Asked::Keep { place, .. }, Ok(_)) => {
            let state = s.editors_mut();
            // What was typed since it took long can't be written there any more. The user is told, and finds it under "+".
            state.files.get_mut(&place).into_iter().for_each(|file| file.held = false);
            state.temporary.moved.insert(place, now + SAVES);
        }
        (Asked::Keep { place, .. }, Err(why)) => {
            let_go(s.editors_mut(), &place);
            s.say(format!("{} isn't kept: {why}", name(&place.1)));
        }
        (Asked::Trash { directory, .. }, Ok(answer)) => match Trash::deserialize(answer) {
            Ok(trash) => drop(s.editors_mut().temporary.trash.insert(directory, trash)),
            Err(_) => s.say(odd(answer)),
        },
        // A server without the plugin says so on the display.
        (Asked::Trash { wanted: false, .. }, Err(_)) => {}
        (Asked::Trash { .. }, Err(why)) => s.say(format!("The trash can't be read: {why}")),
        (Asked::Back { session, directory, id }, Ok(answer)) => {
            if let Some(trash) = s.editors_mut().temporary.trash.get_mut(&directory) {
                trash.files.retain(|file| file.id != id);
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
    let is_on_its_way = is_moving(s.editors(), &place);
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

/// The button for "+" that shows the new files, and what is in the trash.
pub fn trash<H: EditorsHost>(s: &H, session: &str, directory: &str) -> Vec<El> {
    let look = s.look();
    let of = (session.to_owned(), directory.to_owned());
    let button = look::button(look, "trash", "Temporary files").on_press({
        let (session, directory) = of.clone();
        move |s: &mut H, _: &mut Tx| {
            if s.editors_mut().temporary.open.take_if(|open| *open == session).is_none() {
                s.editors_mut().temporary.open = Some(session.clone());
                let asked = Asked::Trash { directory: directory.clone(), wanted: true };
                ask(s, &session, &directory, "trash", json!({}), asked);
            }
        }
    });
    let temporary = &s.editors().temporary;
    let open = temporary.open.as_deref() == Some(session);
    let Some(Trash { files, new, .. }) = temporary.trash.get(directory).filter(|_| open) else {
        return vec![button];
    };
    let now = s.now();
    let file = |file: &Trashed| {
        let left = file.until.map(|until| {
            let days = ((until - now + DAY - 1) / DAY).max(1);
            format!(", {days} {} left", if days == 1 { "day" } else { "days" })
        });
        let words = format!("{}{}", name(&file.path), left.unwrap_or_default());
        let ((session, directory), id) = (of.clone(), file.id.clone());
        look::button(look, &format!("back-{id}"), &words).on_press(move |s: &mut H, _: &mut Tx| {
            let asked = Asked::Back { session: session.clone(), directory: directory.clone(), id: id.clone() };
            ask(s, &session, &directory, "back", json!({"session": session, "id": id}), asked);
        })
    };
    let fresh = |New { path, linked }: &New| {
        let ((session, directory), path) = (of.clone(), path.clone());
        let why = linked.as_ref().map(|by| format!(", linked from {by}")).unwrap_or_default();
        let button = look::button(look, &format!("open-{path}"), &format!("{}{why}", name(&path)));
        button.on_press(move |s: &mut H, tx: &mut Tx| s.show_file(Some(&session), &directory, &path, tx))
    };
    let part = |key: &str, words: &str, files: Vec<El>| {
        let words = rune::text(words.to_owned()).font(text::SMALL).color(look.muted);
        let files = row().w_full().flex_wrap().gap(space::XS).children(files);
        col().key(key.to_owned()).w_full().pt(space::XS).gap(space::S).child(words).child(files)
    };
    let new = (!new.is_empty()).then(|| part("not-kept", "New, and not kept yet", new.iter().map(fresh).collect()));
    let words = if files.is_empty() { "The trash is empty" } else { "In the trash. Click one to take it back" };
    let trash = part("in-the-trash", words, files.iter().map(file).collect());
    std::iter::once(button).chain(new).chain([trash]).collect()
}

/// Tells the user which files went to the trash since they last said that they know, where they are and for how long.
pub fn notice<H: EditorsHost>(s: &H, session: &str, directory: &str) -> Option<El> {
    let look = s.look();
    let trash = s.editors().temporary.trash.get(directory)?;
    let new: Vec<&Trashed> = trash.files.iter().filter(|file| file.until.is_none()).collect();
    if new.is_empty() {
        return None;
    }
    let mut names: Vec<_> = new.iter().take(NAMED).map(|file| name(&file.path).to_owned()).collect();
    names.extend((new.len() > NAMED).then(|| format!("{} more", new.len() - NAMED)));
    let they = if new.len() == 1 { "It stays" } else { "They stay" };
    let days = if trash.days == 1.0 { "a day".to_owned() } else { format!("{} days", trash.days) };
    let words = format!(
        "{} went to the trash, because the conversation ended. {they} in {} for {days} after you click OK. \"Temporary files\" under \
         \"+\" takes files back.",
        names.join(", "),
        trash.folder,
    );
    let words = rune::text(words).font(text::SMALL).color(look.text).wrap_anywhere().w_full();
    let ids: Vec<String> = new.iter().map(|file| file.id.clone()).collect();
    let (session, directory) = (session.to_owned(), directory.to_owned());
    let button = look::button(look, "trash-known", "OK").fill(look.selected).on_press(move |s: &mut H, _: &mut Tx| {
        let asked = Asked::Trash { directory: directory.clone(), wanted: true };
        ask(s, &session, &directory, "told", json!({"ids": ids}), asked);
    });
    let words = col().grow(1.0).min_w(0.0).child(words);
    let bar = row().w_full().items_center().gap(space::S).px(space::L).py(space::S).fill(look.raised);
    let bar = bar.role("status").child(words).child(row().shrink_by(0.0).child(button));
    Some(col().key("trashed").w_full().shrink_by(0.0).child(look::line_across(look)).child(bar))
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
