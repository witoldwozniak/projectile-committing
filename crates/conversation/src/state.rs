//! What the view keeps for itself, and how it changes with what the harness says.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use host::{Field, Insert, Place};
use look::small::Small;
use look::{motion, size, space, text};
use rune::{PresentedOutcome, TextEdit, Tx};
use rune_kit::diff::DiffState;
use rune_kit::markdown;
use types::letters::plainly;
use types::tracker::{self, MessageRef, RuleState};
use types::{Attachment, Command, Item, Message, Part, Refusal, Reply, StepState, Store, Talk, Ticket, Time, Update};

use crate::actions::{self, agent_reads, corrected, remove};
use crate::files::Files;
use crate::links::Leads;
use crate::pace::Pace;
use crate::page::{Page, Sight, Source, What, is_after, is_left_out, is_older, place as place_of, rests, running};
use crate::{ConversationHost, offset};

/// How long a fold and a new row are watched after they began to move. Longer than any spring in [`motion`] takes.
const SETTLED: f64 = 1.5;
/// How long the message that somebody jumped to stands out.
const FLASH: f64 = 1.5;
/// How long a question has to be on screen before a click can answer it.
const READ: f64 = motion::TOO_SOON.as_secs_f64();
/// How long a sent message is on its way at most.
const FLIGHT: f64 = 0.8;
/// How long a button says that it copied, in seconds.
const COPIED: f64 = 2.0;
/// A second click on a file this soon belongs to the first one.
const DOUBLE_CLICK: f64 = 0.5;

/// What the view itself keeps, for every session that is drawn: folds, menus, how far it is scrolled.
#[derive(Default)]
pub struct State {
    rooms: HashMap<String, Room>,
    /// What a session has that nothing was done in.
    blank: Room,
    no_diff: DiffState,
    pub(crate) menu: Option<Menu>,
    /// What somebody looked for in the search, until the message is opened in which it was found.
    looked_for: Vec<String>,
    /// The message where that is marked.
    pub(crate) marked: Option<Marked>,
    pub(crate) pictures: Pictures,
    /// The files that the agents worked with, by the session, until its messages change. The view is made for each letter
    /// that somebody types, and a long day has many steps.
    files: RefCell<HashMap<String, Rc<Files>>>,
    /// Where the window was at the last frame.
    place: Option<Place>,
    /// Replies that the agent may not have read, by their ids.
    replies: HashMap<String, Sending>,
    /// Changes that the tracker hasn't answered yet.
    saves: HashMap<Ticket, Saving>,
    /// Reactions and bookmarks that were just given or taken back, until the records say so.
    toggles: HashMap<String, Toggle>,
    /// Records of replies that weren't sent. They go as soon as the tracker has answered whether it has them: before that
    /// there is no revision to remove.
    unwanted: HashSet<String>,
    /// Steps back and forth on their way to the harness.
    steps: HashMap<Ticket, Step>,
    /// What left the text box since the last [`poll`]: the session, the message, and the key of the field it left.
    sent: Option<(String, String, String)>,
}

/// The pictures in the rows that are drawn. Only those are read, because a conversation can have hundreds.
pub(crate) struct Pictures {
    pub small: Small,
    /// Where each of them is, by its name.
    drawn: BTreeMap<String, Attached>,
}

#[cfg(test)]
impl Pictures {
    pub fn names(&self) -> Vec<String> {
        self.drawn.keys().filter(|name| self.small.knows(name)).cloned().collect()
    }
}

impl Default for Pictures {
    fn default() -> Pictures {
        Pictures { small: Small::within([400.0, 300.0]), drawn: BTreeMap::new() }
    }
}

/// A file of a message, or of a step in it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Attached {
    pub session: String,
    pub message: String,
    pub step: Option<String>,
    pub at: usize,
}

impl Attached {
    /// The name of the picture. Its length tells when the message has another one in its place.
    pub fn name(&self, file: &Attachment) -> String {
        let (step, long) = (self.step.as_deref().unwrap_or_default(), file.data.as_ref().map_or(0, String::len));
        format!("{} {} {step} {} {long}", self.session, self.message, self.at)
    }

    fn of<'a>(&self, store: &'a Store) -> Option<&'a Attachment> {
        let messages = &store.talk(&self.session)?.messages;
        let files = match (messages.iter().rfind(|message| message.id() == self.message)?, &self.step) {
            (Message::User(message), _) => &message.files,
            (Message::Reply(reply), Some(step)) => &reply.steps().find(|known| known.id == *step)?.files,
            _ => return None,
        };
        files.get(self.at)
    }
}

/// A picture came into the rows that are drawn, or left them.
pub(crate) fn draws_picture<H: ConversationHost>(s: &mut H, name: &str, picture: Option<Attached>) {
    let drawn = &mut s.conversation_mut().pictures.drawn;
    match picture {
        Some(picture) => _ = drawn.insert(name.to_owned(), picture),
        None => _ = drawn.remove(name),
    }
}

/// Reads the pictures that are drawn. Returns whether one is here that wasn't.
fn need_pictures<H: ConversationHost>(s: &mut H) -> bool {
    let mut pictures = std::mem::take(&mut s.conversation_mut().pictures);
    let names: Vec<String> = pictures.drawn.keys().cloned().collect();
    let arrived = pictures.small.need(&names, || s.waker(), |name| pictures.drawn[name].of(s.store())?.bytes());
    s.conversation_mut().pictures = pictures;
    arrived
}

/// One session, as it is drawn.
#[derive(Default)]
pub(crate) struct Room {
    /// Turns, steps and reply threads that are open. A turn, or anything else that has nothing for the user, shows by its
    /// key here too.
    pub open: HashSet<String>,
    /// All that happened shows, and not only the messages.
    pub work: bool,
    /// What steps back put into the text box. When the messages come back, it goes: otherwise it would be sent twice.
    given: Vec<Insert>,
    /// Some messages are hidden, as far as the harness has said.
    is_rewound: bool,
    /// Those that are closing, and since when. What is in them is drawn until they have closed.
    closing: HashMap<String, f64>,
    /// New rows, and since when: they arrive, while those that are scrolled to are simply there.
    fresh: HashMap<String, f64>,
    /// The messages that fly here from the text box, and since when.
    flying: HashMap<String, f64>,
    /// How fast the answer comes that is written now.
    pub pace: Pace,
    /// How wide and how high the messages are drawn.
    pub size: (f32, f32),
    /// The message under the pointer.
    pub pointed: Option<String>,
    /// Whether a mouse did that, and not a finger.
    pub by_mouse: bool,
    pub older: Older,
    /// The top is close.
    near_top: bool,
    /// The newest messages are out of sight.
    pub behind: bool,
    /// The newest message when they were last in sight.
    pub seen: Option<String>,
    /// The row at the top of what is in sight, and how far below the top it begins.
    top: Option<(String, f32)>,
    /// The same when the person went elsewhere. `None` when they were at the end.
    left: Option<(String, f32)>,
    /// The message that the red line stands above.
    pub news: Option<String>,
    /// Up to when the person had read it, when they came and the messages hadn't arrived.
    since: Option<Time>,
    /// A message to go to as soon as it is here.
    seek: Option<String>,
    /// The message that somebody jumped to, and since when.
    pub flash: Option<(String, f64)>,
    /// The key of the button that code was copied with, and when.
    pub copied: Option<(String, f64)>,
    /// The message before the turn that the agent works on.
    live: Option<String>,
    /// The newest message that was seen.
    newest: Option<String>,
    /// The messages that are corrected, and what they say so far.
    pub edits: HashMap<String, Writing>,
    /// What is written in reply threads and wasn't sent, by the message that the thread is on.
    pub drafts: HashMap<String, TextEdit>,
    /// Suggested rules whose wording is changed, by their records, and what they say so far.
    pub wordings: HashMap<String, Writing>,
    /// What the person adds to a message that is passed on, by the message.
    pub notes: HashMap<String, TextEdit>,
    /// The newest message when a reply thread was last open, by the message that the thread is on.
    read: HashMap<String, String>,
    /// The newest message that was read when the person came. What a thread got since then is new.
    base: Option<String>,
    /// The address of a link that was pressed and is shown before it opens.
    pub leads_to: Option<Leads>,
    /// A step back or forth that would overwrite files, until the person says what to do.
    pub asks: Option<Asks>,
    /// The file cards that were opened, by the name of the tab. Such a card turns into the tab, and the tab back into it.
    pub cards: HashMap<String, Card>,
    /// One that was opened just now, with the name of the tab.
    opens: Option<(String, Card)>,
    /// The tab that was asked for last, and when.
    shown: Option<(String, f64)>,
    /// The changes of the steps that were opened.
    pub diffs: HashMap<String, DiffState>,
}

/// Going back to a message, or bringing back what that hid.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Step {
    pub session: String,
    pub way: Way,
    /// Files that may hold something of the person's can be overwritten.
    pub overwrite: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Way {
    /// What a message of the user said goes into the text box once it is done, with the files that were on it.
    Back {
        to: String,
        files: bool,
        words: Option<String>,
        /// Shared, because a question about the step has it in each of its buttons.
        attached: Arc<[Attachment]>,
        /// `/rewind` in the text box asked for it. The text box also asks the user what `/rewind` can't do without them.
        typed: bool,
    },
    Forth,
}

/// What a step would overwrite, or leave as it is.
pub(crate) struct Asks {
    pub step: Step,
    /// Changed since.
    pub files: Vec<String>,
    /// Nobody can tell who changed them.
    pub unclear: Vec<String>,
    /// The agent changed them, and they don't go back.
    pub stays: Vec<String>,
    /// No file goes back.
    pub nothing: bool,
    /// The harness's words, for when the question goes without an answer.
    pub why: String,
    /// What the user had gone back over by then.
    pub rewound: Option<String>,
    pub seen: Seen,
}

/// How long a question has been on screen. A click that was meant for what was there before must not answer it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Seen {
    #[default]
    NotYet,
    /// The next frame that is shown has it.
    Drawn,
    Shown,
    Since(f64),
    LongEnough,
}

/// A card in the chat that has a tab on the display, or had one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    pub key: String,
    pub item: Item,
    /// Whether the tab was there at the last frame.
    pub tab: bool,
}

/// Something that is written over what is there.
#[derive(Default)]
pub(crate) struct Writing {
    pub edit: TextEdit,
    /// It is on its way to the tracker. Until that has it, the words stay here.
    pub saving: bool,
}

/// A reply on its way to the agent.
pub(crate) struct Sending {
    pub ticket: Ticket,
    pub session: String,
    /// The message that its thread is on.
    pub root: String,
    /// What puts it into the thread.
    pub record: String,
    pub text: String,
}

/// Words on their way to the tracker.
pub(crate) enum Saving {
    Edit {
        session: String,
        message: String,
    },
    /// The rule as it is going to be.
    Rule {
        session: String,
        id: String,
        rule: tracker::Rule,
    },
    Note {
        session: String,
        message: String,
    },
    /// What puts a reply into its thread.
    Reply {
        record: String,
    },
}

/// A reaction or a bookmark that changes.
pub(crate) struct Toggle {
    pub tickets: Vec<Ticket>,
    pub records: Vec<String>,
    pub gives: bool,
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
    /// Where it was opened with the other mouse button. The others open out of the bar over the message.
    pub at: Option<[f32; 2]>,
    pub picked: Picked,
}

/// What a right click was on.
#[derive(Default)]
pub(crate) struct Picked {
    /// The words that are selected in the message.
    pub words: Option<String>,
    /// Where the link under the pointer leads.
    pub link: Option<String>,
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
    /// The files that the agent of `session` worked with.
    pub(crate) fn files(&self, store: &Store, session: &str, directory: &str) -> Rc<Files> {
        let Some(talk) = store.talk(session) else { return Rc::default() };
        let mut known = self.files.borrow_mut();
        if let Some(files) = known.get(session).filter(|files| files.are_in(directory)) {
            return Rc::clone(files);
        }
        let files = Rc::new(Files::of(talk, directory));
        known.insert(session.to_owned(), Rc::clone(&files));
        files
    }

    pub(crate) fn room(&self, session: &str) -> &Room {
        self.rooms.get(session).unwrap_or(&self.blank)
    }

    /// [`Room::turns`] for a card in the chat of `session`. With a second chat on the display, the same file can have a card in
    /// both, and only the one that was clicked last turns into the tab.
    pub(crate) fn turns(&mut self, session: &str, name: String, key: String, item: Item) {
        for (_, room) in self.rooms.iter_mut().filter(|(other, _)| *other != session) {
            room.cards.remove(&name);
            room.opens.take_if(|(opens, _)| *opens == name);
        }
        self.room_mut(session).turns(name, key, item);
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

    pub(crate) fn wait_for_reply(&mut self, message: String, sending: Sending) {
        self.replies.insert(message, sending);
    }

    pub(crate) fn wait_for_save(&mut self, ticket: Ticket, saving: Saving) {
        self.saves.insert(ticket, saving);
    }

    pub(crate) fn wait_for_toggle(&mut self, what: String, toggle: Toggle) {
        self.toggles.insert(what, toggle);
    }

    /// Whether `what` was just given or taken back, and the records don't say so yet. A second click would do it twice.
    pub(crate) fn toggles(&self, what: &str, store: &Store) -> bool {
        self.toggles.get(what).is_some_and(|toggle| {
            let known = toggle.records.iter().any(|id| store.records.get(id).is_some());
            known != toggle.gives
        })
    }

    /// Whether a step back or forth in `session` is on its way. A second click would take another one.
    pub(crate) fn steps_in(&self, session: &str) -> bool {
        self.steps.values().any(|step| step.session == session)
    }

    pub(crate) fn wait_for_step(&mut self, ticket: Ticket, step: Step) {
        self.steps.insert(ticket, step);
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

    /// Whether a click on the file whose tab is `name` shows it, and isn't the second one of a double click.
    pub fn shows(&mut self, name: &str, now: f64) -> bool {
        let again = self.shown.as_ref().is_some_and(|(shown, at)| shown == name && now - at < DOUBLE_CLICK);
        if !again {
            self.shown = Some((name.to_owned(), now));
        }
        !again
    }

    /// The card with the key `key` is about to turn into the tab `name`. Another one that did so before lets go of it
    /// first: two at once would turn into each other.
    pub fn turns(&mut self, name: String, key: String, item: Item) {
        if self.cards.get(&name).is_none_or(|card| card.key != key) {
            self.cards.remove(&name);
            self.opens = Some((name, Card { key, item, tab: false }));
        }
    }

    pub fn is_open(&self, fold: &str) -> bool {
        self.open.contains(fold)
    }

    /// Whether what is in `fold` has to be drawn.
    pub fn draws(&self, fold: &str) -> bool {
        self.open.contains(fold) || self.closing.contains_key(fold)
    }

    /// Whether the thread on `root` got the message `newest` after the person last looked.
    pub fn is_news(&self, talk: &Talk, root: &str, newest: &str) -> bool {
        !self.is_open(&thread_fold(root))
            && self.read.get(root).or(self.base.as_ref()).is_some_and(|read| is_after(talk, newest, read))
    }

    /// Whether the message `id` flies here from the text box.
    pub fn flies(&self, id: &str) -> bool {
        self.flying.contains_key(id)
    }

    /// Whether the row has just come.
    pub fn is_fresh(&self, row: &str) -> bool {
        self.fresh.contains_key(row)
    }
}

/// What of `session` shows.
pub(crate) fn sight<'a, H: ConversationHost>(s: &'a H, session: &str) -> Sight<'a> {
    let room = s.conversation().room(session);
    if room.work || s.settings().show_work { Sight::Work } else { Sight::Words(room) }
}

/// Whether the user has all work shown in `session`.
pub fn shows_work<H: ConversationHost>(s: &H, session: &str) -> bool {
    s.conversation().room(session).work
}

/// Shows all work in `session`, or only the messages again, also where the work of one was opened.
pub fn show_work<H: ConversationHost>(s: &mut H, session: &str, shows: bool) {
    let room = s.conversation_mut().room_mut(session);
    room.work = shows;
    if !shows {
        room.open.retain(|fold| is_kept_open(fold));
    }
}

/// Whether this fold has nothing to do with the work of the agent: a reply thread, or a long message of the user.
fn is_kept_open(fold: &str) -> bool {
    fold.starts_with("thread-") || fold.starts_with("long-")
}

/// The fold of a step of `session`.
pub(crate) fn step_fold(session: &str, step: &str) -> String {
    format!("step-{session}-{step}")
}

/// The fold of the thought at the place `at` of a reply.
pub(crate) fn thought_fold(reply: &str, at: usize) -> String {
    format!("thought-{reply}-{at}")
}

/// The fold of what a program wrote.
pub(crate) fn program_fold(message: &str) -> String {
    format!("program-{message}")
}

/// The key of a long message of the person, which is open when all of it is drawn.
pub(crate) fn long_fold(message: &str) -> String {
    format!("long-{message}")
}

/// The fold of the reply thread on the message `root`.
pub(crate) fn thread_fold(root: &str) -> String {
    format!("thread-{root}")
}

/// Who said what in `session`, for a page.
pub(crate) fn source<'a, H: ConversationHost>(s: &'a H, session: &'a str) -> Source<'a> {
    Source { store: s.store(), session }
}

/// Puts words back into the reply field that they came from, before what was typed since.
fn give_back<H: ConversationHost>(s: &mut H, session: &str, root: &str, text: &str) {
    let room = s.conversation_mut().room_mut(session);
    let typed = room.drafts.remove(root).map(|edit| edit.text.trim().to_owned()).filter(|typed| !typed.is_empty());
    let words = typed.map_or_else(|| text.to_owned(), |typed| format!("{text}\n\n{typed}"));
    room.drafts.insert(root.to_owned(), TextEdit::new(&words));
    room.open.insert(thread_fold(root));
}

/// What is written in this part and went nowhere yet, for the next window. `closes`: the window has time to hand on what is on
/// its way to the tracker, so the next one sends that by itself.
pub fn fields(state: &State, closes: bool) -> Vec<Field> {
    let of_room = |(session, room): (&String, &Room)| -> Vec<Option<Field>> {
        let on_its_way = |writing: &&Writing| closes && writing.saving;
        let replies = room.drafts.iter().map(|(root, edit)| Field::new(&["reply", session, root], &edit.text));
        let notes = room.notes.iter().map(|(message, edit)| Field::new(&["note", session, message], &edit.text));
        let edits = room.edits.iter().filter(|(_, writing)| !on_its_way(writing));
        let edits = edits.map(|(on, writing)| Field::new(&["edit", session, on], &agent_reads(&writing.edit)));
        let wordings = room.wordings.iter().filter(|(_, writing)| !on_its_way(writing));
        let wordings = wordings.map(|(rule, writing)| Field::new(&["wording", session, rule], &writing.edit.text));
        replies.chain(notes).chain(edits).chain(wordings).collect()
    };
    state.rooms.iter().flat_map(of_room).flatten().collect()
}

/// Puts back what an earlier window left in a field. `Err`: this part has no such field.
pub fn take_field(state: &mut State, field: &Field) -> Result<(), String> {
    let [kind, session, on] = field.of()[..] else { return Err(format!("nobody knows the field {:?}", field.of)) };
    let room = state.room_mut(session);
    match kind {
        "reply" => {
            let edit = room.drafts.entry(on.to_owned()).or_default();
            *edit = TextEdit::new(field.before(&edit.text));
            room.open.insert(thread_fold(on));
        }
        "note" => {
            let edit = room.notes.entry(on.to_owned()).or_default();
            *edit = TextEdit::new(field.before(&edit.text));
        }
        "edit" => {
            let there = room.edits.get(on).map_or_else(String::new, |writing| agent_reads(&writing.edit));
            let mut edit = corrected(&field.before(&there));
            edit.focused = false;
            room.edits.insert(on.to_owned(), Writing { edit, saving: false });
        }
        "wording" => {
            let there = room.wordings.get(on).map_or("", |writing| &writing.edit.text);
            let edit = TextEdit::new(field.before(there));
            room.wordings.insert(on.to_owned(), Writing { edit, saving: false });
        }
        _ => return Err(format!("nobody knows the field {:?}", field.of)),
    }
    Ok(())
}

/// Removes the record of a reply that wasn't sent.
fn forget<H: ConversationHost>(s: &mut H, record: String) {
    s.conversation_mut().unwanted.insert(record);
    sweep(s);
}

/// Removes the unwanted records that the tracker is known to have, and that no save on its way would bring back.
fn sweep<H: ConversationHost>(s: &mut H) {
    let state = s.conversation();
    let saving =
        |id: &String| state.saves.values().any(|saving| matches!(saving, Saving::Reply { record } if record == id));
    let there: Vec<String> =
        state.unwanted.iter().filter(|id| s.store().records.get(id).is_some() && !saving(id)).cloned().collect();
    for id in there {
        remove(s, &id);
        s.conversation_mut().unwanted.remove(&id);
    }
}

/// Words that are marked in a message.
pub(crate) struct Marked {
    pub on: MessageRef,
    pub words: Vec<String>,
}

/// Has the words of the search `query` marked in the message that [`seek`] goes to next.
pub fn marks<H: ConversationHost>(s: &mut H, query: &str) {
    s.conversation_mut().looked_for = query.split_whitespace().map(str::to_owned).collect();
}

/// Takes the marks away: somebody clicked or typed, so they have seen them.
pub fn unmark<H: ConversationHost>(s: &mut H) {
    s.conversation_mut().marked = None;
}

/// Goes to a message of `session`, and loads older ones until it is there.
pub fn seek<H: ConversationHost>(s: &mut H, message: &MessageRef) {
    let words = std::mem::take(&mut s.conversation_mut().looked_for);
    s.conversation_mut().marked = (!words.is_empty()).then(|| Marked { on: message.clone(), words });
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

/// Whether the view asks the person about this refusal, so that nobody else has to say it.
pub fn shows_itself<H: ConversationHost>(s: &H, update: &Update) -> bool {
    let Update::Refused { ticket, why: Refusal::Overwrites { .. } } = update else { return false };
    s.conversation().steps.get(ticket).is_some_and(|step| s.on_screen(&step.session))
}

/// The message that the user went back to.
fn rewound(store: &Store, session: &str) -> Option<String> {
    store.session(session)?.rewound_to.clone()
}

/// Whether the question about files in `session` can be answered: it was there long enough to be read, and no other window
/// has gone back or forth since.
pub(crate) fn can_answer<H: ConversationHost>(s: &H, session: &str) -> bool {
    let asks = s.conversation().room(session).asks.as_ref();
    asks.is_some_and(|asks| asks.seen == Seen::LongEnough && asks.rewound == rewound(s.store(), session))
}

/// Finds out how long the question about files is on screen, and takes it away when another window settled it.
fn watch<H: ConversationHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    let (clock, now) = (s.clock(), rewound(s.store(), session));
    let room = s.conversation_mut().room_mut(session);
    if room.asks.take_if(|asks| asks.rewound != now).is_some() {
        return true;
    }
    let Some(asks) = &mut room.asks else { return false };
    match asks.seen {
        Seen::NotYet => {
            asks.seen = Seen::Drawn;
            let session = session.to_owned();
            tx.after_presented(move |s: &mut H, outcome, tx| {
                let asks = s.conversation_mut().room_mut(&session).asks.as_mut();
                if let Some(asks) = asks.filter(|asks| asks.seen == Seen::Drawn) {
                    // The window can be hidden before it shows the frame. Then the next one counts.
                    let shown = matches!(outcome, PresentedOutcome::Presented(_));
                    asks.seen = if shown { Seen::Shown } else { Seen::NotYet };
                    tx.wake_after(std::time::Duration::from_millis(1));
                }
            });
        }
        Seen::Shown => {
            asks.seen = Seen::Since(clock);
            tx.wake_after(std::time::Duration::from_secs_f64(READ));
        }
        Seen::Since(since) if clock - since >= READ => asks.seen = Seen::LongEnough,
        // The clock can be a little behind when it wakes.
        Seen::Since(since) => tx.wake_after(std::time::Duration::from_secs_f64((READ - (clock - since)).max(0.001))),
        Seen::Drawn | Seen::LongEnough => {}
    }
    false
}

/// Takes the question about files away without an answer. What was refused is said then, so that it isn't lost.
fn give_up<H: ConversationHost>(s: &mut H, session: &str) {
    if let Some(asks) = s.conversation_mut().room_mut(session).asks.take() {
        // Elsewhere nobody would know what it is about.
        let there = s.on_screen(session);
        s.say(if there { asks.why } else { format!("In #{}: {}", s.name(session), asks.why) });
    }
}

/// Takes in what the store doesn't keep, such as the answer to a command of this part.
pub fn hear<H: ConversationHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    let clock = s.clock();
    if let Update::Messages { session, .. }
    | Update::Older { session, .. }
    | Update::Message { session, .. }
    | Update::Part { session, .. }
    | Update::MessageGone { session, .. }
    | Update::Gone(session) = update
    {
        s.conversation_mut().files.get_mut().remove(session);
    }
    match update {
        Update::Messages { session, .. } => {
            let newest = newest(s.store(), session);
            let messages = s.store().talk(session).map(|talk| talk.messages.iter().rev());
            // The answer that goes on can have grown since the messages were read before.
            let answer = messages.into_iter().flatten().find_map(|message| match message {
                Message::Reply(reply) => Some((reply.id.clone(), reply.text())),
                _ => None,
            });
            let room = s.conversation_mut().room_mut(session);
            room.older = Older::Idle;
            room.newest = newest;
            answer.into_iter().for_each(|(id, text)| room.pace.comes(&id, &text, clock));
        }
        Update::Message { session, message } => {
            let key = match &**message {
                Message::Reply(_) => before_turn(s.store(), session, message.id()),
                _ => Some(message.id().to_owned()),
            };
            let read = read_by(s, session, message);
            let newest = s.conversation().room(session).newest.as_deref();
            let talk = s.store().talk(session);
            let new = newest.zip(talk).is_none_or(|(newest, talk)| is_after(talk, message.id(), newest));
            let state = s.conversation_mut();
            if let Message::Reply(reply) = &**message {
                state.room_mut(session).pace.comes(&reply.id, &reply.text(), clock);
            }
            read.iter().for_each(|id| {
                state.replies.remove(id);
            });
            let room = state.room_mut(session);
            if new {
                room.newest = Some(message.id().to_owned());
                key.into_iter().for_each(|key| {
                    room.fresh.entry(key).or_insert(clock);
                });
                // The files may have changed since, so a yes would be to something else.
                give_up(s, session);
            }
        }
        Update::Text { session, message, text, .. } => {
            s.conversation_mut().room_mut(session).pace.comes(message, text, clock);
        }
        // After a pause without a connection, what was missed can come in one of these.
        Update::Part { session, message, content, .. } => {
            if let Part::Text { text } = &**content {
                s.conversation_mut().room_mut(session).pace.comes(message, text, clock);
            }
        }
        Update::Older { session, .. } => s.conversation_mut().room_mut(session).older = Older::Arrived,
        Update::Refused { ticket, why } => {
            let state = s.conversation_mut();
            let step = state.steps.remove(ticket);
            if let Some(Step { session, way: Way::Forth, .. }) = &step
                && let Some(room) = state.rooms.get_mut(session).filter(|room| !room.is_rewound)
            {
                // They went for good while it was asked.
                room.given.clear();
            }
            if let Some((step, Refusal::Overwrites { why, files, unclear, stays, nothing })) = step.zip(Some(why))
                && s.on_screen(&step.session)
                && !matches!(step.way, Way::Back { typed: true, .. })
            {
                let session = step.session.clone();
                let asks = Asks {
                    step,
                    files: files.clone(),
                    unclear: unclear.clone(),
                    stays: stays.clone(),
                    nothing: *nothing,
                    why: why.clone(),
                    rewound: rewound(s.store(), &session),
                    seen: Seen::NotYet,
                };
                s.conversation_mut().room_mut(&session).asks = Some(asks);
            }
            let state = s.conversation_mut();
            let reply = state.replies.iter().find(|(_, sending)| sending.ticket == *ticket).map(|(id, _)| id.clone());
            if let Some(sending) = reply.and_then(|id| state.replies.remove(&id)) {
                forget(s, sending.record);
                give_back(s, &sending.session, &sending.root, &sending.text);
            }
            let state = s.conversation_mut();
            let asked = |room: &&mut Room| matches!(&room.older, Older::Asked(asked) if asked == ticket);
            if let Some(room) = state.rooms.values_mut().find(asked) {
                room.older = Older::Refused(why.words().to_owned());
                room.seek = None;
            }
        }
        Update::Done(ticket) => {
            let step = s.conversation_mut().steps.remove(ticket);
            if let Some(Step { session, way: Way::Forth, .. }) = &step {
                let given = std::mem::take(&mut s.conversation_mut().room_mut(session).given);
                given.iter().rev().for_each(|given| s.take_out(session, given));
            }
            if let Some(Step { session, way: Way::Back { words, attached, .. }, .. }) = step {
                let (whole, named): (Vec<_>, Vec<_>) = attached.iter().cloned().partition(|file| file.data.is_some());
                let words = words.into_iter().map(Insert::Text);
                let given: Vec<Insert> = words.chain(whole.into_iter().map(Insert::Attachment)).collect();
                given.iter().cloned().for_each(|given| s.insert(&session, given, tx));
                s.conversation_mut().room_mut(&session).given.extend(given);
                if !named.is_empty() {
                    let names: Vec<String> = named.into_iter().map(|file| file.name).collect();
                    s.say(format!(
                        "{} couldn't be put back into the text box, because only the name is known. Bring the messages back \
                         if you still need it.",
                        names.join(", ")
                    ));
                }
            }
        }
        // What was hidden is gone then, and the text box is empty.
        // Another window can do that too. When this one brings them back, that is over once its own step is done.
        Update::Session(runs) => {
            let state = s.conversation_mut();
            let comes_back = state.steps.values().any(|step| step.session == runs.id && matches!(step.way, Way::Forth));
            if let Some(room) = state.rooms.get_mut(&runs.id) {
                let was = std::mem::replace(&mut room.is_rewound, runs.rewound_to.is_some());
                if was && !room.is_rewound && !comes_back {
                    room.given.clear();
                }
            }
        }
        Update::Sent { session, .. } => {
            if let Some(room) = s.conversation_mut().rooms.get_mut(session) {
                room.given.clear();
            }
        }
        Update::NotSent { session, message, .. } => {
            if let Some(sending) = s.conversation_mut().replies.remove(message) {
                forget(s, sending.record);
                // The text box of the session gets back every message that didn't arrive. Only without one do the words
                // go back to where they were written, so that nobody sends them twice.
                if s.draft(session).is_none() {
                    give_back(s, &sending.session, &sending.root, &sending.text);
                }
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

/// Takes in what the tracker says about a change of this part. New records are in the store already, and the window says
/// what was refused.
pub fn hear_tracker<H: ConversationHost>(s: &mut H, update: &tracker::Update, _: &mut Tx) {
    // A change that the records show is over. Otherwise it would seem to wait again once another window undoes it.
    let seen: Vec<String> = {
        let (state, store) = (s.conversation(), s.store());
        state.toggles.keys().filter(|what| !state.toggles(what, store)).cloned().collect()
    };
    seen.iter().for_each(|what| {
        s.conversation_mut().toggles.remove(what);
    });
    let state = s.conversation_mut();
    match update {
        tracker::Update::Done(ticket) => match state.saves.remove(ticket) {
            Some(Saving::Edit { session, message }) => {
                state.room_mut(&session).edits.remove(&message);
            }
            Some(Saving::Rule { session, id, rule }) => {
                state.room_mut(&session).wordings.remove(&id);
                // Not before: if the tracker didn't take the new one, the old one would be off and nothing in its place.
                if rule.state == RuleState::On {
                    let off = types::rules::switched_off(&s.store().records, &id, &rule);
                    off.into_iter().for_each(|change| _ = s.save(change));
                }
            }
            Some(Saving::Note { session, message }) => {
                state.room_mut(&session).notes.remove(&message);
            }
            Some(Saving::Reply { .. }) | None => {}
        },
        // The words are still where they were written, and can be sent again.
        tracker::Update::Refused { ticket, why } => {
            state.toggles.retain(|_, toggle| !toggle.tickets.contains(ticket));
            match state.saves.remove(ticket) {
                Some(Saving::Edit { session, message }) => {
                    let edit = state.room_mut(&session).edits.get_mut(&message);
                    edit.into_iter().for_each(|edit| edit.saving = false);
                }
                Some(Saving::Rule { session, id, .. }) => {
                    let edit = state.room_mut(&session).wordings.get_mut(&id);
                    edit.into_iter().for_each(|edit| edit.saving = false);
                }
                Some(Saving::Note { session, message }) if state.menu.is_none() => {
                    state.menu =
                        Some(Menu { session, message, kind: Kind::Forward, at: None, picked: Picked::default() });
                }
                // Without a clear answer it may still turn up.
                Some(Saving::Reply { record }) if !matches!(why, Refusal::Unsure(_)) => {
                    state.unwanted.remove(&record);
                }
                Some(Saving::Note { .. } | Saving::Reply { .. }) | None => {}
            }
        }
        // After a break in the connection, the records alone count.
        tracker::Update::All(_) => state.toggles.clear(),
        _ => {}
    }
    sweep(s);
}

/// The replies of the user that the agent has read, now that it says `message`: those that stand before it. One that waits
/// for the turn before it isn't among the messages yet.
fn read_by<H: ConversationHost>(s: &H, session: &str, message: &Message) -> Vec<String> {
    let Some(talk) = s.store().talk(session).filter(|_| matches!(message, Message::Reply(_))) else {
        return Vec::new();
    };
    let before = talk.messages.iter().take_while(|known| known.id() != message.id());
    before.map(Message::id).filter(|id| s.conversation().replies.contains_key(*id)).map(str::to_owned).collect()
}

fn newest(store: &Store, session: &str) -> Option<String> {
    store.talk(session)?.messages.last().map(|message| message.id().to_owned())
}

/// The key of the turn that `reply` begins, if it does.
fn before_turn(store: &Store, session: &str, reply: &str) -> Option<String> {
    let messages = &store.talk(session)?.messages;
    let at = messages.iter().rposition(|message| message.id() == reply)?;
    let before = messages[..at].iter().rfind(|message| !is_left_out(message));
    match before {
        Some(Message::Reply(_)) => None,
        Some(before) => Some(format!("turn-{}", before.id())),
        None => Some("turn-".to_owned()),
    }
}

/// The turn that the agent works on, by its key.
fn live(store: &Store, session: &str) -> Option<String> {
    let talk = store.talk(session).filter(|_| store.works(session))?;
    if rests(&talk.messages) {
        return None;
    }
    let until = running(talk).unwrap_or(talk.messages.len());
    let ends = |message: &&Message| !matches!(message, Message::Reply(_)) && !is_left_out(message);
    let before = talk.messages[..until].iter().rfind(ends);
    Some(format!("turn-{}", before.map_or("", Message::id)))
}

/// The message `message` of `session` left the field with the key `field` just now. Nothing happens to it here: [`poll`]
/// shows it on its way, if it stands in the conversation by then.
pub fn sent<H: ConversationHost>(s: &mut H, session: &str, message: &str, field: &str) {
    s.conversation_mut().sent = Some((session.into(), message.into(), field.into()));
}

/// Lets a message that was just sent fly from its field to its place. Rune runs [`poll`] between the click that sent it
/// and the next frame, so it is the same change that empties the field and brings the message. One that waits for the
/// agent, or was refused, isn't in the conversation and stays where it is.
fn fly<H: ConversationHost>(s: &mut H, tx: &mut Tx) {
    let Some((session, message, field)) = s.conversation_mut().sent.take() else { return };
    let talk = s.store().talk(&session);
    let said = talk.and_then(|talk| talk.messages.iter().rfind(|known| known.id() == message));
    let Some(Message::User(said)) = said else { return };
    // Whoever reads further up comes to it.
    tx.scroll_to_bottom(crate::view::list_key(&session));
    let (words, clock) = (said.text.trim().to_owned(), s.clock());
    let room = s.conversation_mut().room_mut(&session);
    // The words of a long one would lie over the text box while somebody types on.
    if !room.behind && !words.is_empty() && height(&words, room.size.0) <= room.size.1 / 3.0 {
        room.flying.insert(message.clone(), clock);
        tx.motion(motion::SEND);
        tx.launch(field, crate::view::sent_key(&message));
        tx.wake_after(std::time::Duration::from_secs_f64(FLIGHT + 0.01));
    }
}

/// About how high `words` are among messages that are `width` wide. Their lines are no longer than one can follow.
pub(crate) fn height(words: &str, width: f32) -> f32 {
    let beside = 2.0 * space::L + size::PICTURE + space::L;
    let wide = (width - beside).min(text::MEASURE);
    let letters = (wide / (text::LETTER * text::PROSE.size)).max(1.0) as usize;
    let lines: usize = words.lines().map(|line| line.chars().count().div_ceil(letters).max(1)).sum();
    lines as f32 * text::PROSE.line_height
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ConversationHost>(s: &mut H, tx: &mut Tx) -> bool {
    let place = s.place();
    let came = s.conversation().place.as_ref() != Some(&place);
    if came {
        enter(s, place);
    }
    fly(s, tx);
    let sessions: Vec<String> = s.conversation().rooms.keys().cloned().collect();
    sessions.iter().fold(came, |changed, session| tend(s, session, tx) | changed) | need_pictures(s)
}

/// The window went somewhere else.
fn enter<H: ConversationHost>(s: &mut H, place: Place) {
    if let Some(Place::Session(left) | Place::Message(MessageRef { session: left, .. })) =
        s.conversation().place.clone()
    {
        let room = s.conversation_mut().room_mut(&left);
        room.left = room.top.take().filter(|_| room.behind);
    }
    if let Place::Message(message) = &place {
        seek(s, message);
        s.conversation_mut().room_mut(&message.session).left = None;
    }
    if let Place::Session(session) | Place::Message(MessageRef { session, .. }) = &place {
        let since = s.store().session(session).filter(|known| known.unread()).and_then(|known| known.viewed);
        let room = s.conversation_mut().room_mut(session);
        (room.news, room.since) = (None, since);
    }
    let left: Vec<String> = s.conversation().rooms.keys().filter(|room| !s.on_screen(room)).cloned().collect();
    left.iter().for_each(|session| give_up(s, session));
    let state = s.conversation_mut();
    // A tab that goes with its session doesn't turn into a card of another one.
    state.rooms.values_mut().for_each(|room| (room.cards, room.opens) = (HashMap::new(), None));
    state.menu = None;
    state.place = Some(place);
}

/// What time and new messages change in one session.
fn tend<H: ConversationHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    let clock = s.clock();
    let live = live(s.store(), session);
    let idle = s.store().session(session).and_then(|known| known.idle);
    let since = s.conversation().room(session).since;
    let loaded = s.store().talk(session).filter(|talk| talk.loaded);
    let only_messages = matches!(sight(s, session), Sight::Words(_));
    let news = since.zip(loaded).map(|(since, talk)| {
        // Nobody comes to see what isn't shown.
        let says = |reply: &Reply| match only_messages {
            true => {
                let fails = |step: &types::Step| matches!(step.state, StepState::Failed | StepState::Denied);
                let broke_off = reply.completed.is_none() && live.is_none();
                reply.speaks() || reply.failure.is_some() || broke_off || reply.steps().any(fails)
            }
            false => !reply.is_quiet(),
        };
        let new = |message: &&Message| matches!(message, Message::Reply(reply) if reply.created > since && says(reply));
        // How a run ended has no time of its own. The last one ended when the session came to rest.
        let ended = || {
            let last = talk.messages.iter().rfind(|message| !crate::page::is_left_out(message));
            let fails =
                |last: &&Message| matches!(last, Message::Notice(last) if last.ends_turn && last.failure.is_some());
            last.filter(fails).filter(|_| idle.is_some_and(|idle| idle > since))
        };
        talk.messages.iter().find(new).or_else(ended).map(|message| message.id().to_owned())
    });
    let newest = loaded.and_then(|talk| talk.messages.last()).map(|message| message.id().to_owned());
    // Before the first new message stands the last one that was read.
    let read = match news.as_ref().and_then(Option::as_ref).zip(loaded) {
        Some((news, talk)) => {
            let at = place_of(talk, news);
            Some(at.checked_sub(1).map_or(String::new(), |at| talk.messages[at].id().to_owned()))
        }
        None => newest.clone(),
    };
    let rewound = s.store().session(session).and_then(|session| session.rewound_to.as_deref()).zip(loaded);
    let cards = &s.conversation().room(session).cards;
    let tabs: Vec<(String, bool)> =
        cards.iter().map(|(name, card)| (name.clone(), s.has_tab(session, &card.item))).collect();
    let hides_older = rewound.is_some_and(|(to, talk)| is_older(talk, to));
    let room = s.conversation_mut().room_mut(session);
    let mut changed = false;
    if room.since.is_none() || news.is_some() {
        room.base = room.base.take().or(read);
    }
    // What stands in an open thread is read.
    if let Some(newest) = newest {
        for root in room.open.iter().filter_map(|fold| fold.strip_prefix("thread-")) {
            room.read.insert(root.to_owned(), newest.clone());
        }
    }
    if let Some(news) = news {
        (room.news, room.since) = (news, None);
        changed = true;
    }
    if let Some((name, card)) = room.opens.take() {
        room.cards.insert(name, card);
        changed = true;
    }
    for (name, tab) in tabs {
        // What the display says comes from outside, and Rune would show that at once.
        if room.cards.get_mut(&name).is_some_and(|card| std::mem::replace(&mut card.tab, tab) != tab) {
            tx.animated();
            changed = true;
        }
    }
    if room.live != live {
        // The turn that ended folds itself.
        if let Some(done) = std::mem::replace(&mut room.live, live).filter(|_| !only_messages) {
            room.closing.insert(done, clock);
        }
        changed = true;
    }
    let gone = |since: &mut f64| clock - *since > SETTLED;
    let moving = room.closing.len() + room.fresh.len();
    room.closing.retain(|_, since| !gone(since));
    room.fresh.retain(|_, since| !gone(since));
    let left = room.closing.len() + room.fresh.len();
    changed |= left < moving;
    if left > 0 {
        tx.wake_after(std::time::Duration::from_secs_f64(SETTLED + 0.1));
    }
    let fly = room.flying.len();
    room.flying.retain(|_, since| clock - *since <= FLIGHT);
    changed |= room.flying.len() != fly;
    changed |= room.flash.take_if(|(_, since)| clock - *since > FLASH).is_some();
    changed |= room.copied.take_if(|(_, since)| clock - *since > COPIED).is_some();
    match room.older {
        Older::Arrived => (room.older, changed) = (Older::Idle, true),
        // What the user went back over has to be there, to be counted and brought back.
        Older::Idle if room.near_top || hides_older => {
            ask_older(s, session);
            changed |= matches!(s.conversation().room(session).older, Older::Asked(_));
        }
        _ => {}
    }
    changed | watch(s, session, tx) | sought(s, session, tx) | returns(s, session, tx)
}

/// The button with the key `button` copied something, and says so for a moment.
pub(crate) fn copied<H: ConversationHost>(s: &mut H, session: &str, button: &str, tx: &mut Tx) {
    let clock = s.clock();
    s.conversation_mut().room_mut(session).copied = Some((button.to_owned(), clock));
    tx.wake_after(std::time::Duration::from_secs_f64(COPIED + 0.1));
}

/// Notes the row at the top while the person scrolls. Once they are elsewhere, nobody knows it any more.
pub(crate) fn note_top<H: ConversationHost>(session: &str, tx: &mut Tx) {
    let session = session.to_owned();
    tx.live_only();
    tx.read_anchor(crate::view::rows_key(&session), move |s: &mut H, row, tx| {
        s.conversation_mut().room_mut(&session).top = row;
        tx.live_only();
    });
}

/// Goes to where the person was before they went elsewhere, and notes what they have seen.
fn returns<H: ConversationHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    let Some(talk) = s.store().talk(session).filter(|talk| talk.loaded && s.on_screen(session)) else { return false };
    let newest = talk.messages.last().map(|message| message.id().to_owned());
    let (room, older) = (s.conversation().room(session), talk.older);
    let Some((row, below)) = room.left.clone() else {
        if !room.behind && room.seen != newest {
            s.conversation_mut().room_mut(session).seen = newest;
        }
        return false;
    };
    let rows = |sight| Page::new(&source(s, session), sight, None, offset(s)).rows;
    let shown = rows(sight(s, session));
    let is_there = shown.iter().any(|known| known.key == row);
    // It can be work that was hidden since. Then what stood above it is close enough.
    let (row, is_there) = if is_there {
        (row, true)
    } else {
        let all = rows(Sight::Work);
        let at = all.iter().position(|known| known.key == row);
        let above =
            at.and_then(|at| all[..at].iter().rev().find(|known| shown.iter().any(|shown| shown.key == known.key)));
        above.map_or((row, false), |above| (above.key.clone(), true))
    };
    if !is_there && older {
        ask_older(s, session);
        return false;
    }
    let room = s.conversation_mut().room_mut(session);
    room.left = None;
    if is_there {
        room.behind = true;
        let key = format!("{}/{row}", crate::view::rows_key(session));
        tx.scroll_to_anchor(rune::ScrollAnchor::from_viewport_offset(key, below.into()));
    }
    is_there
}

/// Where the `words` stand in the Markdown `source` of a message as it is drawn, in bytes, the first one first.
pub(crate) fn found_in(source: &str, words: &[String]) -> Vec<Vec<std::ops::Range<usize>>> {
    let source = &*crate::bounds::within(source.trim());
    let case = markdown::Case::Folded(<_>::default());
    let as_drawn = markdown::Dialect::new().hard_breaks(true).html_as_text(true);
    let mut found: Vec<_> = words
        .iter()
        .flat_map(|word| markdown::find_with(source, word, case, as_drawn))
        .filter(|at| !at.is_empty())
        .collect();
    found.sort_by_key(|at| at[0].start);
    found
}

/// The folds of the steps and thoughts of `reply` that have one of the `words`.
fn holding(session: &str, reply: &Reply, words: &[String]) -> Vec<String> {
    let words: Vec<String> = words.iter().map(|word| plainly(word)).collect();
    let has = |text: &str| {
        let text = plainly(text);
        words.iter().any(|word| text.contains(word))
    };
    let folds = reply.parts.iter().enumerate().filter_map(|(at, part)| match part {
        Part::Step(step) => has(&step.searched()).then(|| step_fold(session, &step.id)),
        Part::Reasoning { text, .. } => has(text).then(|| thought_fold(&reply.id, at)),
        Part::Text { .. } => None,
    });
    folds.collect()
}

/// Goes to the message that is looked for, or loads more.
fn sought<H: ConversationHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    let Some(message) = s.conversation().room(session).seek.clone() else { return false };
    let Some(talk) = s.store().talk(session).filter(|talk| talk.loaded) else { return false };
    let page = Page::new(&source(s, session), Sight::Work, None, offset(s));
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
    // It can be in the part of a long message that isn't drawn.
    let mut folds: Vec<String> = thread.map(thread_fold).into_iter().chain([long_fold(&message)]).collect();
    folds.push(program_fold(&message));
    let looked_for = s.conversation().marked.as_ref().filter(|marked| marked.on.message == message);
    let looked_for = looked_for.map(|marked| marked.words.as_slice()).unwrap_or_default();
    let mut at_step = None;
    match &row.what {
        What::Turn(turn) => {
            let reply = turn.replies(talk).find(|reply| reply.id == message);
            let says = actions::words(s, &actions::On::new(session, &message)).unwrap_or_default();
            // What the user looked for can stand in the work behind the words.
            let (plain, stands) = (plainly(&says), |text: &str, word: String| !found_in(text, &[word]).is_empty());
            let is_said = looked_for.iter().all(|word| stands(&says, word.clone()) || stands(&plain, plainly(word)));
            let reply = reply.filter(|reply| !reply.speaks() || !is_said);
            let inside = reply.map(|reply| (reply.speaks(), holding(session, reply, looked_for)));
            // Words can also stand where nobody sees them, such as in the address of a link.
            if let Some((_, inside)) = inside.filter(|(speaks, inside)| !speaks || !inside.is_empty()) {
                at_step = inside.first().cloned();
                folds.extend(inside);
                folds.extend([row.key.clone(), format!("all-{}", row.key)]);
            }
        }
        // It has nothing for the user, and shows because they came for it.
        _ => {
            let shown = Page::new(&source(s, session), sight(s, session), None, offset(s));
            folds.extend(shown.find(talk, &message).is_none().then(|| row.key.clone()));
        }
    }
    let key = around.key.clone();
    let flashes = message.clone();
    let on = actions::On::new(session, &message);
    let marked = s.conversation().marked.as_ref().filter(|marked| marked.on == on.0);
    let first_mark = marked
        .is_some_and(|marked| actions::words(s, &on).is_some_and(|says| !found_in(&says, &marked.words).is_empty()));
    let root = thread.map(str::to_owned);
    let clock = s.clock();
    let room = s.conversation_mut().room_mut(session);
    room.open.extend(folds);
    root.into_iter().for_each(|root| {
        room.drafts.entry(root).or_default();
    });
    room.flash = Some((message, clock));
    room.seek = None;
    // In a long message the word can stand far from the middle.
    let key = match at_step {
        Some(step) => format!("{key}/{step}"),
        None if first_mark => format!("{key}/{}", crate::view::first_mark(&flashes)),
        None => key,
    };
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
    let mut drafts = s.conversation_mut().room_mut(session).drafts.values_mut();
    *drafts.next().expect("a reply is being written") = TextEdit::new(words);
}
