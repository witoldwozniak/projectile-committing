//! Another name for a conversation or a thread, written in the place of the old one.

use std::collections::HashMap;

use host::Place;
use look::{corner, space, text};
use rune::{Align, El, Key, TextEdit, Tx, row};
use types::{Command, Ticket, Update};

use crate::{ProjectsHost, general};

/// Where the name stands that turns into a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Channels,
    /// Above the chat.
    Heading,
}

#[derive(Default)]
pub struct State {
    now: Option<Renaming>,
    /// The names that are on their way to the server. They show already.
    sent: HashMap<String, Sent>,
}

struct Renaming {
    session: String,
    at: At,
    name: TextEdit,
    /// The key of the row that gets the keyboard back. `None`: the chat, which a click opened.
    from: Option<String>,
    /// Whether the user is at it. A name that the server refused only waits in its field.
    writing: bool,
}

struct Sent {
    ticket: Ticket,
    at: At,
    name: String,
    /// What the server called it then.
    before: String,
}

fn state<H: ProjectsHost>(s: &H) -> &State {
    &s.projects().rename
}

/// Turns the name of `session` into a field with all of it selected. One that the server doesn't have yet has no name.
pub fn begin<H: ProjectsHost>(s: &mut H, session: &str, at: At, from: Option<String>, tx: &mut Tx) {
    if s.store().session(session).is_none() {
        return;
    }
    keep(s);
    let mut name = TextEdit::new(name(s, session));
    name.set_selection(0, name.text.len());
    name.focused = true;
    s.projects_mut().rename.now = Some(Renaming { session: session.to_owned(), at, name, from, writing: true });
    tx.focus(key(at, session), false);
}

/// Whether the name of `session` is being changed there.
pub fn is_at<H: ProjectsHost>(s: &H, session: &str, at: At) -> bool {
    state(s).now.as_ref().is_some_and(|now| now.at == at && now.session == session)
}

/// Whether somebody writes a name in the list of channels. The list has to stay where it is as long: the field would go with
/// it, and the next letters into a message.
pub fn holds_the_list<H: ProjectsHost>(s: &H) -> bool {
    state(s).now.as_ref().is_some_and(|now| now.at == At::Channels && now.writing)
}

/// Before the user hides the list: what was written so far is the name.
pub fn ends_in_the_list<H: ProjectsHost>(s: &mut H) {
    if holds_the_list(s) {
        keep(s);
    }
}

/// What `session` is called, also while the server doesn't know it yet.
pub fn name<H: ProjectsHost>(s: &H, session: &str) -> String {
    let made = || match s.store().session(session) {
        Some(info) if general::makes_way(s, session) => general::until(s, info),
        _ => s.name(session),
    };
    state(s).sent.get(session).map_or_else(made, |sent| sent.name.clone())
}

/// What a name comes to: one line, without the sign that is drawn in front of it.
fn clean(written: &str) -> String {
    let line = written.split_whitespace().collect::<Vec<_>>().join(" ");
    line.trim_start_matches(['#', ' ']).to_owned()
}

/// Ends it and keeps what was written, if that is another name.
fn keep<H: ProjectsHost>(s: &mut H) {
    let Some(now) = s.projects_mut().rename.now.take() else { return };
    let Some(info) = s.store().session(&now.session) else { return };
    let (written, before) = (clean(&now.name.text), info.title.clone());
    if written.is_empty() || written == name(s, &now.session) {
        return;
    }
    let ticket = s.send(Command::Rename { session: now.session.clone(), title: written.clone() });
    s.projects_mut().rename.sent.insert(now.session, Sent { ticket, at: now.at, name: written, before });
}

/// Gives the keyboard back once the field is gone.
fn leave<H: ProjectsHost>(s: &mut H, now: (String, Option<String>), tx: &mut Tx) {
    match now {
        (_, Some(row)) => tx.focus(row, true),
        (session, None) => s.go(Place::Session(session), tx),
    }
}

fn ends<H: ProjectsHost>(s: &H) -> Option<(String, Option<String>)> {
    state(s).now.as_ref().map(|now| (now.session.clone(), now.from.clone()))
}

fn key(at: At, session: &str) -> String {
    match at {
        At::Channels => format!("rename-{session}"),
        At::Heading => format!("rename-heading-{session}"),
    }
}

/// The field in the place of the name.
pub fn field<H: ProjectsHost>(s: &H, session: &str, at: At) -> Option<El> {
    let look = s.look();
    let now = state(s).now.as_ref().filter(|now| now.at == at && now.session == session)?;
    let of = session.to_owned();
    let field = rune::text_input(&now.name, if at == At::Heading { text::HEADING } else { text::BODY })
        .key(key(at, session))
        .label("The new name")
        .color(look.text)
        .caret(look.text, look.accent)
        .grow(1.0)
        .min_w(0.0)
        .h(24.0)
        .align_y(Align::Center)
        .px(space::XS)
        .radius(corner::ROW)
        .fill(look.sunken)
        // A letter can be on its way while it ends, or another one begins.
        .on_edit_opt(move |s: &mut H| {
            s.projects_mut().rename.now.as_mut().filter(|now| now.session == of).map(|now| &mut now.name)
        })
        .on_submit(|s: &mut H, tx: &mut Tx| {
            let Some(now) = ends(s) else { return };
            keep(s);
            leave(s, now, tx);
        });
    // The words stay where they were. With a key it is still the same field when something before it goes, such as the button
    // for the channels once the window has room for them.
    let around = row().key("new-name").grow(1.0).min_w(0.0).ml(-space::XS).child(field);
    let around = around.on_key_preview(|s: &mut H, pressed, tx: &mut Tx| {
        if pressed.key != Key::Escape {
            return false;
        }
        let Some(now) = ends(s) else { return false };
        s.projects_mut().rename.now = None;
        leave(s, now, tx);
        true
    });
    // A click elsewhere, or anything else that the user goes on with.
    Some(around.on_focus_within_change(|s: &mut H, has, _: &mut Tx| {
        if !has {
            keep(s);
        } else if let Some(now) = &mut s.projects_mut().rename.now {
            now.writing = true;
        }
    }))
}

pub fn hear<H: ProjectsHost>(s: &mut H, update: &Update) {
    let state = &mut s.projects_mut().rename;
    match update {
        Update::Gone(session) => {
            state.now.take_if(|now| now.session == *session);
            state.sent.remove(session);
        }
        // The window says why. What was written stands in the field again, and Enter tries it once more. The keyboard stays
        // where it is, because the user may write somewhere else by now.
        Update::Refused { ticket, .. } => {
            let refused =
                state.sent.iter().find(|(_, sent)| sent.ticket == *ticket).map(|(session, _)| session.clone());
            let Some(session) = refused else { return };
            let Sent { at, name, .. } = state.sent.remove(&session).expect("found above");
            state.now.get_or_insert(Renaming { session, at, name: TextEdit::new(&name), from: None, writing: false });
        }
        // Whatever it is called now, that is newer.
        Update::Session(info) => state.sent.retain(|id, sent| *id != info.id || info.title == sent.before),
        _ => {}
    }
}
