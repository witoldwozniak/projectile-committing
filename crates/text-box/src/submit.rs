//! What Enter does, and the other keys of the text box: sending, bringing back earlier messages, and changing one that
//! waits.

use rune::{FileDialogOptions, Key, KeyEvent, Tx};
use types::agents::{Place, Start, When};
use types::{Command as Ask, Prompt};

use crate::commands::{self, What};
use crate::menu::{self, Kind, Typed};
use crate::written::{Chip, Written};
use crate::{TextBoxHost, aside, choice, dictation, files, focus, keyboard};

/// What Enter does with a message in `session` now. `other` is for Ctrl and Enter.
pub fn when<H: TextBoxHost>(s: &H, session: &str, other: bool) -> When {
    match (s.store().works(session), s.settings().enter, other) {
        // Nothing goes on that it could wait for.
        (false, _, _) | (true, When::Now, false) | (true, When::Queued, true) => When::Now,
        (true, When::Queued, false) | (true, When::Now, true) => When::Queued,
    }
}

/// Enter, or the button to send.
pub fn submit<H: TextBoxHost>(s: &mut H, session: &str, other: bool, tx: &mut Tx) {
    if s.text_box().listening.as_ref().is_some_and(|listening| listening.session == session) {
        return dictation::toggle(s, session);
    }
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    if draft.changing.is_some() {
        return change(s, session);
    }
    // The name of a command that was typed and not picked.
    if let Some(name) = typed_name(draft) {
        let same: Vec<What> = commands::all(s, session)
            .into_iter()
            .filter(|command| command.name == name)
            .map(|command| command.what)
            .collect();
        let end = name.len() + 1;
        match &same[..] {
            // Then it is a message that begins with a slash, such as one about a path.
            [] | [What::Own(_)] => {}
            [What::Shortcut(id)] => {
                let draft = s.text_box_mut().draft_mut(session).expect("checked above");
                draft.edit.replace_with_pill(0..end, Chip::Shortcut(id.clone()).id(), &format!("/{name}"));
            }
            _ => return menu::open(s, session, Kind::Which(name), tx),
        }
    }
    if s.text_box().reading.of(session) > 0 {
        return s.say("A file is still being read. Send the message in a moment.".into());
    }
    send(s, session, when(s, session, other), tx);
}

/// The word behind a slash at the start.
fn typed_name(draft: &crate::Draft) -> Option<String> {
    let chip = draft.edit.pills().any(|(at, _)| at.start == 0);
    let line = draft.edit.text.strip_prefix('/').filter(|_| !chip)?;
    line.split_whitespace().next().filter(|name| line.starts_with(name)).map(str::to_owned)
}

/// Sends what is in the text box of `session`. Returns the message's id, or `None` when there was nothing to send.
pub fn send<H: TextBoxHost>(s: &mut H, session: &str, when: When, tx: &mut Tx) -> Option<String> {
    let id = s.message_id();
    let pick = choice::to_send(s, session);
    let draft = s.text_box_mut().draft_mut(session)?;
    let prompt = draft.post(id.clone())?;
    let directory = draft.directory.clone();
    let prompt = Prompt { agent: pick.agent, model: pick.model, permissions: pick.permissions, ..prompt };
    let session = session.to_owned();
    let ticket = s.send(if s.store().session(&session).is_none() {
        let permissions = prompt.permissions;
        let place = Place::Folder(directory);
        Ask::Start(Box::new(Start { session: session.clone(), place, parent: None, permissions, prompt }))
    } else {
        Ask::Send { session: session.clone(), prompt, when }
    });
    let asked = crate::Asked::Send { session: session.clone(), message: id.clone() };
    s.text_box_mut().asked.insert(ticket, asked);
    s.sent(&session, &id, tx);
    Some(id)
}

/// Puts the message `id`, which waits in the queue, into the text box to change it. What was there comes back after.
pub(crate) fn start_change<H: TextBoxHost>(s: &mut H, session: &str, id: &str, tx: &mut Tx) {
    let waiting = s.store().talk(session).map_or(&[][..], |talk| &talk.waiting);
    let Some(message) = waiting.iter().map(|waiting| &waiting.message).find(|message| message.id == id) else {
        return;
    };
    let text = message.text.clone();
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    let here = draft.take();
    let before = draft.changing.take().map_or(here, |(_, before)| before);
    draft.set(Written::plain(&text));
    draft.changing = Some((id.to_owned(), before));
    focus(session, tx);
}

/// Takes the change over.
fn change<H: TextBoxHost>(s: &mut H, session: &str) {
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    let text = draft.written().words().1;
    if text.is_empty() {
        return s.say("An empty message can't wait. Take it back instead.".into());
    }
    let (message, before) = draft.changing.take().expect("checked by who calls it");
    draft.set(before);
    let ticket = s.send(Ask::Rewrite { session: session.to_owned(), message, text: text.clone() });
    s.text_box_mut().asked.insert(ticket, crate::Asked::Rewrite { session: session.to_owned(), text });
}

/// Leaves the message in the queue as it was.
pub(crate) fn stop_change<H: TextBoxHost>(s: &mut H, session: &str) -> bool {
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    let Some((_, before)) = draft.changing.take() else { return false };
    draft.set(before);
    true
}

/// The agent read the message that is being changed: what was written becomes a message of its own.
pub(crate) fn left_queue<H: TextBoxHost>(s: &mut H, session: &str) {
    let waiting = s.store().talk(session).map_or(&[][..], |talk| &talk.waiting);
    let ids: Vec<String> = waiting.iter().map(|waiting| waiting.message.id.clone()).collect();
    let Some(draft) = s.text_box_mut().draft_mut(session) else { return };
    if let Some((_, before)) = draft.changing.take_if(|(message, _)| !ids.contains(message)) {
        let changed = draft.written();
        draft.set(crate::written::join([changed, before]));
        draft.notice = Some("The agent has that message already. What you wrote would go out as a new one.".into());
    }
}

/// Brings back an older message of the user, or with `newer` the one after it. Returns whether there was one.
fn recall<H: TextBoxHost>(s: &mut H, session: &str, newer: bool) -> bool {
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    let recalled = draft.recalled.as_ref().filter(|(_, text)| *text == draft.edit.text);
    if recalled.is_none() && (newer || !draft.is_empty() || draft.changing.is_some()) {
        return false;
    }
    let said = commands::messages(s, session);
    let at = recalled.and_then(|(id, _)| said.iter().position(|(said, _)| said == id));
    let to = match (at, newer) {
        (None, _) => Some(0),
        (Some(at), false) => Some(at + 1),
        (Some(at), true) => at.checked_sub(1),
    };
    let found = to.and_then(|to| said.get(to)).map(|(id, text)| ((*id).to_owned(), (*text).to_owned()));
    if found.is_none() && !newer {
        let older = s.store().talk(session).is_some_and(|talk| talk.older);
        if older {
            s.send(Ask::Older { session: session.to_owned() });
        }
        // It stays at the oldest one.
        return recalled_now(s, session);
    }
    let draft = s.text_box_mut().draft_mut(session).expect("checked above");
    draft.set(found.as_ref().map(|(_, text)| Written::plain(text)).unwrap_or_default());
    draft.recalled = found;
    true
}

fn recalled_now<H: TextBoxHost>(s: &H, session: &str) -> bool {
    s.text_box().draft(session).is_some_and(|draft| draft.recalled.is_some())
}

/// A key while the text box of `session` has the keyboard, before the text area sees it.
pub(crate) fn preview<H: TextBoxHost>(s: &mut H, session: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    // Enter and the arrows belong to the input method while it makes a letter.
    if draft.edit.is_composing() {
        return false;
    }
    if menu::key(s, session, ev, tx) || shortcut(s, session, ev, tx) {
        return true;
    }
    let draft = s.text_box().draft(session).expect("checked above");
    let (start, end) = (draft.edit.range() == (0, 0), draft.edit.range().1 == draft.edit.text.len());
    let (empty, plain) = (draft.is_empty(), !(ev.mods.cmd || ev.mods.alt || ev.mods.shift || ev.mods.ctrl));
    let listens = s.text_box().listening.as_ref().is_some_and(|listening| listening.session == session);
    match ev.key {
        // The text can't be changed meanwhile, so the text area would leave Enter alone.
        Key::Enter if listens => {
            dictation::toggle(s, session);
            true
        }
        Key::Enter if ev.mods.cmd && !ev.mods.alt && !ev.mods.shift => {
            submit(s, session, true, tx);
            true
        }
        // With several lines the arrows move in them first.
        Key::Up if plain && (empty || end) => recall(s, session, false),
        Key::Down if plain && end => recall(s, session, true),
        Key::Up if ev.mods.alt && !ev.mods.cmd && !ev.mods.shift && start => {
            let waiting = s.store().talk(session).and_then(|talk| talk.waiting.last());
            let Some(id) = waiting.map(|waiting| waiting.message.id.clone()) else { return false };
            start_change(s, session, &id, tx);
            true
        }
        Key::Escape if plain => {
            if listens {
                dictation::discard(s);
                return true;
            }
            if stop_change(s, session) {
                return true;
            }
            if empty {
                stop(s, session);
            }
            // The text area would let go of the keyboard.
            true
        }
        _ => false,
    }
}

/// The keys with Ctrl. They work when nothing has the keyboard too.
pub(crate) fn shortcut<H: TextBoxHost>(s: &mut H, session: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev {
        ev if keyboard::DICTATE.is(ev) => dictation::toggle(s, session),
        ev if keyboard::MODEL.is(ev) => menu::open(s, session, Kind::Model, tx),
        ev if keyboard::EFFORT.is(ev) => menu::open(s, session, Kind::Effort, tx),
        ev if keyboard::PERMISSIONS.is(ev) => menu::open(s, session, Kind::Permissions, tx),
        ev if keyboard::ASIDE.is(ev) => aside::toggle(s, session, tx),
        _ => return false,
    }
    true
}

/// Stops the agent. Returns whether it worked.
pub(crate) fn stop<H: TextBoxHost>(s: &mut H, session: &str) -> bool {
    let works = s.store().works(session);
    if works {
        s.send(Ask::Stop { session: session.to_owned() });
    }
    works
}

/// The text changed: the list starts at its top again, and files with the new name are looked for.
pub(crate) fn changed<H: TextBoxHost>(s: &mut H, session: &str) {
    let state = s.text_box_mut();
    state.at = 0;
    let draft = state.draft_mut(session).expect("an open session has a text box");
    if draft.recalled.as_ref().is_some_and(|(_, text)| *text != draft.edit.text) {
        draft.recalled = None;
    }
    let words = match menu::typed(&draft.edit) {
        Some(Typed::Mention(_, word)) => word,
        Some(Typed::Words(commands::Own::Open, words)) => words,
        _ => String::new(),
    };
    let directory = draft.directory.clone();
    state.closed = None;
    if words.is_empty() || state.found.knows(&directory, &words) || state.found.refused {
        return;
    }
    let ticket = s.send(Ask::Find { directory: directory.clone(), words: words.clone() });
    s.text_box_mut().found.ask(ticket, directory, words);
}

pub(crate) fn pick_files<H: TextBoxHost>(session: &str, tx: &mut Tx) {
    let session = session.to_owned();
    let options = FileDialogOptions { title: "Add files to the message".into(), ..FileDialogOptions::default() };
    tx.pick_files(options, move |s: &mut H, picked, tx| {
        match picked {
            Ok(picked) => files::attach(s, &session, picked.unwrap_or_default()),
            Err(why) => s.say(format!("No files could be picked: {why}")),
        }
        focus(&session, tx);
    });
}
