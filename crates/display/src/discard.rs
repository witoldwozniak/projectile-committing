//! The buttons at the heading of a changed file: "Open", and "Discard", which takes it back to the last commit. That asks first,
//! and what was there goes to the project's trash, from where "Undo" brings it back. The display's plugin does it
//! (`team/config/canvas/trash.ts`).

use look::{Look, size, space, text, unseen};
use rune::{El, Tx, row};
use serde_json::{Value, json};
use types::agents::{DisplayRefusal, Since};
use types::{Change, ChangeKind, Command, Item};

use crate::changes::Id;
use crate::{Asked, DisplayHost, filing, request};

/// What was asked of the plugin about a file of the changes.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// `was`: how it differed from the last commit.
    Discard {
        was: ChangeKind,
    },
    Undo,
}

#[derive(Default)]
pub struct Discards {
    /// The file that the user is asked about, in these changes.
    asks: Option<(Id, String)>,
    /// What was done last, or why it wasn't, by the folder.
    told: Option<(String, Told)>,
}

enum Told {
    /// What was done, and to which file. With the name of what was there in the trash, it can come back.
    Done {
        words: String,
        path: String,
        id: Option<String>,
    },
    Failed(String),
}

/// What stands at the end of the heading of `change`. `is_ours`: it is a file of the project's own repository.
pub fn buttons<H: DisplayHost>(s: &H, session: &str, id: &Id, change: &Change, is_ours: bool) -> El {
    let look: &Look = s.look();
    let Id::Since(_, since) = id else { return rune::el() };
    let path = &change.path;
    let shown = unseen::spelled(path);
    let button = |key: &str, words: &str, says: String| {
        look::button(look, &format!("{key}-{path}"), words).label(says).h(look.icon).fill(look.raised)
    };
    let was = change.change;
    let is_gone = was == ChangeKind::Deleted;
    let about = (id.clone(), path.clone());
    let session = session.to_owned();
    if s.display().discards.asks.as_ref() == Some(&about) {
        let is_new = was == ChangeKind::Added;
        let words = if is_new { "Throw it away?" } else { "Discard it?" };
        let yes = button("discard-yes", "Discard", format!("Discard {shown}")).fill(look.selected);
        let yes = yes.on_press(move |s: &mut H, _: &mut Tx| discard(s, &session, &about, was));
        let no = look::button(look, "discard-no", "Keep").label(format!("Keep {shown}")).h(look.icon).fill(look.raised);
        let no = no.on_press(|s: &mut H, _: &mut Tx| s.display_mut().discards.asks = None);
        let words = rune::text(words).font(text::SMALL).color(look.waits).truncate().min_w(0.0);
        return row().min_w(0.0).shrink().items_center().gap(space::S).child(words).child(yes).child(no);
    }
    let open = (!is_gone).then(|| {
        let (session, item) = (session.clone(), Item::File { path: path.clone(), lines: None });
        button("open", "Open", format!("Open {shown}")).on_press(move |s: &mut H, tx: &mut Tx| {
            crate::show(s, &session, item.clone(), host::Beside::Tab, tx);
        })
    });
    // Since the branch began, a change can be in a commit, and that isn't taken back.
    let discard = (is_ours && *since == Since::LastCommit).then(|| {
        if is_gone {
            return button("discard", "Bring back", format!("Bring back {shown}"))
                .on_press(move |s: &mut H, _: &mut Tx| discard(s, &session, &about, was));
        }
        button("discard", "Discard", format!("Discard what changed in {shown}")).on_press(
            move |s: &mut H, _: &mut Tx| {
                asks(s, &about.0, &about.1);
            },
        )
    });
    row().shrink_by(0.0).items_center().gap(space::XS).children(open).children(discard)
}

/// Asks the user before anything happens.
pub fn asks<H: DisplayHost>(s: &mut H, id: &Id, path: &str) {
    s.display_mut().discards.asks = Some((id.clone(), path.to_owned()));
}

fn discard<H: DisplayHost>(s: &mut H, session: &str, (id, path): &(Id, String), was: ChangeKind) {
    let discards = &mut s.display_mut().discards;
    (discards.asks, discards.told) = (None, None);
    // It would be neither in the file nor in the trash, and the editor would ask which of the two counts.
    if let Id::Since(directory, _) = id
        && filing::is_unsaved(s, directory, path)
    {
        let why = format!("{} isn't saved yet. Discard it once it is.", unseen::spelled(path));
        s.display_mut().discards.told = Some((directory.clone(), Told::Failed(why)));
        return;
    }
    ask(s, session, id, path, "discard", json!({ "path": path }), Ask::Discard { was });
}

fn ask<H: DisplayHost>(s: &mut H, session: &str, id: &Id, path: &str, method: &str, input: Value, about: Ask) {
    let Id::Since(directory, _) = id else { unreachable!("what an agent asks for isn't there yet") };
    let (session, directory, method) = (session.to_owned(), directory.clone(), method.to_owned());
    let command = Command::Display { session, directory, method, input };
    request(s, command, Asked::Discard(id.clone(), path.to_owned(), about));
}

/// The plugin answered.
pub fn answered<H: DisplayHost>(s: &mut H, id: &Id, path: &str, about: &Ask, answer: Result<&Value, String>) {
    let Id::Since(directory, _) = id else { unreachable!("nothing else was asked") };
    let told = match (answer, about) {
        (Ok(answer), Ask::Discard { was }) => {
            let shown = unseen::spelled(path);
            let words = match was {
                ChangeKind::Added => format!("{shown} went to the trash."),
                ChangeKind::Deleted => format!("{shown} is back, as in the last commit."),
                _ => format!("{shown} is as in the last commit again. What was there is in the trash."),
            };
            Some(Told::Done { words, path: path.to_owned(), id: answer["id"].as_str().map(str::to_owned) })
        }
        (Ok(_), Ask::Undo) => None,
        (Err(why), _) => Some(Told::Failed(why)),
    };
    let state = s.display_mut();
    state.discards.told = told.map(|told| (directory.clone(), told));
    // Also after a refusal: it may have changed since it was drawn.
    state.changes.stale(directory);
}

/// Why the plugin did nothing.
pub fn why(refusal: &DisplayRefusal) -> String {
    match refusal {
        DisplayRefusal::NoPlugin => "This can't be done now: a part of the app is missing. Start the app again.".into(),
        DisplayRefusal::Refused(why) | DisplayRefusal::Failed(why) => why.clone(),
    }
}

/// What was done last, above the changes.
pub fn told<H: DisplayHost>(s: &H, session: &str, id: &Id) -> Option<El> {
    let look: &Look = s.look();
    let Id::Since(directory, _) = id else { return None };
    let (_, told) = s.display().discards.told.as_ref().filter(|(folder, _)| folder == directory)?;
    let (words, color, undo) = match told {
        Told::Done { words, path, id } => (words.clone(), look.text, id.as_ref().zip(Some(path))),
        Told::Failed(why) => (why.clone(), look.failed, None),
    };
    let undo = undo.map(|(name, path)| {
        let (session, id, name, path) = (session.to_owned(), id.clone(), name.clone(), path.clone());
        look::button(look, "discard-undo", "Undo").h(look.icon).on_press(move |s: &mut H, _: &mut Tx| {
            s.display_mut().discards.told = None;
            ask(s, &session, &id, &path, "back", json!({ "session": session, "id": name }), Ask::Undo);
        })
    });
    let known = |s: &mut H, _: &mut Tx| s.display_mut().discards.told = None;
    Some(said(look, "discarded", words, color, undo, known))
}

/// A line that says what was done, with the way back, until the user knows.
pub fn said<S: 'static>(
    look: &Look,
    key: &str,
    words: String,
    color: rune::Color,
    undo: Option<El>,
    known: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let close = look::icon_button(look, &format!("{key}-known"), "Close", &rune_theme_opencode::icons::CLOSE);
    let words = rune::text(words).font(text::SMALL).color(color).wrap_anywhere().grow(1.0).min_w(0.0);
    let bar = row().key(key.to_owned()).role("status").w_full().shrink_by(0.0).items_center().gap(space::S);
    let bar = bar.px(space::M).py(space::XS).border_sides([0.0, 0.0, size::LINE, 0.0], look.line);
    bar.child(words).children(undo).child(close.on_press(known))
}
