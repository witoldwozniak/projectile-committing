//! What Enter does, and the other keys of the text box: sending, bringing back earlier messages, and changing one that
//! waits.

use rune::{FileDialogOptions, Key, KeyEvent, Tx};
use types::agents::{Place, Start, When};
use types::{COORDINATOR, Command as Ask, Outcome, Prompt};

use crate::commands::{self, Own, What};
use crate::draft::{CHANGES, Draft, Picked, Stands};
use crate::menu::{self, Kind, Typed};
use crate::written::{Chip, Written};
use crate::{
    Asked, PROMPT, TextBoxHost, aside, choice, dictation, files, focus, has_begun, is_there, keep, keyboard, provider,
    ready,
};

/// What Enter does with a message in `session` now. `other` is for Ctrl and Enter.
pub fn when<H: TextBoxHost>(s: &H, session: &str, other: bool) -> When {
    match (s.store().works(session), s.settings().enter, other) {
        // Nothing goes on that it could wait for.
        (false, _, _) | (true, When::Now, false) | (true, When::Queued, true) => When::Now,
        (true, When::Queued, false) | (true, When::Now, true) => When::Queued,
    }
}

/// Where a message comes from that goes out.
#[derive(Clone, Debug, PartialEq)]
enum Origin {
    /// The text box, which is empty in the same moment.
    Field,
    /// It waited above the text box. What was picked for it alone comes back with it.
    Waited(Picked),
}

/// What something that was written is, when it goes out.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Means {
    /// A message, which can begin with one of the harness's commands.
    Message(Written),
    /// One of the app's own commands, and what is written behind it. It never goes to the agent.
    Own(Own, Written),
    /// Several commands have this name.
    Several(String),
}

/// `written` starts with a `/` and a name.
pub(crate) fn command(written: &Written) -> Option<(&str, Written)> {
    let chip = written.chips.first().is_some_and(|(start, _, _)| *start == 0);
    let line = written.text.strip_prefix('/').filter(|_| !chip)?;
    let name = &line[..line.find(char::is_whitespace).unwrap_or(line.len())];
    let rest = written.clone().split_at(1 + name.len()).1;
    Some((name, rest)).filter(|(name, _)| !name.is_empty())
}

pub(crate) fn means<H: TextBoxHost>(s: &H, session: &str, written: &Written) -> Means {
    let written = written.clone().trimmed();
    let Some((name, rest)) = command(&written) else { return Means::Message(written) };
    match &commands::named(s, session, name)[..] {
        // Then it is a message that begins with a slash, such as one about a path.
        [] => Means::Message(written),
        [What::Own(own)] => Means::Own(*own, rest),
        [What::Shortcut(id)] => Means::Message(with_shortcut(name, id, rest)),
        _ => Means::Several(name.to_owned()),
    }
}

/// `rest` behind the harness's command `id`.
fn with_shortcut(name: &str, id: &str, rest: Written) -> Written {
    let label = format!("/{name}");
    let by = label.len();
    let chips = rest.chips.into_iter().map(|(start, end, chip)| (start + by, end + by, chip));
    let chips = [(0, by, Chip::Shortcut(id.to_owned()))].into_iter().chain(chips).collect();
    Written { text: label + &rest.text, chips, files: rest.files }
}

/// Enter, or the button to send.
pub fn submit<H: TextBoxHost>(s: &mut H, session: &str, other: bool, tx: &mut Tx) {
    if !is_there(s, session) {
        return;
    }
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    if draft.listens {
        return dictation::toggle(s, session);
    }
    if draft.changing().is_some() {
        return change(s, session);
    }
    // The button does what Enter does with the list that shows.
    if menu::pick_shown(s, session, tx) {
        return;
    }
    keep::read_again(s, session);
    let draft = s.text_box().draft(session).expect("checked above");
    match means(s, session, &draft.written()) {
        Means::Own(own, rest) => commands::typed(s, session, own, &rest, tx),
        Means::Several(name) => menu::open(s, session, Kind::Which(name), tx),
        Means::Message(message) => {
            if s.text_box().reading.of(session) > 0 {
                return s.say("A file is still being read. Send the message in a moment.".into());
            }
            if let Some(why) = keep::unread(&draft.files) {
                return s.say(why);
            }
            if draft.box_is_empty() {
                return;
            }
            if provider::is_missing(s, session) {
                // What to do stands above the message, which stays. Somebody may have done it just now.
                provider::say(s, session);
                let directory = commands::directory(s, session);
                s.send(Ask::Catalog { directory });
                return;
            }
            let (pick, when) = (choice::to_send(s, session), when(s, session, other));
            // What the agent does now goes on with what it began with.
            if when == When::Now && waits_for_the_end(s, session, &pick) {
                return menu::ask(s, session, Kind::Steer);
            }
            if !may_begin(s, session, tx) {
                return;
            }
            empty(s, session);
            send_with(s, session, message, pick, Origin::Field, when, tx);
        }
    }
}

/// Whether nothing speaks against a message in `session`, which can be its first.
fn may_begin<H: TextBoxHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    has_begun(s, session) || s.may_begin(session, tx)
}

/// Empties the text box of `session`, whose message somebody else holds now.
fn empty<H: TextBoxHost>(s: &mut H, session: &str) {
    dictation::forget_failure(s, session);
    let draft = s.text_box_mut().draft_mut(session).expect("who sends has a text box");
    draft.take();
    draft.notice = None;
    draft.edit.focused = true;
}

/// Whether the agent works on `session` with something else than `pick`. It can only be changed between two turns.
pub(crate) fn waits_for_the_end<H: TextBoxHost>(s: &H, session: &str, pick: &Picked) -> bool {
    s.store().works(session) && s.store().session(session).is_some_and(|runs| pick.changes(runs))
}

/// What a message goes out with that the window itself sends in `session` now, such as one that was spoken: what was picked
/// beside the text box. Nothing, while the agent works on something that can't be changed before the turn is over.
pub fn goes_with<H: TextBoxHost>(s: &mut H, session: &str) -> Picked {
    let pick = choice::to_send(s, session);
    if waits_for_the_end(s, session, &pick) {
        return Picked::default();
    }
    let runs = s.store().session(session).cloned();
    let Some(draft) = s.text_box_mut().draft_mut(session) else { return Picked::default() };
    draft.stopped = false;
    draft.expect(&pick, runs.as_ref());
    pick
}

/// The answer to [`Kind::Steer`]: the message goes into the work that goes on, as the agent works now, or waits until that
/// is done. The choice stays for what comes after it.
pub(crate) fn steer<H: TextBoxHost>(s: &mut H, session: &str, now: bool, tx: &mut Tx) {
    if !is_there(s, session) {
        return;
    }
    let written = s.text_box().draft(session).expect("it asked").written();
    // It may have been changed since it was asked.
    let Means::Message(message) = means(s, session, &written) else { return };
    if message.is_empty() || !ready(s, session) {
        return;
    }
    let pick = choice::to_send(s, session);
    empty(s, session);
    if !now {
        keep_for_later(s, session, message, pick);
    } else if s.store().works(session) {
        post(s, session, message, Picked::default(), Origin::Field, When::Now, tx);
    } else {
        // The turn is over, so the choice counts.
        post(s, session, message, pick, Origin::Field, When::Now, tx);
    }
}

/// Keeps `message` until the turn is over, with all that the buttons show and what `pick` changes about that.
fn keep_for_later<H: TextBoxHost>(s: &mut H, session: &str, message: Written, pick: Picked) {
    let shown = choice::now(s, session);
    let draft = s.text_box_mut().draft_mut(session).expect("who sends has a text box");
    draft.send_later(message, pick.or(shown.clone()), shown);
}

/// Sends the next message that was kept, if the agent of its conversation is done. Runs before each frame.
pub(crate) fn send_what_waited<H: TextBoxHost>(s: &mut H, tx: &mut Tx) -> bool {
    let next = s.text_box().drafts().filter(|draft| !draft.sending() && !draft.stopped && is_done(s, &draft.session));
    let next = next.filter_map(|draft| Some((draft.session.clone(), draft.later().first()?.id.clone())));
    let next = next.filter(|(session, id)| s.text_box().draft(session).and_then(Draft::changing) != Some(id));
    let next: Vec<_> = next.collect();
    next.iter().for_each(|(session, id)| send_later_now(s, session, id, tx));
    !next.is_empty()
}

/// Whether the last turn ended well, and nothing is left for the agent to read. After a stop, an error or a limit the
/// person says when it goes on. The harness says how a turn ended before it says that nothing works any more. But when the
/// agent is stopped before its turn began, none ended, and the session still tells of the one before.
fn is_done<H: TextBoxHost>(s: &H, session: &str) -> bool {
    let store = s.store();
    let before = s.text_box().works.get(session);
    let of_this_turn = |runs: &types::Session| before.is_some_and(|before| runs.idle != *before);
    let well =
        |runs: &types::Session| runs.outcome == Some(Outcome::Succeeded) && runs.halted.is_none() && of_this_turn(runs);
    store.offline.is_none()
        && !store.works(session)
        && store.talk(session).is_some_and(|talk| talk.waiting.is_empty())
        && store.session(session).is_some_and(well)
}

fn send_later_now<H: TextBoxHost>(s: &mut H, session: &str, id: &str, tx: &mut Tx) {
    let draft = s.text_box_mut().draft_mut(session).expect("it keeps the message");
    if let Some(later) = draft.take_later(id) {
        post(s, session, later.written, later.pick.clone(), Origin::Waited(later.pick), When::Now, tx);
    }
}

/// "Go on" above the queue: the harness goes on with its own, and otherwise the next one that is kept here goes out.
pub(crate) fn go_on<H: TextBoxHost>(s: &mut H, session: &str, tx: &mut Tx) {
    if !is_there(s, session) {
        return;
    }
    // Somebody else was faster, or it is on its way.
    if s.store().works(session) || s.text_box().draft(session).is_some_and(Draft::sending) {
        return;
    }
    s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.stopped = false);
    let halted = s.store().session(session).is_some_and(|runs| runs.halted.is_some());
    let waits = s.store().talk(session).is_some_and(|talk| !talk.waiting.is_empty());
    let next = s.text_box().draft(session).and_then(|draft| Some(draft.later().first()?.id.clone()));
    match next.filter(|_| !halted && !waits) {
        // Whoever changes it isn't done with it.
        Some(id) if s.text_box().draft(session).and_then(Draft::changing) == Some(&id) => s.say(CHANGES.into()),
        Some(id) => send_later_now(s, session, &id, tx),
        None => _ = s.send(Ask::GoOn { session: session.to_owned(), model: None, at: None }),
    }
}

/// Sends what is in the text box of `session`. Returns the message's id, or `None` when there was nothing to send.
pub fn send<H: TextBoxHost>(s: &mut H, session: &str, when: When, tx: &mut Tx) -> Option<String> {
    keep::read_again(s, session);
    if let Some(why) = keep::unread(&s.text_box().draft(session)?.files) {
        s.say(why);
        return None;
    }
    if s.text_box().draft(session)?.box_is_empty() || !may_begin(s, session, tx) {
        return None;
    }
    let id = s.message_id();
    let pick = choice::to_send(s, session);
    let runs = s.store().session(session).cloned();
    let prompt = s.text_box_mut().draft_mut(session)?.post(id, pick, runs.as_ref())?;
    dictation::forget_failure(s, session);
    Some(go(s, session, prompt, when, true, tx))
}

/// Sends one of the messages that didn't arrive again. One that may have arrived waits until the person says so twice.
pub(crate) fn send_again<H: TextBoxHost>(s: &mut H, session: &str, id: u64, tx: &mut Tx) {
    if !is_there(s, session) {
        return;
    }
    let draft = s.text_box_mut().draft_mut(session).expect("it is drawn");
    let Some(unsent) = draft.listed().iter().find(|unsent| unsent.id == id) else { return };
    match unsent.stands {
        Stands::Thrown(_) => return,
        Stands::Waits if unsent.maybe.is_some() => return draft.stand(id, Stands::Asks),
        Stands::Waits | Stands::Asks => {}
    }
    keep::read_again(s, session);
    let listed = s.text_box().draft(session).expect("it is drawn").listed();
    let unsent = listed.iter().find(|unsent| unsent.id == id).expect("found above");
    if let Some(why) = keep::unread(&unsent.written.files) {
        return s.say(why);
    }
    let (written, pick) = (unsent.written.clone(), unsent.pick.clone());
    let Means::Message(message) = means(s, session, &written) else {
        // A command is carried out from the text box, where the user sees what comes of it.
        return bring_unsent(s, session, id, tx);
    };
    if !may_begin(s, session, tx) {
        return;
    }
    let draft = s.text_box_mut().draft_mut(session).expect("it is drawn");
    draft.take_unsent(id).expect("found above");
    dictation::forget_failure(s, session);
    // It may have been listed when the agent was allowed more.
    let own = pick.within(choice::now(s, session).permissions);
    let pick = own.clone().or(choice::to_send(s, session));
    send_with(s, session, message, pick, Origin::Waited(own), when(s, session, false), tx);
}

/// Sends `message`, which nobody else holds any more, or keeps it until it can go out with `pick`. One that is queued
/// behind a kept one waits with it, so that the order stays.
fn send_with<H: TextBoxHost>(
    s: &mut H,
    session: &str,
    message: Written,
    pick: Picked,
    from: Origin,
    when: When,
    tx: &mut Tx,
) {
    let kept = !s.text_box().draft(session).expect("who sends has a text box").later().is_empty();
    if waits_for_the_end(s, session, &pick) || when == When::Queued && kept {
        keep_for_later(s, session, message, pick);
    } else {
        post(s, session, message, pick, from, when, tx);
    }
}

fn post<H: TextBoxHost>(
    s: &mut H,
    session: &str,
    message: Written,
    pick: Picked,
    from: Origin,
    when: When,
    tx: &mut Tx,
) {
    let (mut message, mut pick) = (message, pick);
    if s.only_answers(session) {
        // One that waited brings what was picked then, and one of the harness's commands its own agent and model. Then it
        // is only words, as when it is typed.
        pick = Picked::default();
        message.chips.retain(|(_, _, chip)| !matches!(chip, Chip::Shortcut(_)));
    }
    // What was picked for one that waited can be from before this was the main channel.
    pick.agent = choice::may_have(s, session, pick.agent.take()).or_else(|| choice::role(s, session));
    let id = s.message_id();
    let runs = s.store().session(session).cloned();
    let draft = s.text_box_mut().draft_mut(session).expect("who sends has a text box");
    let from_field = from == Origin::Field;
    if let Origin::Waited(own) = from {
        draft.pick_for(&id, own);
    }
    let prompt = draft.send(id, message, pick, runs.as_ref());
    go(s, session, prompt, when, from_field, tx);
}

/// Puts it into the text box.
pub(crate) fn bring_unsent<H: TextBoxHost>(s: &mut H, session: &str, id: u64, tx: &mut Tx) {
    if ready(s, session) {
        let now = choice::now(s, session).permissions;
        let draft = s.text_box_mut().draft_mut(session).expect("it is ready");
        draft.bring_unsent(id, now).expect("it is ready");
        focus(session, tx);
    }
}

fn go<H: TextBoxHost>(
    s: &mut H,
    session: &str,
    mut prompt: Prompt,
    when: When,
    from_field: bool,
    tx: &mut Tx,
) -> String {
    let (id, session) = (prompt.id.clone(), session.to_owned());
    s.text_box_mut().draft_mut(&session).expect("who sends has a text box").stopped = false;
    if prompt.shortcut.is_some() && choice::leads(s, &session) == Some(true) {
        // A command of the harness's can bring its own agent. That one mustn't take the main channel over.
        prompt.agent = Some(COORDINATOR.to_owned());
    }
    // Before it goes out: after a crash it mustn't look like something that nobody sent yet.
    keep::save(s);
    // Whatever is heard of the turn before says nothing about the one that begins with it.
    if !s.store().works(&session) {
        s.text_box_mut().works.remove(&session);
    }
    // Its answer would be about the conversation as it was before this message.
    s.text_box_mut().question.take_if(|question| question.session == session);
    let ticket = s.send(if !has_begun(s, &session) {
        let permissions = prompt.permissions;
        let place = Place::Folder(commands::directory(s, &session));
        let title = s.starts_as(&session);
        Ask::Start(Box::new(Start { session: session.clone(), place, parent: None, title, permissions, prompt }))
    } else {
        Ask::Send { session: session.clone(), prompt, when }
    });
    s.text_box_mut().asked.insert(ticket, Asked::Send { session: session.clone(), message: id.clone() });
    s.sent(&session, &id, from_field, tx);
    id
}

/// Puts the message `id`, which waits in the queue, into the text box to change it. What was there comes back after.
pub(crate) fn start_change<H: TextBoxHost>(s: &mut H, session: &str, id: &str, tx: &mut Tx) {
    if !is_there(s, session) {
        return;
    }
    let waiting = s.store().talk(session).map_or(&[][..], |talk| &talk.waiting);
    let theirs = waiting.iter().map(|waiting| &waiting.message).find(|message| message.id == id);
    let later = s.text_box().draft(session).map_or(&[][..], |draft| draft.later());
    let ours = later.iter().find(|later| later.id == id);
    let was = match (theirs, ours) {
        (Some(message), _) => Written::sent(&message.text),
        (None, Some(later)) => Written { files: Vec::new(), ..later.written.clone() },
        (None, None) => return,
    };
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    if let Err(why) = draft.start_change(id, was) {
        s.say(why.into());
    }
    focus(session, tx);
}

/// Takes the change over.
fn change<H: TextBoxHost>(s: &mut H, session: &str) {
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    if !draft.has_text() {
        return s.say("An empty message can't wait. Take it back instead.".into());
    }
    let Some((message, Some(written))) = draft.end_change() else { return };
    let Err(written) = draft.change_later(&message, written) else { return };
    let text = written.words().1;
    let ticket = s.send(Ask::Rewrite { session: session.to_owned(), message, text });
    s.text_box_mut().asked.insert(ticket, Asked::Rewrite { session: session.to_owned(), written });
}

/// Leaves the message in the queue as it was.
pub(crate) fn stop_change<H: TextBoxHost>(s: &mut H, session: &str) -> bool {
    if !is_there(s, session) {
        return false;
    }
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    draft.end_change().is_some()
}

/// Brings back an older message of the user, or with `newer` the one after it. Returns whether the key was for that.
fn recall<H: TextBoxHost>(s: &mut H, session: &str, newer: bool) -> bool {
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    let recalled = draft.recalled();
    if draft.ready().is_err() || recalled.is_none() && (newer || !draft.box_is_empty()) {
        return false;
    }
    let said = commands::messages(s, session);
    let at = recalled.and_then(|id| said.iter().position(|(said, _)| *said == id));
    let to = match (at, newer) {
        (None, _) => Some(0),
        (Some(at), false) => Some(at + 1),
        (Some(at), true) => at.checked_sub(1),
    };
    let found = to.and_then(|to| said.get(to)).map(|(id, text)| ((*id).to_owned(), (*text).to_owned()));
    if found.is_none() && !newer {
        let was = recalled.is_some();
        if s.store().talk(session).is_some_and(|talk| talk.older) {
            s.send(Ask::Older { session: session.to_owned() });
        }
        // It stays at the oldest one.
        return was;
    }
    s.text_box_mut().draft_mut(session).expect("checked above").recall(found);
    true
}

/// A key while the text box of `session` has the keyboard, before the text area sees it.
pub(crate) fn preview<H: TextBoxHost>(s: &mut H, session: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !is_there(s, session) {
        return false;
    }
    let draft = s.text_box().draft(session).expect("an open session has a text box");
    // Enter and the arrows belong to the input method while it makes a letter.
    if draft.edit.is_composing() {
        return false;
    }
    let plain = !(ev.mods.cmd || ev.mods.alt || ev.mods.shift || ev.mods.ctrl);
    if ev.key == Key::Escape && plain {
        // Whatever is open on top of the window gets it first, and then [`escape`].
        return false;
    }
    if menu::key(s, session, ev, tx) || shortcut(s, session, ev, tx) {
        return true;
    }
    let draft = s.text_box().draft(session).expect("checked above");
    let (start, end) = (draft.edit.range() == (0, 0), draft.edit.range().1 == draft.edit.text.len());
    let empty = draft.box_is_empty();
    match ev.key {
        // The text can't be changed meanwhile, so the text area would leave Enter alone.
        Key::Enter if draft.listens => {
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
            let later = draft.later().last().map(|later| later.id.clone());
            let Some(id) = later.or_else(|| Some(waiting?.message.id.clone())) else { return false };
            start_change(s, session, &id, tx);
            true
        }
        _ => false,
    }
}

/// Escape, when nothing is open on top that it closes. There can be two chats: it is for the one with the keyboard, also
/// when that is in its messages, and otherwise for the conversation that is open. The agent is only stopped when nothing smaller is left to leave.
pub(crate) fn escape<H: TextBoxHost>(s: &mut H, tx: &mut Tx) {
    let sessions = s.text_box().drafts().map(|draft| draft.session.clone());
    let inside = sessions.into_iter().find(|session| tx.focus_within(&format!("text-box-{session}")));
    let writes = inside.as_ref().is_some_and(|session| tx.focus_within(&format!("text-box-{session}/{PROMPT}")));
    if tx.text_focused() && !writes {
        // A field elsewhere in the window: it lets go of the keyboard, as it does without a text box.
        return tx.blur();
    }
    let Some(session) = inside.or_else(|| s.chat_with_keyboard()).filter(|session| is_there(s, session)) else {
        return;
    };
    let draft = s.text_box().draft(&session).expect("checked above");
    let (empty, listens) = (draft.box_is_empty(), draft.listens);
    let list = menu::key(s, &session, &KeyEvent { key: Key::Escape, mods: rune::Mods::NONE }, tx);
    if list {
        // It is closed now.
    } else if listens {
        dictation::discard(s);
    } else if !stop_change(s, &session) && (empty || !writes) {
        stop(s, &session);
    }
}

/// The keys with Ctrl. They work when nothing has the keyboard too.
pub(crate) fn shortcut<H: TextBoxHost>(s: &mut H, session: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev {
        ev if keyboard::DICTATE.is(ev, tx) => dictation::toggle(s, session),
        ev if keyboard::MODEL.is(ev, tx) => menu::open(s, session, Kind::Model, tx),
        ev if keyboard::EFFORT.is(ev, tx) => menu::open(s, session, Kind::Effort, tx),
        ev if keyboard::PERMISSIONS.is(ev, tx) => menu::open(s, session, Kind::Permissions, tx),
        ev if keyboard::ASIDE.is(ev, tx) => aside::toggle(s, session, tx),
        _ => return false,
    }
    true
}

/// Stops the agent. Returns whether it worked.
pub(crate) fn stop<H: TextBoxHost>(s: &mut H, session: &str) -> bool {
    let works = s.store().works(session);
    if works {
        s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.stopped = true);
        s.send(Ask::Stop { session: session.to_owned() });
    }
    works
}

/// The text changed: the list starts at its top again, and files with the new name are looked for.
pub(crate) fn changed<H: TextBoxHost>(s: &mut H, session: &str) {
    if !is_there(s, session) {
        return;
    }
    let state = s.text_box_mut();
    state.at = 0;
    state.closed = None;
    let draft = state.draft_mut(session).expect("an open session has a text box");
    draft.typed();
    // It was about what went before.
    draft.notice = None;
    let words = match menu::typed(s, session) {
        Some(Typed::Mention(_, word)) => word,
        Some(Typed::Words(Own::Open, words)) => words,
        _ => String::new(),
    };
    let directory = commands::directory(s, session);
    let found = &s.text_box().found;
    if words.is_empty() || found.knows(&directory, &words) || found.refused {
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
