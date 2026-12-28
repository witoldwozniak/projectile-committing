//! What the view keeps for itself, and how it changes with what the harness says.

use std::collections::{HashMap, HashSet};

use host::{Insert, Place};
use look::motion;
use rune::{TextEdit, Tx};
use rune_kit::diff::DiffState;
use types::tracker::{Change, MessageRef};
use types::{Command, Message, Store, Ticket, Time, Update};

use crate::page::{Page, is_quiet};
use crate::{ConversationHost, offset};

/// How long a fold and a new row are watched after they began to move. Longer than any spring in [`motion`] takes.
const SETTLED: f64 = 1.5;
/// How long the message that somebody jumped to stands out.
const FLASH: f64 = 1.5;

/// What the view itself keeps, for every session that is drawn: folds, menus, how far it is scrolled.
#[derive(Default)]
pub struct State {
    rooms: HashMap<String, Room>,
    /// What a session has that nothing was done in.
    blank: Room,
    no_diff: DiffState,
    pub(crate) menu: Option<Menu>,
    /// Where the window was at the last frame.
    place: Option<Place>,
    /// Replies on their way to the agent, with the records that put them into a reply thread.
    replies: HashMap<String, String>,
    /// Going back to a message of the user: what it said goes into the text box once that is done.
    rewinds: HashMap<Ticket, (String, String)>,
}

/// One session, as it is drawn.
#[derive(Default)]
pub(crate) struct Room {
    /// Turns, steps and reply threads that are open.
    pub open: HashSet<String>,
    /// Those that are closing, and since when. What is in them is drawn until they have closed.
    closing: HashMap<String, f64>,
    /// New rows, and since when: they arrive, while those that are scrolled to are simply there.
    fresh: HashMap<String, f64>,
    /// The message under the pointer.
    pub pointed: Option<String>,
    pub older: Older,
    /// The top is close.
    near_top: bool,
    /// The newest messages are out of sight.
    pub behind: bool,
    /// The message that the red line stands above.
    pub news: Option<String>,
    /// Up to when the person had read it, when they came and the messages hadn't arrived.
    since: Option<Time>,
    /// A message to go to as soon as it is here.
    seek: Option<String>,
    /// The message that somebody jumped to, and since when.
    pub flash: Option<(String, f64)>,
    /// The message before the turn that the agent works on.
    live: Option<String>,
    /// The newest message that was seen.
    newest: Option<String>,
    /// A message that is corrected, and what it says so far.
    pub edit: Option<(String, TextEdit)>,
    /// The reply thread that the person writes in, by the message it is on.
    pub reply: Option<(String, TextEdit)>,
    /// A suggested rule whose wording is changed, by its record, and what it says so far.
    pub rule: Option<(String, TextEdit)>,
    /// The changes of the steps that were opened.
    pub diffs: HashMap<String, DiffState>,
}

/// The messages before the oldest that is here.
#[derive(Default)]
pub(crate) enum Older {
    #[default]
    Idle,
    Asked(Ticket),
    /// They arrived, and the next frame shows whether the top is still close.
    Arrived,
    Refused(String),
}

/// A menu that is open. There is one at most.
pub(crate) struct Menu {
    pub session: String,
    pub message: String,
    pub kind: Kind,
    /// What the person adds to a message that is passed on.
    pub note: TextEdit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Emoji,
    More,
    Forward,
    Remind,
    Rewind,
}

impl State {
    pub(crate) fn room(&self, session: &str) -> &Room {
        self.rooms.get(session).unwrap_or(&self.blank)
    }

    pub(crate) fn room_mut(&mut self, session: &str) -> &mut Room {
        self.rooms.entry(session.to_owned()).or_default()
    }

    /// The changes of an opened step. Nothing, once the session is gone.
    pub(crate) fn diff(&self, session: &str, step: &str) -> &DiffState {
        self.room(session).diffs.get(step).unwrap_or(&self.no_diff)
    }

    pub(crate) fn diff_mut(&mut self, session: &str, step: &str) -> &mut DiffState {
        let room = self.rooms.get_mut(session);
        room.and_then(|room| room.diffs.get_mut(step)).unwrap_or(&mut self.no_diff)
    }

    pub(crate) fn menu_on(&self, session: &str, message: &str) -> Option<Kind> {
        self.menu.as_ref().filter(|menu| menu.session == session && menu.message == message).map(|menu| menu.kind)
    }

    pub(crate) fn wait_for_reply(&mut self, message: String, record: String) {
        self.replies.insert(message, record);
    }

    pub(crate) fn wait_for_rewind(&mut self, ticket: Ticket, session: String, text: String) {
        self.rewinds.insert(ticket, (session, text));
    }
}

impl Room {
    pub fn toggle(&mut self, fold: &str, now: f64) {
        if self.open.remove(fold) {
            self.closing.insert(fold.to_owned(), now);
        } else {
            self.closing.remove(fold);
            self.open.insert(fold.to_owned());
        }
    }

    pub fn is_open(&self, fold: &str) -> bool {
        self.open.contains(fold)
    }

    /// Whether what is in `fold` has to be drawn.
    pub fn draws(&self, fold: &str) -> bool {
        self.open.contains(fold) || self.closing.contains_key(fold)
    }

    /// Whether the row has just come.
    pub fn is_fresh(&self, row: &str) -> bool {
        self.fresh.contains_key(row)
    }
}

/// Goes to a message of `session`, and loads older ones until it is there.
pub fn seek<H: ConversationHost>(s: &mut H, message: &MessageRef) {
    s.conversation_mut().room_mut(&message.session).seek = Some(message.message.clone());
}

/// Asks for the messages before the oldest that is here.
pub(crate) fn ask_older<H: ConversationHost>(s: &mut H, session: &str) {
    let more = s.store().talk(session).is_some_and(|talk| talk.loaded && talk.older);
    if !more || matches!(s.conversation().room(session).older, Older::Asked(_)) {
        return;
    }
    let ticket = s.send(Command::Older { session: session.to_owned() });
    s.conversation_mut().room_mut(session).older = Older::Asked(ticket);
}

/// The top came close, or went away. Returns whether that changes what is drawn.
pub(crate) fn near_top<H: ConversationHost>(s: &mut H, session: &str, near: bool) -> bool {
    let room = s.conversation_mut().room_mut(session);
    room.near_top = near;
    let asks = near && matches!(room.older, Older::Idle);
    if asks {
        ask_older(s, session);
    }
    asks
}

/// Takes in what the store doesn't keep, such as the answer to a command of this part.
pub fn hear<H: ConversationHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    let clock = s.clock();
    match update {
        Update::Messages { session, .. } => {
            let newest = newest(s.store(), session);
            let room = s.conversation_mut().room_mut(session);
            room.older = Older::Idle;
            room.newest = newest;
        }
        Update::Message { session, message } => {
            let key = match &**message {
                Message::Reply(_) => before_turn(s.store(), session, message.id()),
                _ => Some(message.id().to_owned()),
            };
            let room = s.conversation_mut().room_mut(session);
            // The ids grow with the order that the messages came in.
            if room.newest.as_deref().is_none_or(|newest| newest < message.id()) {
                room.newest = Some(message.id().to_owned());
                key.into_iter().for_each(|key| {
                    room.fresh.entry(key).or_insert(clock);
                });
            }
        }
        Update::Older { session, .. } => s.conversation_mut().room_mut(session).older = Older::Arrived,
        Update::Refused { ticket, why } => {
            let state = s.conversation_mut();
            state.rewinds.remove(ticket);
            let asked = |room: &&mut Room| matches!(&room.older, Older::Asked(asked) if asked == ticket);
            if let Some(room) = state.rooms.values_mut().find(asked) {
                room.older = Older::Refused(why.words().to_owned());
                room.seek = None;
            }
        }
        Update::Done(ticket) => {
            if let Some((session, text)) = s.conversation_mut().rewinds.remove(ticket) {
                s.insert(&session, Insert::Text(text), tx);
            }
        }
        Update::Sent { message, .. } => {
            s.conversation_mut().replies.remove(message);
        }
        // Its text goes back to the text box, so it answers nothing any more.
        Update::NotSent { message, .. } => {
            if let Some(id) = s.conversation_mut().replies.remove(message) {
                s.save(Change::Remove { id });
            }
        }
        Update::Gone(session) => {
            let state = s.conversation_mut();
            state.rooms.remove(session);
            state.menu.take_if(|menu| menu.session == *session);
        }
        _ => {}
    }
}

fn newest(store: &Store, session: &str) -> Option<String> {
    store.talk(session)?.messages.last().map(|message| message.id().to_owned())
}

/// The key of the turn that `reply` begins, if it does.
fn before_turn(store: &Store, session: &str, reply: &str) -> Option<String> {
    let messages = &store.talk(session)?.messages;
    let at = messages.iter().rposition(|message| message.id() == reply)?;
    let before = at.checked_sub(1).map(|before| &messages[before]);
    match before {
        Some(Message::Reply(_)) => None,
        Some(before) => Some(format!("turn-{}", before.id())),
        None => Some("turn-".to_owned()),
    }
}

/// The turn that the agent works on, by its key.
fn live(store: &Store, session: &str) -> Option<String> {
    let before = store.talk(session)?.messages.iter().rfind(|message| !matches!(message, Message::Reply(_)));
    store.works(session).then(|| format!("turn-{}", before.map_or("", Message::id)))
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ConversationHost>(s: &mut H, tx: &mut Tx) -> bool {
    let place = s.place();
    let came = s.conversation().place.as_ref() != Some(&place);
    if came {
        enter(s, place);
    }
    let sessions: Vec<String> = s.conversation().rooms.keys().cloned().collect();
    sessions.iter().fold(came, |changed, session| tend(s, session, tx) | changed)
}

/// The window went somewhere else.
fn enter<H: ConversationHost>(s: &mut H, place: Place) {
    if let Place::Message(message) = &place {
        seek(s, message);
    }
    if let Place::Session(session) | Place::Message(MessageRef { session, .. }) = &place {
        let since = s.store().session(session).filter(|known| known.unread()).and_then(|known| known.viewed);
        let room = s.conversation_mut().room_mut(session);
        (room.news, room.since) = (None, since);
    }
    let state = s.conversation_mut();
    state.menu = None;
    state.place = Some(place);
}

/// What time and new messages change in one session.
fn tend<H: ConversationHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    let clock = s.clock();
    let live = live(s.store(), session);
    let since = s.conversation().room(session).since;
    let loaded = s.store().talk(session).filter(|talk| talk.loaded);
    let news = since.zip(loaded).map(|(since, talk)| {
        let new =
            |message: &&Message| matches!(message, Message::Reply(reply) if reply.created > since && !is_quiet(reply));
        talk.messages.iter().find(new).map(|message| message.id().to_owned())
    });
    let room = s.conversation_mut().room_mut(session);
    let mut changed = false;
    if let Some(news) = news {
        (room.news, room.since) = (news, None);
        changed = true;
    }
    if room.live != live {
        // The turn that ended folds itself.
        if let Some(done) = std::mem::replace(&mut room.live, live) {
            room.closing.insert(done, clock);
        }
        changed = true;
    }
    let gone = |since: &mut f64| clock - *since > SETTLED;
    room.closing.retain(|_, since| !gone(since));
    room.fresh.retain(|_, since| !gone(since));
    changed |= room.flash.take_if(|(_, since)| clock - *since > FLASH).is_some();
    match room.older {
        Older::Arrived => (room.older, changed) = (Older::Idle, true),
        Older::Idle if room.near_top => {
            ask_older(s, session);
            changed |= matches!(s.conversation().room(session).older, Older::Asked(_));
        }
        _ => {}
    }
    changed | sought(s, session, tx)
}

/// Goes to the message that is looked for, or loads more.
fn sought<H: ConversationHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    let Some(message) = s.conversation().room(session).seek.clone() else { return false };
    let Some(talk) = s.store().talk(session).filter(|talk| talk.loaded) else { return false };
    let page = Page::new(s.store(), session, None, offset(s));
    let Some((row, thread)) = page.find(talk, &message) else {
        if talk.older {
            ask_older(s, session);
            return false;
        }
        s.conversation_mut().room_mut(session).seek = None;
        s.say("This message isn't in the conversation any more.".into());
        return true;
    };
    // In a reply thread, the row of the main chat is the one that the thread is on.
    let around = thread.and_then(|root| page.find(talk, root)).map_or(row, |(row, _)| row);
    let mut folds: Vec<String> = thread.map(|root| format!("thread-{root}")).into_iter().collect();
    if let crate::page::What::Turn(turn) = &row.what
        && turn.answer(talk).is_none_or(|answer| answer.id != message)
    {
        folds.push(row.key.clone());
    }
    let key = around.key.clone();
    let clock = s.clock();
    let room = s.conversation_mut().room_mut(session);
    room.open.extend(folds);
    room.flash = Some((message, clock));
    room.seek = None;
    tx.scroll_center_in(crate::view::list_key(session), key);
    tx.wake_after(std::time::Duration::from_secs_f64(FLASH + 0.1));
    true
}

/// The motion of a row that is new.
pub(crate) fn arrives() -> rune::Transition {
    motion::arrive()
}

/// Writes into the open reply field.
#[cfg(test)]
pub(crate) fn tests_reply<H: ConversationHost>(s: &mut H, session: &str, words: &str) {
    let reply = &mut s.conversation_mut().room_mut(session).reply;
    reply.as_mut().expect("a reply is being written").1 = TextEdit::new(words);
}
