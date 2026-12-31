use std::collections::{BTreeMap, BTreeSet};

use rune::TextEdit;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use types::agents::PermissionMode;
use types::{Attachment, COORDINATOR, Deleted, ModelChoice, Prompt, Refusal, Session};

use crate::written::{Attached, Chip, Written};

/// What the person is writing in one conversation. It stays with the conversation while they look at another.
///
/// Everything that changes what somebody wrote goes through here, and keeps to this:
///
/// - What is in the text box is replaced by what the person does there, and by nothing else.
/// - A message that comes back while the text box is in use waits in [`Self::unsent`], as a message of its own. One that
///   may have arrived always does, so that it doesn't go out a second time by itself.
/// - A message that goes out with another choice once the agent is done is kept in [`Self::later`], behind the harness's
///   own queue. It leaves only when it is sent, taken back, or handed on as a message that wasn't sent.
/// - A message of the queue that is being changed has a text area of its own. What comes in meanwhile goes to the
///   person's own message, which is kept with its caret and its undo steps until the change is over.
pub struct Draft {
    pub session: String,
    /// The folder the session works in, or will.
    pub directory: String,
    /// The text area as it is on screen.
    pub edit: TextEdit,
    /// What goes out with the text.
    pub files: Vec<Attached>,
    /// What was picked for the next message.
    pub pick: Picked,
    /// Why the message in the text box wasn't sent.
    pub problem: Option<String>,
    /// Something to know until the person sends a message or looks elsewhere.
    pub notice: Option<String>,
    /// The words of a dictation go into the text area.
    pub(crate) listens: bool,
    /// What the window knew last of the conversation. It may be deleted while no window is open.
    known: Option<Known>,
    /// Something was written since it was last kept for the next window.
    pub(crate) touched: bool,
    /// The conversation that this one stands in for, because the harness no longer has it.
    pub(crate) instead_of: Option<String>,
    /// That one, for as long as the user has to be told where the words come from: until they are gone from here, or the
    /// user has read it.
    pub(crate) was_in: Option<Deleted>,
    /// It began in the place of a conversation that was deleted. The user didn't start it to have another Coordinator.
    replaces: bool,
    /// It begins as the project's main channel in the place of the one that is there.
    afresh: bool,
    /// What went out with a message and isn't confirmed by [`types::Update::Session`] yet.
    unconfirmed: Picked,
    change: Option<Change>,
    /// The earlier message that was brought back, as its id and its text. Any change to it makes it a draft.
    recalled: Option<(String, String)>,
    /// Messages on their way to the harness, by id. The ids grow.
    outbox: BTreeMap<String, Written>,
    /// Messages that the harness has, whole, until the agent has read them: up to then they can still come back, such as
    /// when the person stops the agent.
    taken: BTreeMap<String, Written>,
    /// What was picked for single ones of these two, by their ids. It comes back with them.
    picked_for: BTreeMap<String, Picked>,
    unsent: Vec<Unsent>,
    /// Messages that wait here because the harness can't keep their choices for them, the next one first.
    later: Vec<Later>,
    /// The person stopped the agent, so none of those goes out by itself until they send something or go on. The turn can
    /// have ended well just before.
    pub(crate) stopped: bool,
    /// The ids of the messages that came back. The harness can say so again.
    back: BTreeSet<String>,
    /// The number of the next one of those.
    next: u64,
    /// Whether the harness had this conversation when it was last heard of. Its list comes later than the drafts.
    pub(crate) begun: bool,
    /// The harness took a message here, or had the conversation before this window opened it.
    took: bool,
    /// Before that it refused one. Then it takes the conversation away again, and the user never saw it begin.
    refused_first: bool,
    /// The ids of the queue as it was last drawn.
    queue: Vec<String>,
    rows: Rows,
    /// What another version of this program kept with the draft.
    unknown: Map<String, Value>,
}

impl Picked {
    /// Whether this changes something about the session `runs`.
    pub(crate) fn changes(&self, runs: &Session) -> bool {
        self.agent.is_some() && self.agent != runs.agent
            || self.model.is_some() && self.model != runs.model
            || self.permissions.is_some() && self.permissions != runs.permissions
    }

    /// What a message that waited goes out with, when the agent may do this `now`. It never gives more by itself: nothing
    /// is left of a choice that lets the agent do more than now. One that names no mode was made when the conversation was
    /// "as set up", and that can't be asked for again once a mode was picked, so it asks first.
    pub(crate) fn within(&self, now: Option<PermissionMode>) -> Picked {
        let rank = |mode| match mode {
            PermissionMode::AskFirst => 0,
            PermissionMode::AcceptEdits => 1,
            PermissionMode::Auto => 2,
            PermissionMode::FullAccess => 3,
        };
        match (self.permissions, now) {
            _ if *self == Picked::default() => Picked::default(),
            (None, Some(_)) => Picked { permissions: Some(PermissionMode::AskFirst), ..self.clone() },
            (Some(mode), now) if rank(mode) > now.map_or(0, rank) => Picked::default(),
            _ => self.clone(),
        }
    }

    /// The same choice for a message that waits from now on, with the mode that holds `now` if it names none.
    fn at(self, now: Option<PermissionMode>) -> Picked {
        if self == Picked::default() { self } else { Picked { permissions: self.permissions.or(now), ..self } }
    }

    /// This, and what it leaves open from `other`.
    pub(crate) fn or(self, other: Picked) -> Picked {
        Picked {
            agent: self.agent.or(other.agent),
            model: self.model.or(other.model),
            permissions: self.permissions.or(other.permissions),
        }
    }
}

/// Whether the rows above the text box stand still. A click that comes right after they moved was meant for another one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Rows {
    #[default]
    Still,
    /// Since the last frame.
    Moved,
    /// Since then, by the clock of the window.
    Since(f64),
}

impl Rows {
    /// Returns when they stand still, unless they do.
    pub fn tick(&mut self, now: f64) -> Option<f64> {
        *self = match *self {
            Rows::Moved => Rows::Since(now),
            Rows::Since(since) if now >= since + SETTLES => Rows::Still,
            same => same,
        };
        if let Rows::Since(since) = self { Some(*since + SETTLES) } else { None }
    }
}

/// Seconds until rows that moved take a click again.
const SETTLES: f64 = 0.5;
/// Seconds in which something that was thrown away can be taken back.
const UNDO: f64 = 10.0;

/// Who answers the next message, and with what. `None` leaves it as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picked {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionMode>,
}

/// A message of the queue that is being changed. Its text is in [`Draft::edit`], and here is what was there before.
struct Change {
    message: String,
    /// What it was in the queue, without its files.
    was: Written,
    edit: TextEdit,
    files: Vec<Attached>,
}

/// A message that goes out when the agent is done, and with what.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Later {
    pub id: String,
    pub written: Written,
    pub pick: Picked,
}

/// Something written that isn't in the text box and didn't get anywhere else.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unsent {
    /// Stays the same while others come and go.
    #[serde(skip)]
    pub(crate) id: u64,
    pub written: Written,
    /// Why it stands here, in a sentence.
    pub why: String,
    /// What was picked for it in another window. It shows, and holds only for this message.
    pub(crate) pick: Picked,
    /// The harness may have it, as the message with this id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) maybe: Option<String>,
    #[serde(skip)]
    pub(crate) stands: Stands,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Stands {
    #[default]
    Waits,
    /// It may arrive twice. The person was asked whether to send it all the same.
    Asks,
    /// It was thrown away, at this time by the clock of the window once a frame was drawn, and can still be taken back.
    Thrown(Option<f64>),
}

impl Unsent {
    pub(crate) fn is_thrown(&self) -> bool {
        matches!(self.stands, Stands::Thrown(_))
    }
}

/// What stays when the window closes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Saved {
    pub session: String,
    /// The window that it belongs to, see `keep.rs`.
    pub window: String,
    directory: String,
    begun: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    was_in: Option<Deleted>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    replaces: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    afresh: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    known: Option<Known>,
    written: Written,
    /// Why that wasn't sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unsent: Vec<Unsent>,
    pick: Picked,
    #[serde(flatten)]
    unknown: Map<String, Value>,
}

/// What a window has to know of a conversation for the time when that is gone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub name: Option<String>,
    /// The folder for a conversation in its place. That of a thread can be a worktree which goes with its task.
    pub folder: String,
}

/// What to do about a message that may have arrived.
const LOOK: &str = "Look for it in the conversation before you send it again.";

/// What a reason begins with where nothing else says it.
pub(crate) const NOT_SENT: &str = "Your message wasn't sent: ";
/// The same for what the user never sent.
pub(crate) const NOT_TRIED: &str = "You didn't send this.";
/// Why it stands here when it was taken out of the queue.
const REMOVED: &str = "You removed it from the queue.";

/// Why something can't be done with the text box now.
pub(crate) const CHANGES: &str = "Finish editing the queued message first.";
pub(crate) const LISTENS: &str = "Finish the dictation first.";

impl Draft {
    pub fn new(session: String, directory: String) -> Draft {
        Draft {
            session,
            directory,
            edit: TextEdit::new(""),
            files: Vec::new(),
            pick: Picked::default(),
            problem: None,
            notice: None,
            listens: false,
            known: None,
            touched: false,
            instead_of: None,
            was_in: None,
            replaces: false,
            afresh: false,
            unconfirmed: Picked::default(),
            change: None,
            recalled: None,
            outbox: BTreeMap::new(),
            taken: BTreeMap::new(),
            picked_for: BTreeMap::new(),
            unsent: Vec::new(),
            later: Vec::new(),
            stopped: false,
            back: BTreeSet::new(),
            next: 0,
            took: false,
            refused_first: false,
            begun: false,
            queue: Vec::new(),
            rows: Rows::Still,
            unknown: Map::new(),
        }
    }

    // What there is

    pub fn has_text(&self) -> bool {
        !self.edit.text.trim().is_empty()
    }

    /// Whether there is nothing in the text box to send.
    pub fn box_is_empty(&self) -> bool {
        !self.has_text() && self.files.is_empty()
    }

    /// Whether nothing is here that the person wrote and nobody received.
    pub fn is_empty(&self) -> bool {
        self.box_is_empty()
            && self.change.is_none()
            && self.outbox.is_empty()
            && self.later.is_empty()
            && self.waiting().next().is_none()
    }

    /// What the window knew last of the conversation, also in an earlier window.
    pub fn known(&self) -> Option<&Known> {
        self.known.as_ref()
    }

    pub fn know(&mut self, known: Known) {
        if self.known.as_ref() != Some(&known) {
            self.known = Some(known);
            self.touched = true;
        }
    }

    /// Whether the harness had this conversation when it was last heard of.
    pub fn has_begun(&self) -> bool {
        self.begun
    }

    /// The harness has this conversation, whatever its list says.
    pub fn begin(&mut self) {
        (self.begun, self.took) = (true, true);
    }

    /// Whether the conversation never got further than a first message that was refused.
    pub fn never_began(&self) -> bool {
        self.refused_first && !self.took
    }

    /// Whether a message is on its way.
    pub fn sending(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// Whether a message didn't get to the harness.
    pub fn unsent(&self) -> bool {
        self.waiting().next().is_some() || self.problem.is_some() && !self.box_is_empty()
    }

    /// The messages that wait here because the text box was in use when they came back.
    pub fn waiting(&self) -> impl Iterator<Item = &Unsent> {
        self.unsent.iter().filter(|unsent| !unsent.is_thrown())
    }

    /// The same with those that were thrown away a moment ago.
    pub(crate) fn listed(&self) -> &[Unsent] {
        &self.unsent
    }

    /// Whether the rows above the text box can take a click.
    pub(crate) fn is_still(&self) -> bool {
        self.rows == Rows::Still
    }

    /// What is in the text box.
    pub fn written(&self) -> Written {
        Written::of(&self.edit, &self.files)
    }

    /// The message of the queue that is being changed.
    pub fn changing(&self) -> Option<&str> {
        self.change.as_ref().map(|change| &*change.message)
    }

    /// The message that was brought back, as long as nobody changed it.
    pub(crate) fn recalled(&self) -> Option<&str> {
        let (id, text) = self.recalled.as_ref()?;
        (self.files.is_empty() && *text == self.edit.text).then_some(id)
    }

    /// Everything the person wrote that isn't in the conversation, in order: messages that came back, those on their way,
    /// and what is in the text box. A message that is being changed is in the queue, so only a change to it counts.
    pub fn unarrived(&self) -> Vec<Written> {
        let unsent = self.waiting().map(|unsent| unsent.written.clone());
        let going = self.outbox.values().cloned();
        let later = self.later_now().into_iter().map(|later| later.written);
        let mut all: Vec<Written> = unsent.chain(going).chain(later).chain(self.lost_change()).collect();
        all.push(self.own());
        all.retain(|written| !written.is_empty());
        all
    }

    /// The same, only looked at: its texts and files. The window asks for every draft in each frame, and a file can have
    /// many megabytes.
    fn looked_at(&self) -> Vec<(&str, &[Attached])> {
        let changed = self.changed().is_some();
        let here = (&*self.edit.text, &*self.files);
        let unsent = self.waiting().map(|unsent| &unsent.written);
        let whole = unsent.chain(self.outbox.values()).map(|written| (&*written.text, &*written.files));
        let later = self.later.iter().map(|later| {
            let is_changed = changed && Some(&*later.id) == self.changing();
            (if is_changed { here.0 } else { &*later.written.text }, &*later.written.files)
        });
        let lost = (changed && !self.keeps(self.changing())).then_some(here);
        let own = self.change.as_ref().map_or(here, |change| (&*change.edit.text, &*change.files));
        whole.chain(later).chain(lost).chain([own]).collect()
    }

    /// How often `chip` stands in what nobody received yet.
    pub(crate) fn names(&self, chip: &Chip) -> usize {
        self.unarrived().iter().flat_map(|written| &written.chips).filter(|(.., one)| one == chip).count()
    }

    pub fn unarrived_text(&self) -> String {
        self.unarrived().into_iter().map(|written| written.text).collect::<Vec<_>>().join("\n\n")
    }

    /// What other parts of the window need to know of it.
    pub fn summary(&self) -> types::Draft {
        let all = self.looked_at();
        let line = |(text, _): &(&str, _)| text.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned);
        let file = || all.iter().flat_map(|(_, files)| *files).next().map(|file| file.name.clone());
        types::Draft {
            session: self.session.clone(),
            directory: self.directory.clone(),
            words: all.iter().find_map(line).or_else(file),
            unsent: self.unsent(),
            was_in: self.was_in.clone(),
            replaces: self.replaces && self.pick.agent.as_deref().is_none_or(|agent| agent == COORDINATOR),
            afresh: self.afresh,
        }
    }

    /// One that begins as the project's main channel in the place of the one that is there.
    pub fn afresh(self) -> Draft {
        Draft { afresh: true, ..self }
    }

    pub fn is_afresh(&self) -> bool {
        self.afresh
    }

    /// Lets go of where the words come from once none of them is here any more. Returns whether it did.
    pub(crate) fn forget_deleted(&mut self) -> bool {
        let gone = self.was_in.is_some() && self.own().is_empty() && self.unsent.is_empty() && self.later.is_empty();
        if gone {
            self.was_in = None;
            self.touched = true;
        }
        gone
    }

    /// The person's own message, whatever is on screen.
    fn own(&self) -> Written {
        match &self.change {
            Some(change) => Written::of(&change.edit, &change.files),
            None => self.written(),
        }
    }

    /// What was made of the message of the queue, when it is another than before.
    fn changed(&self) -> Option<Written> {
        let change = self.change.as_ref()?;
        Some(self.written()).filter(|written| *written != change.was)
    }

    /// The same, when it would be lost with the message that it belongs to.
    fn lost_change(&self) -> Option<Written> {
        self.changed().filter(|_| !self.keeps(self.changing()))
    }

    /// Whether the person's own message can be handled as a whole: put aside, replaced by another, or started with a
    /// command. Otherwise why not.
    pub(crate) fn ready(&self) -> Result<(), &'static str> {
        match (&self.change, self.listens) {
            (_, true) => Err(LISTENS),
            (Some(_), _) => Err(CHANGES),
            _ => Ok(()),
        }
    }

    // What the person does

    /// Puts `written` into the empty text area. It can be undone, and what was undone before still can.
    fn fill(&mut self, written: Written) {
        debug_assert!(self.box_is_empty() || self.recalled.is_some());
        self.edit.undo_group(|edit| {
            edit.set_selection(0, edit.text.len());
            edit.insert("");
            written.write_into(edit);
        });
        self.files = written.files;
        self.recalled = None;
        self.touched = true;
    }

    /// Empties the text box, and returns what was in it.
    pub(crate) fn take(&mut self) -> Written {
        let written = self.written();
        let focused = self.edit.focused;
        self.edit = TextEdit::new("");
        self.edit.focused = focused;
        self.files.clear();
        (self.problem, self.recalled) = (None, None);
        self.touched = true;
        written
    }

    /// Puts what is in the text box into the list as thrown away, so that it can be taken back.
    pub(crate) fn throw_away(&mut self) {
        let why = self.problem.clone().unwrap_or_else(|| NOT_TRIED.into());
        let written = self.take();
        self.list(written, why, None);
        self.unsent.last_mut().expect("just listed").stands = Stands::Thrown(None);
    }

    /// Takes a command that was typed out of the text box. The files stay.
    pub(crate) fn clear_text(&mut self) {
        self.edit.undo_group(|edit| {
            edit.set_selection(0, edit.text.len());
            edit.insert("");
        });
        self.recalled = None;
        self.touched = true;
    }

    /// The text area was changed by hand, or by what stands for it.
    pub(crate) fn typed(&mut self) {
        if self.recalled.is_some() && self.recalled().is_none() {
            self.recalled = None;
        }
        self.touched = true;
    }

    /// Shows an earlier message in place of nothing or of another earlier one. `None` leaves nothing.
    pub(crate) fn recall(&mut self, message: Option<(String, String)>) {
        assert!(self.box_is_empty() || self.recalled().is_some(), "it would replace what was written");
        let written = message.as_ref().map(|(_, text)| Written::sent(text)).unwrap_or_default();
        let recalled = message.map(|(id, _)| (id, written.text.clone()));
        self.fill(written);
        self.recalled = recalled;
    }

    /// Brings `written` into the text box. What is there makes room, and waits beside it.
    pub(crate) fn bring(&mut self, written: Written) -> Result<(), &'static str> {
        self.ready()?;
        if self.recalled().is_none() && !self.box_is_empty() {
            let problem = self.problem.take();
            let here = self.take();
            let why = problem.unwrap_or_else(|| "You put it aside to write something else.".into());
            self.list(here, why, None);
        }
        self.fill(written);
        Ok(())
    }

    /// Puts something into the list above the text box.
    fn list(&mut self, written: Written, why: String, maybe: Option<String>) {
        self.list_with(written, why, maybe, Picked::default());
    }

    fn list_with(&mut self, written: Written, why: String, maybe: Option<String>, pick: Picked) {
        self.unsent.push(Unsent { id: self.next, written, why, maybe, pick, stands: Stands::Waits });
        self.next += 1;
        self.rows = Rows::Moved;
        self.touched = true;
    }

    /// Takes one of those that wait here out of the list.
    pub(crate) fn take_unsent(&mut self, id: u64) -> Option<Unsent> {
        let at = self.unsent.iter().position(|unsent| unsent.id == id && !unsent.is_thrown())?;
        (self.rows, self.touched) = (Rows::Moved, true);
        Some(self.unsent.remove(at))
    }

    /// Brings one of those that wait here into the text box, with what was picked for it. `now` is what the agent may do.
    pub(crate) fn bring_unsent(&mut self, id: u64, now: Option<PermissionMode>) -> Result<(), &'static str> {
        self.ready()?;
        if let Some(unsent) = self.take_unsent(id) {
            let pick = unsent.pick.within(now);
            let own = if pick == Picked::default() { Picked::default() } else { self.pick.clone().at(now) };
            let before = self.next;
            self.bring(unsent.written)?;
            // What made room keeps what was picked for it.
            self.unsent.iter_mut().filter(|unsent| unsent.id >= before).for_each(|unsent| unsent.pick = own.clone());
            self.pick = pick.or(std::mem::take(&mut self.pick));
            self.problem = Some(unsent.why);
        }
        Ok(())
    }

    /// Asks whether one that may have arrived is to go out again, throws one away, or takes that back.
    pub(crate) fn stand(&mut self, id: u64, stands: Stands) {
        if let Some(unsent) = self.unsent.iter_mut().find(|unsent| unsent.id == id) {
            unsent.stands = stands;
            // Other buttons are under the pointer now.
            (self.rows, self.touched) = (Rows::Moved, true);
        }
    }

    /// Lets go of what was thrown away a while ago, and of clicks once the rows stand still. Returns when it has to be
    /// looked at again, and whether something else is drawn now.
    pub(crate) fn tick(&mut self, now: f64) -> (Option<f64>, bool) {
        let before = self.unsent.len();
        self.unsent.retain_mut(|unsent| match &mut unsent.stands {
            Stands::Thrown(since) => now < *since.get_or_insert(now) + UNDO,
            _ => true,
        });
        let changed = self.unsent.len() != before;
        if changed {
            self.rows = Rows::Moved;
        }
        let settles = self.rows.tick(now);
        let gone = self.unsent.iter().filter_map(|unsent| match unsent.stands {
            Stands::Thrown(since) => since.map(|since| since + UNDO),
            _ => None,
        });
        (gone.chain(settles).min_by(f64::total_cmp), changed)
    }

    /// Sends what is in the text box as the message `id`. `None` when there's nothing to send.
    pub(crate) fn post(&mut self, id: String, with: Picked, runs: Option<&Session>) -> Option<Prompt> {
        if self.box_is_empty() {
            return None;
        }
        self.notice = None;
        let written = self.take();
        self.edit.focused = true;
        Some(self.send(id, written, with, runs))
    }

    /// Sends `written`, which is nowhere else any more. It stays here until the harness has it.
    pub(crate) fn send(&mut self, id: String, written: Written, with: Picked, runs: Option<&Session>) -> Prompt {
        let written = written.trimmed();
        let (shortcut, text) = written.words();
        let files = written.files.iter().map(|file| file.file.clone()).collect();
        self.expect(&with, runs);
        self.outbox.insert(id.clone(), written);
        self.touched = true;
        let Picked { agent, model, permissions } = with;
        Prompt { id, text, shortcut, files, agent, model, permissions }
    }

    // Changing a message of the queue

    /// Shows the message `id` of the queue, which is `was` without its files, to change it.
    pub(crate) fn start_change(&mut self, id: &str, was: Written) -> Result<(), &'static str> {
        if self.listens {
            return Err(LISTENS);
        }
        if self.changing() == Some(id) {
            return Ok(());
        }
        if self.changed().is_some() {
            return Err(CHANGES);
        }
        let mut edit = was.edit();
        edit.focused = true;
        match &mut self.change {
            Some(change) => {
                (change.message, change.was) = (id.to_owned(), was);
                self.edit = edit;
            }
            None => {
                let (edit, files) = (std::mem::replace(&mut self.edit, edit), std::mem::take(&mut self.files));
                self.change = Some(Change { message: id.to_owned(), was, edit, files });
            }
        }
        Ok(())
    }

    /// Goes back to the person's own message. Returns the message of the queue, and what was made of it.
    pub(crate) fn end_change(&mut self) -> Option<(String, Option<Written>)> {
        let changed = self.changed();
        let Change { message, edit, files, .. } = self.change.take()?;
        let focused = self.edit.focused;
        self.edit = edit;
        self.edit.focused = focused;
        self.files = files;
        self.touched = true;
        Some((message, changed))
    }

    /// The queue has only the messages `ids` now. When the one that is being changed isn't among them, the agent has it or
    /// somebody took it back: what was made of it is a message of its own.
    pub(crate) fn queue_is(&mut self, ids: &[&str]) {
        if self.queue != ids {
            self.queue = ids.iter().map(|id| (*id).to_owned()).collect();
            self.rows = Rows::Moved;
        }
        if self.changing().is_none_or(|message| ids.contains(&message)) || self.keeps(self.changing()) {
            return;
        }
        if self.changed().is_none() && !self.listens {
            self.end_change();
            self.notice = Some("That message isn't queued any more.".into());
            return;
        }
        // It stays where the person writes it, and their own message makes room.
        let own = self.own();
        self.change = None;
        self.files.clear();
        if !own.is_empty() {
            self.list(own, "You wrote this before you edited the queued message.".into(), None);
        }
        self.notice = Some("That message isn't queued any more. What you wrote will be sent as a new one.".into());
        self.touched = true;
    }

    // Messages that go out later

    fn keeps(&self, id: Option<&str>) -> bool {
        self.later.iter().any(|later| Some(&*later.id) == id)
    }

    pub(crate) fn later(&self) -> &[Later] {
        &self.later
    }

    /// The same, with what was made of the one that is being changed.
    fn later_now(&self) -> Vec<Later> {
        let mut later = self.later.clone();
        if let Some(changed) = self.changed()
            && let Some(one) = later.iter_mut().find(|later| Some(&*later.id) == self.changing())
        {
            (one.written.text, one.written.chips) = (changed.text, changed.chips);
        }
        later
    }

    /// Keeps `written`, which nobody else holds any more, behind the others. It goes out with all of `pick`, whatever those
    /// before it change about the conversation, and `shown` is what the text box goes on with for the same reason.
    pub(crate) fn send_later(&mut self, written: Written, pick: Picked, mut shown: Picked) {
        let id = format!("later-{}", self.next);
        self.next += 1;
        self.later.push(Later { id, written: written.trimmed(), pick });
        if self.name_rights(false) {
            shown.permissions.get_or_insert(PermissionMode::AskFirst);
        }
        self.pick = std::mem::take(&mut self.pick).or(shown);
        (self.rows, self.touched) = (Rows::Moved, true);
    }

    /// A conversation can't be told to follow the settings of the harness again once a mode was picked for it, and a
    /// message that names none runs with whatever holds by then. So one that was kept "as set up" asks first as soon as
    /// something before it names a mode, which never allows more. `named`: whether the conversation has one, or gets one
    /// with a message on its way. Returns whether it has one after all that are kept.
    fn name_rights(&mut self, mut named: bool) -> bool {
        for later in &mut self.later {
            if named && later.pick.permissions.is_none() {
                later.pick.permissions = Some(PermissionMode::AskFirst);
                self.touched = true;
            }
            named |= later.pick.permissions.is_some();
        }
        named
    }

    /// Takes one of them out, as it is in the text box when it is being changed there.
    pub(crate) fn take_later(&mut self, id: &str) -> Option<Later> {
        let at = self.later.iter().position(|later| later.id == id)?;
        (self.rows, self.touched) = (Rows::Moved, true);
        let later = self.later_now().swap_remove(at);
        self.later.remove(at);
        if self.changing() == Some(id) {
            self.end_change();
        }
        Some(later)
    }

    /// What was picked for the message `id`, which goes out now.
    pub(crate) fn pick_for(&mut self, id: &str, pick: Picked) {
        if pick != Picked::default() {
            self.picked_for.insert(id.to_owned(), pick);
        }
    }

    /// The person takes one back: it is a message like any other that wasn't sent.
    /// Not while somebody speaks into it: what is still heard comes with all the words before it.
    pub(crate) fn take_back_later(&mut self, id: &str) -> Result<(), &'static str> {
        if self.listens && self.changing() == Some(id) {
            return Err(LISTENS);
        }
        if let Some(later) = self.take_later(id) {
            self.keep_with(later.written, REMOVED.into(), later.pick);
        }
        Ok(())
    }

    /// The same for one that waited with the harness. It has let go of it.
    pub(crate) fn withdrawn(&mut self, written: Written) {
        self.keep_with(written, REMOVED.into(), Picked::default());
    }

    /// Takes over what was made of one of them. Its files and its choices stay.
    pub(crate) fn change_later(&mut self, id: &str, changed: Written) -> Result<(), Written> {
        match self.later.iter_mut().find(|later| later.id == id) {
            Some(later) => {
                (later.written.text, later.written.chips) = (changed.text, changed.chips);
                self.touched = true;
                Ok(())
            }
            None => Err(changed),
        }
    }

    /// Moves one of them by one place among them.
    pub(crate) fn move_later(&mut self, id: &str, up: bool) {
        let Some(at) = self.later.iter().position(|later| later.id == id) else { return };
        let to = if up { at.checked_sub(1) } else { Some(at + 1).filter(|to| *to < self.later.len()) };
        if let Some(to) = to {
            self.later.swap(at, to);
            self.name_rights(false);
            (self.rows, self.touched) = (Rows::Moved, true);
        }
    }

    // What comes in

    /// The harness took message `id`.
    pub(crate) fn sent(&mut self, id: &str) {
        self.took = true;
        if let Some(written) = self.outbox.remove(id) {
            self.taken.insert(id.to_owned(), written);
            self.touched = true;
        }
        self.arrived(&[id]);
    }

    /// The harness has the messages `ids`, so those of them that may not have arrived did.
    pub(crate) fn arrived(&mut self, ids: &[&str]) {
        self.back.retain(|id| !ids.contains(&id.as_str()));
        let here = |unsent: &mut Unsent| unsent.maybe.as_deref().is_some_and(|id| ids.contains(&id));
        for unsent in self.unsent.extract_if(.., here) {
            (self.rows, self.touched) = (Rows::Moved, true);
            // It can still come back, like any other that the agent hasn't read.
            let id = unsent.maybe.expect("just looked at");
            self.picked_for.insert(id.clone(), unsent.pick);
            self.taken.insert(id, unsent.written);
        }
    }

    #[cfg(test)]
    pub(crate) fn taken(&self) -> Vec<&str> {
        self.taken.keys().map(String::as_str).collect()
    }

    /// The agent has read the messages that `is_read` names. They don't come back any more.
    pub(crate) fn read(&mut self, is_read: impl Fn(&str) -> bool) {
        self.taken.retain(|id, _| !is_read(id));
        self.picked_for.retain(|id, _| !is_read(id));
    }

    /// Message `id` didn't get to the harness.
    pub(crate) fn give_back(&mut self, id: &str, text: &str, files: &[Attachment], why: &Refusal) {
        let words = why.words();
        let unsure = matches!(why, Refusal::Unsure(_));
        self.refused_first |= !self.took && !unsure;
        if let Some(unsent) = self.unsent.iter_mut().find(|unsent| unsent.maybe.as_deref() == Some(id)) {
            // Now it is known.
            if !unsure {
                (unsent.why, unsent.maybe) = (format!("{NOT_SENT}{words}"), None);
                (self.rows, self.touched) = (Rows::Moved, true);
                self.back.insert(id.to_owned());
            }
            return;
        }
        if !self.back.insert(id.to_owned()) {
            return;
        }
        // One that this window didn't send has only its text and files.
        let taken = self.taken.remove(id).map(|written| written.reworded(text));
        let theirs = || Written { files: files.iter().cloned().map(Attached::from).collect(), ..Written::sent(text) };
        let back = self.outbox.remove(id).or(taken).unwrap_or_else(theirs);
        let pick = self.picked_for.remove(id).unwrap_or_default();
        if unsure {
            // It may run with what went out with it.
            let why = format!("It isn't known whether this was sent ({words}). {LOOK}");
            self.list_with(back, why, Some(id.to_owned()), pick);
        } else {
            self.unconfirmed = Picked::default();
            self.keep_with(back, format!("{NOT_SENT}{words}"), pick);
        }
    }

    /// The harness refused to take message `id`.
    pub(crate) fn take_back(&mut self, id: &str, why: &Refusal) {
        // It may have come back already.
        if self.outbox.contains_key(id) {
            self.give_back(id, "", &[], why);
        }
    }

    /// Something that was written comes back, and why: into the text box when nothing is there, or else beside it.
    pub(crate) fn keep(&mut self, written: Written, why: String) {
        self.touched = true;
        if self.box_is_empty() && self.ready().is_ok() && !self.edit.is_composing() {
            self.fill(written);
            self.problem = Some(why);
        } else {
            self.list(written, why, None);
        }
    }

    /// The same with what was picked for it. In the text box it would go out with what is picked there.
    fn keep_with(&mut self, written: Written, why: String, pick: Picked) {
        if pick == Picked::default() || pick == self.pick {
            self.keep(written, why);
        } else {
            self.list_with(written, why, None, pick);
        }
    }

    /// A file for the person's own message.
    pub(crate) fn attach(&mut self, file: Attached) {
        self.touched = true;
        match &mut self.change {
            Some(change) => change.files.push(file),
            None => self.files.push(file),
        }
    }

    /// Writes something behind the person's own message. The caret stays, unless it was at the end.
    pub(crate) fn write_behind(&mut self, write: impl FnOnce(&mut TextEdit)) {
        let edit = self.change.as_mut().map_or(&mut self.edit, |change| &mut change.edit);
        let (anchor, focus) = (edit.anchor, edit.focus);
        let end = edit.text.len();
        edit.undo_group(|edit| {
            edit.set_caret(end);
            if end > 0 && !edit.text.ends_with('\n') {
                edit.insert("\n");
            }
            write(edit);
        });
        if (anchor, focus) != (end, end) {
            edit.set_selection(anchor, focus);
        }
        self.recalled = None;
        self.touched = true;
        if self.change.is_some() {
            self.notice = Some("It is in your own message, which comes back after this edit.".into());
        }
    }

    /// Takes `words` out of the person's own message again, when they still stand there as [`Self::write_behind`] put them.
    pub(crate) fn take_out_words(&mut self, words: &str) {
        let edit = self.change.as_mut().map_or(&mut self.edit, |change| &mut change.edit);
        let text = &edit.text;
        let alone = |at: &usize| {
            let (before, after) = (&text[..*at], &text[at + words.len()..]);
            (before.is_empty() || before.ends_with('\n')) && (after.is_empty() || after.starts_with('\n'))
        };
        let Some(start) = text.rmatch_indices(words).map(|(at, _)| at).find(alone).filter(|_| !words.is_empty()) else {
            return;
        };
        let end = start + words.len();
        // With the end of the line that was made for them.
        let (from, to) = if start > 0 { (start - 1, end) } else { (0, (end + 1).min(text.len())) };
        let (anchor, focus) = (edit.anchor, edit.focus);
        edit.undo_group(|edit| {
            edit.set_selection(from, to);
            edit.insert("");
        });
        let moved = |at: usize| if at >= to { at - (to - from) } else { at.min(from) };
        edit.set_selection(moved(anchor), moved(focus));
        self.recalled = None;
        self.touched = true;
    }

    /// The same for a file.
    pub(crate) fn take_out_file(&mut self, file: &Attachment) {
        let files = self.change.as_mut().map_or(&mut self.files, |change| &mut change.files);
        if let Some(at) = files.iter().rposition(|attached| attached.file == *file) {
            files.remove(at);
            self.touched = true;
        }
    }

    // Who answers

    /// Notes what goes out, because the harness confirms it later.
    pub(crate) fn expect(&mut self, with: &Picked, runs: Option<&Session>) {
        let expected = &mut self.unconfirmed;
        note(&mut expected.agent, &with.agent, runs.map(|runs| &runs.agent));
        note(&mut expected.model, &with.model, runs.map(|runs| &runs.model));
        note(&mut expected.permissions, &with.permissions, runs.map(|runs| &runs.permissions));
        self.name_rights(with.permissions.is_some());
    }

    /// The session runs with this. What was picked and holds now is let go of, so that a later change made elsewhere shows.
    pub(crate) fn settle(&mut self, runs: &Session) {
        self.name_rights(runs.permissions.is_some());
        let before = self.pick.clone();
        let (pick, expected) = (&mut self.pick, &mut self.unconfirmed);
        // Those that are kept will change it, so what holds now isn't what comes next.
        let last = self.later.is_empty();
        settle(&mut pick.agent, &mut expected.agent, &runs.agent, last);
        settle(&mut pick.model, &mut expected.model, &runs.model, last);
        settle(&mut pick.permissions, &mut expected.permissions, &runs.permissions, last);
        self.touched |= before != self.pick;
    }

    // Leaving

    /// The same for the new conversation `session`, because the harness no longer has this one: all that nobody received,
    /// and what was picked. `was_in` is what the user has to know of this one, if anything, and `directory` where the new one works.
    pub fn moved_to(&self, session: String, directory: String, was_in: Option<Deleted>) -> Draft {
        let mut moved = Draft::new(session, directory);
        let why = "Its conversation was deleted before it arrived.";
        let mut saved = self.saved(|_| (why.into(), None), why);
        self.keep_speaking(&mut saved);
        moved.load(saved, Comes::First);
        for unsent in &mut moved.unsent {
            if unsent.maybe.take().is_some() {
                // There is nowhere to look for it.
                unsent.why = "The conversation was deleted, and the agent may have read this before.".into();
            }
        }
        (moved.begun, moved.took) = (false, false);
        // Why the message in the text box wasn't sent matters more than where it was.
        moved.problem = self.problem.clone().filter(|_| !moved.box_is_empty());
        moved.instead_of = Some(self.session.clone());
        moved.was_in = was_in;
        // One that began took that place already.
        moved.afresh &= !self.begun && !self.took;
        moved.replaces = self.replaces || !self.never_began();
        moved.touched = true;
        moved
    }

    /// When somebody speaks into a message that waited, that one goes on in the text box: what is still heard comes with
    /// all the words before it. The person's own message makes room.
    fn keep_speaking(&self, saved: &mut Saved) {
        let Some(change) = self.change.as_ref().filter(|_| self.listens) else { return };
        let later = self.later.iter().find(|later| later.id == change.message);
        let mut spoken = self.written();
        let mut pick = Picked::default();
        if let Some(later) = later {
            (spoken.files, pick) = (later.written.files.clone(), later.pick.clone());
        }
        // Until now it was among those that wait, unless nobody said anything yet to one that the harness had.
        if later.is_some() || self.lost_change().is_some() {
            let it = |unsent: &Unsent| unsent.written == spoken && unsent.pick == pick;
            let at = saved.unsent.iter().rposition(it).expect("it is saved with the others");
            saved.unsent.remove(at);
        }
        let own = std::mem::replace(&mut saved.written, spoken);
        let picked = if pick == Picked::default() { pick } else { std::mem::replace(&mut saved.pick, pick) };
        if !own.is_empty() {
            let why = "You wrote this before you edited the queued message.".to_owned();
            saved.unsent.push(Unsent { written: own, why, pick: picked, ..Unsent::default() });
        }
    }

    /// What to keep for the next window, or `None` when there is nothing.
    pub(crate) fn to_save(&self) -> Option<Saved> {
        let going = |id: &str| {
            (format!("The window closed before it was known whether this was sent. {LOOK}"), Some(id.to_owned()))
        };
        let saved = self.saved(going, "It was queued, and the window closed before the agent was done.");
        let nothing = saved.written.is_empty() && saved.unsent.is_empty() && saved.pick == Picked::default();
        (!nothing).then_some(saved)
    }

    /// `on_its_way`: what to say about the message with this id, and under which id the harness may have it. `waited`: what
    /// to say about one that was kept.
    fn saved(&self, on_its_way: impl Fn(&str) -> (String, Option<String>), waited: &str) -> Saved {
        let going = self.outbox.iter().map(|(id, written)| {
            let (why, maybe) = on_its_way(id);
            let pick = self.picked_for.get(id).cloned().unwrap_or_default();
            Unsent { written: written.clone(), why, maybe, pick, ..Unsent::default() }
        });
        // Nobody waits for the agent when the window is closed, so it never goes out by itself at the next start.
        let later = self.later_now().into_iter().map(|Later { written, pick, .. }| Unsent {
            written,
            why: waited.to_owned(),
            pick,
            ..Unsent::default()
        });
        let changed = self.lost_change().map(|written| {
            let why = "This edit to a queued message wasn't saved.".to_owned();
            Unsent { written, why, ..Unsent::default() }
        });
        Saved {
            session: self.session.clone(),
            window: String::new(),
            directory: self.directory.clone(),
            begun: self.begun,
            was_in: self.was_in.clone(),
            replaces: self.replaces,
            afresh: self.afresh,
            known: self.known.clone(),
            // An earlier message that is only looked at isn't written.
            written: if self.recalled().is_some() { Written::default() } else { self.own() },
            problem: self.problem.clone().filter(|_| self.recalled().is_none() && !self.own().is_empty()),
            unsent: self.waiting().cloned().chain(going).chain(later).chain(changed).collect(),
            pick: self.pick.clone(),
            unknown: self.unknown.clone(),
        }
    }

    /// Takes in what was kept.
    pub(crate) fn load(&mut self, saved: Saved, comes: Comes) {
        // The words stay with what was picked for them. In a conversation that somebody has before them it changes nothing
        // by itself, above all not what the agent may do.
        let pick = match comes {
            Comes::First => {
                self.pick = saved.pick;
                Picked::default()
            }
            Comes::Beside(now) => saved.pick.at(now).within(now),
        };
        for Unsent { written, why, maybe, pick: own, .. } in saved.unsent {
            let own = match comes {
                Comes::First => own,
                Comes::Beside(now) => own.within(now),
            };
            self.list_with(written, why, maybe, if own == Picked::default() { pick.clone() } else { own });
        }
        self.begun |= saved.begun;
        self.took |= saved.begun;
        self.was_in = self.was_in.take().or(saved.was_in);
        self.replaces |= saved.replaces;
        self.afresh |= saved.afresh;
        self.known = self.known.take().or(saved.known);
        self.unknown.extend(saved.unknown);
        let free = self.box_is_empty() && self.ready().is_ok() && !self.edit.is_composing();
        if free && pick == Picked::default() {
            self.fill(saved.written);
            self.problem = saved.problem;
        } else if !saved.written.is_empty() {
            let why = saved.problem.unwrap_or_else(|| "You wrote it in another window.".into());
            self.list_with(saved.written, why, None, pick);
        }
    }

    /// Every message here with files, to read those again that were kept by their path only.
    pub(crate) fn all_files(&mut self) -> impl Iterator<Item = &mut Vec<Attached>> {
        let unsent = self.unsent.iter_mut().map(|unsent| &mut unsent.written.files);
        let parked = self.change.iter_mut().map(|change| &mut change.files);
        [&mut self.files].into_iter().chain(parked).chain(unsent)
    }
}

/// What a kept draft finds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Comes {
    /// Nobody has the conversation open, and this window has nothing for it.
    First,
    /// The window has a draft for it already, where the agent may do this now.
    Beside(Option<PermissionMode>),
}

impl Saved {
    pub fn directory(&self) -> &str {
        &self.directory
    }

    pub fn all_files(&mut self) -> impl Iterator<Item = &mut Attached> {
        self.written.files.iter_mut().chain(self.unsent.iter_mut().flat_map(|unsent| &mut unsent.written.files))
    }
}

fn note<T: Clone + PartialEq>(expected: &mut Option<T>, with: &Option<T>, runs: Option<&Option<T>>) {
    // Even what it runs with now has to be confirmed when something else is on its way.
    if with.is_some() && (expected.is_some() || runs != Some(with)) {
        expected.clone_from(with);
    }
}

fn settle<T: PartialEq>(pick: &mut Option<T>, expected: &mut Option<T>, runs: &Option<T>, last: bool) {
    if expected == runs {
        *expected = None;
    }
    // While something else is on its way, what is picked is the only word on what comes after it.
    if last && expected.is_none() && pick == runs {
        *pick = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written::Chip;

    fn draft() -> Draft {
        Draft::new("ses_root".into(), "/work".into())
    }

    fn write(draft: &mut Draft, text: &str) {
        draft.edit.insert(text);
        draft.typed();
    }

    /// Sends `text`, under itself as the id.
    fn say(draft: &mut Draft, text: &str) {
        write(draft, text);
        assert_eq!(post(draft, text).as_deref(), Some(text));
    }

    fn post(draft: &mut Draft, id: &str) -> Option<String> {
        draft.post(id.into(), Picked::default(), None).map(|prompt| prompt.text)
    }

    fn refused() -> Refusal {
        Refusal::Failed("connection refused".into())
    }

    fn picture() -> Attached {
        let file = Attachment { name: "lamp.png".into(), mime: "image/png".into(), data: Some("AAAA".into()) };
        file.into()
    }

    fn texts(draft: &Draft) -> Vec<String> {
        draft.waiting().map(|unsent| unsent.written.text.clone()).collect()
    }

    #[test]
    fn what_other_parts_see_of_a_draft_doesnt_copy_its_files() {
        let mut draft = draft();
        let data = Some("a".repeat(28 << 20));
        draft.attach(Attachment { name: "lamp.png".into(), mime: "image/png".into(), data }.into());
        let begun = std::time::Instant::now();
        for _ in 0..300 {
            assert_eq!(draft.summary().words.as_deref(), Some("lamp.png"));
        }
        assert!(begun.elapsed().as_secs_f64() < 0.3, "{:?}", begun.elapsed());
    }

    #[test]
    fn a_conversation_began_unless_its_first_message_was_refused_for_sure() {
        let after = |first: &Refusal, second: bool| {
            let mut draft = draft();
            ["one", "two"].into_iter().for_each(|text| say(&mut draft, text));
            draft.give_back("one", "one", &[], first);
            if second {
                draft.sent("two");
            }
            draft.never_began()
        };
        let unsure = Refusal::Unsure("no answer came".into());
        assert_eq!([after(&refused(), false), after(&refused(), true), after(&unsure, false)], [true, false, false]);
        let mut known = draft();
        known.begin();
        say(&mut known, "one");
        known.give_back("one", "one", &[], &refused());
        assert!(!known.never_began(), "it was there before");
    }

    #[test]
    fn a_message_comes_back_into_an_empty_text_box_and_otherwise_beside_it() {
        let mut draft = draft();
        ["one", "two", "three"].into_iter().for_each(|text| say(&mut draft, text));
        draft.give_back("one", "one", &[], &refused());
        assert_eq!((&*draft.edit.text, texts(&draft).len()), ("one", 0));
        assert!(draft.problem.as_ref().is_some_and(|problem| problem.contains("wasn't sent")));
        draft.give_back("two", "two", &[], &refused());
        assert_eq!((&*draft.edit.text, texts(&draft)), ("one", vec!["two".to_owned()]));
        assert!(draft.sending() && draft.unsent());
        assert_eq!(draft.unarrived_text(), "two\n\nthree\n\none");
        draft.sent("three");
        assert_eq!(draft.summary().words.as_deref(), Some("two"));
        // Each stays a message of its own.
        assert_eq!(post(&mut draft, "again").as_deref(), Some("one"));
        assert_eq!(texts(&draft), ["two"]);
    }

    #[test]
    fn a_message_that_comes_back_leaves_the_caret_and_the_undo_steps() {
        let mut draft = draft();
        ["one", "two"].into_iter().for_each(|text| say(&mut draft, text));
        write(&mut draft, "typed since");
        draft.edit.set_caret(3);
        draft.give_back("one", "one", &[], &refused());
        assert_eq!((draft.edit.range(), &*draft.edit.text), ((3, 3), "typed since"));
        draft.edit.undo();
        assert_eq!(draft.edit.text, "");
        // In an empty one what was undone can be redone after what came back is undone.
        draft.give_back("two", "two", &[], &refused());
        assert_eq!(draft.edit.text, "two");
        draft.edit.undo();
        assert_eq!(draft.edit.text, "");
    }

    #[test]
    fn a_message_that_may_have_arrived_says_so() {
        let mut draft = draft();
        ["one", "two"].into_iter().for_each(|text| say(&mut draft, text));
        draft.give_back("one", "one", &[], &Refusal::Unsure("no answer".into()));
        // It would go out twice with the next Enter if it were in the text box.
        assert!(draft.box_is_empty() && draft.unsent());
        assert!(draft.listed()[0].why.contains("isn't known whether"));
        draft.give_back("two", "two", &[], &refused());
        assert_eq!((&*draft.edit.text, texts(&draft)), ("two", vec!["one".to_owned()]));
        // Then it turns out that the harness has it.
        draft.arrived(&["other"]);
        assert_eq!(texts(&draft), ["one"]);
        draft.arrived(&["one"]);
        assert_eq!((&*draft.edit.text, draft.listed().len()), ("two", 0));
    }

    /// The harness can say more than once that it doesn't have it, and can find it later all the same.
    #[test]
    fn a_message_is_never_listed_twice() {
        let unsure = Refusal::Unsure("no answer".into());
        for (first, second) in [(refused(), refused()), (unsure.clone(), unsure.clone()), (unsure, refused())] {
            let mut draft = draft();
            draft.attach(picture());
            say(&mut draft, "one");
            write(&mut draft, "mine");
            draft.give_back("one", "one", &[], &first);
            draft.give_back("one", "one", &[], &second);
            assert_eq!((texts(&draft), &*draft.edit.text), (vec!["one".to_owned()], "mine"));
            // The last word counts.
            let definite = !matches!(second, Refusal::Unsure(_));
            assert_eq!(draft.listed()[0].maybe.is_none(), definite);
            if definite {
                // Nor when it isn't in the list any more.
                draft.take_unsent(draft.listed()[0].id).unwrap();
                draft.give_back("one", "one", &[], &second);
                assert_eq!(texts(&draft), [""; 0]);
            } else {
                // It arrived after all, and then the person stopped the agent before it read it.
                draft.arrived(&["one"]);
                assert_eq!(texts(&draft), [""; 0]);
                draft.give_back("one", "one", &[], &refused());
                assert_eq!((texts(&draft), draft.listed()[0].written.files.len()), (vec!["one".to_owned()], 1));
            }
        }
    }

    #[test]
    fn a_message_that_was_not_sent_comes_back_with_its_chips_and_files() {
        let mut draft = draft();
        write(&mut draft, "See ");
        draft.edit.insert_pill(Chip::File("docs/guide.md".into()).id(), "@guide.md");
        draft.attach(picture());
        let was = draft.written();
        let prompt = draft.post("one".into(), Picked::default(), None).unwrap();
        assert_eq!((&*prompt.text, prompt.files.len()), ("See @docs/guide.md", 1));
        assert!(draft.box_is_empty() && !draft.is_empty());
        draft.give_back("one", &prompt.text, &[], &refused());
        assert_eq!(draft.written(), was);
    }

    #[test]
    fn files_alone_are_a_message() {
        let mut draft = draft();
        assert_eq!(post(&mut draft, "one"), None);
        draft.attach(picture());
        assert_eq!(draft.summary().words.as_deref(), Some("lamp.png"));
        assert_eq!(post(&mut draft, "one").as_deref(), Some(""));
    }

    #[test]
    fn what_comes_in_during_a_change_goes_to_the_own_message() {
        let mut draft = draft();
        say(&mut draft, "sent");
        write(&mut draft, "mine");
        draft.edit.set_caret(2);
        draft.start_change("msg_1", Written::plain("queued")).unwrap();
        draft.attach(picture());
        draft.write_behind(|edit| edit.insert("a comment"));
        draft.give_back("sent", "sent", &[], &refused());
        write(&mut draft, ", and more");
        assert_eq!((draft.written().text.as_str(), draft.files.len()), ("queued, and more", 0));
        assert_eq!(draft.bring(Written::plain("put aside")), Err(CHANGES));
        let (message, changed) = draft.end_change().unwrap();
        assert_eq!((&*message, changed.unwrap().text.as_str()), ("msg_1", "queued, and more"));
        assert_eq!((&*draft.edit.text, draft.edit.range(), draft.files.len()), ("mine\na comment", (2, 2), 1));
        assert_eq!(texts(&draft), ["sent"]);
    }

    #[test]
    fn a_change_is_not_lost_to_another_one() {
        let mut draft = draft();
        write(&mut draft, "mine");
        draft.start_change("msg_1", Written::plain("one")).unwrap();
        // Nothing was changed yet, so another can take its place.
        draft.start_change("msg_2", Written::plain("two")).unwrap();
        write(&mut draft, "!");
        assert_eq!(draft.start_change("msg_2", Written::plain("two")), Ok(()));
        assert_eq!(draft.start_change("msg_1", Written::plain("one")), Err(CHANGES));
        assert_eq!(draft.edit.text, "two!");
        draft.end_change();
        assert_eq!(draft.edit.text, "mine");
    }

    #[test]
    fn a_change_that_comes_too_late_becomes_a_message() {
        let mut draft = draft();
        write(&mut draft, "mine");
        draft.start_change("msg_1", Written::plain("queued")).unwrap();
        draft.queue_is(&["msg_1"]);
        assert_eq!(draft.changing(), Some("msg_1"));
        write(&mut draft, "!");
        draft.queue_is(&[]);
        assert_eq!((draft.changing(), &*draft.edit.text, texts(&draft)), (None, "queued!", vec!["mine".to_owned()]));

        draft.start_change("msg_2", Written::plain("other")).unwrap();
        draft.queue_is(&[]);
        assert_eq!((draft.changing(), &*draft.edit.text), (None, "queued!"), "nothing was changed");
    }

    #[test]
    fn what_is_written_makes_room_and_waits() {
        let mut draft = draft();
        ["one", "two"].into_iter().for_each(|text| say(&mut draft, text));
        write(&mut draft, "mine");
        ["one", "two"].into_iter().for_each(|text| draft.give_back(text, text, &[], &refused()));
        draft.bring_unsent(draft.listed()[1].id, None).unwrap();
        assert_eq!((&*draft.edit.text, texts(&draft)), ("two", vec!["one".to_owned(), "mine".to_owned()]));
        assert!(draft.problem.is_some());
        draft.listens = true;
        assert_eq!(draft.bring_unsent(draft.listed()[0].id, None), Err(LISTENS));
        assert_eq!(texts(&draft).len(), 2);
    }

    #[test]
    fn all_that_did_not_arrive_goes_to_a_new_conversation_and_to_the_next_window() {
        let mut draft = draft();
        draft.attach(picture());
        say(&mut draft, "on its way");
        draft.edit.insert_pill(Chip::Thread("ses_a".into()).id(), "#first-room");
        draft.pick.agent = Some("plan".into());
        draft.start_change("msg_1", Written::plain("queued")).unwrap();
        write(&mut draft, ", and changed");
        let mut next = Draft::new("ses_root".into(), "/work".into());
        let kept = serde_json::to_value(draft.to_save().unwrap()).unwrap();
        next.load(serde_json::from_value(kept).unwrap(), Comes::First);
        for after in [draft.moved_to("ses_new".into(), "/work".into(), Some(Deleted::default())), next] {
            assert_eq!((&*after.edit.text, after.written().chips.len()), ("#first-room", 1));
            assert_eq!(texts(&after), ["on its way", "queued, and changed"]);
            assert_eq!((after.listed()[0].written.files.len(), &after.pick), (1, &draft.pick));
        }
        assert_eq!(super::Draft::new("a".into(), "/".into()).to_save(), None);
    }

    fn runs(permissions: PermissionMode) -> Session {
        Session { permissions: Some(permissions), ..Session::default() }
    }

    /// Somebody writes in this window while another one closes that had other picks for the same conversation.
    #[test]
    fn a_draft_from_another_window_changes_no_pick_here() {
        use PermissionMode::{AcceptEdits, AskFirst, FullAccess};
        let theirs = |permissions| {
            let mut other = draft();
            write(&mut other, "theirs");
            other.pick = Picked { agent: Some("plan".into()), permissions, ..Picked::default() };
            other.to_save().unwrap()
        };
        for text in ["mine", ""] {
            for (mode, now, taken) in [
                (Some(FullAccess), Some(AskFirst), false),
                (Some(FullAccess), Some(AcceptEdits), false),
                (Some(AcceptEdits), Some(AskFirst), false),
                (Some(FullAccess), None, false),
                (Some(AskFirst), Some(AskFirst), true),
                (Some(AskFirst), Some(FullAccess), true),
                (Some(AskFirst), None, true),
                (None, Some(AskFirst), true),
                // It names no mode because it went with the one that holds.
                (None, Some(FullAccess), true),
            ] {
                let mut draft = draft();
                write(&mut draft, text);
                draft.load(theirs(mode), Comes::Beside(now));
                assert_eq!(draft.pick, Picked::default(), "{mode:?} at {now:?}");
                let pick = draft.waiting().next().map(|unsent| unsent.pick.clone()).unwrap_or_default();
                assert_eq!(pick.agent.is_some(), taken, "{mode:?} at {now:?}");
                assert_eq!(pick.permissions, mode.or(now).filter(|_| taken));
                assert_eq!(draft.unarrived().iter().filter(|written| written.text == "theirs").count(), 1);
            }
        }
        // What the agent may do can have been lowered since it was listed.
        let mut draft = draft();
        write(&mut draft, "mine");
        draft.load(theirs(Some(AcceptEdits)), Comes::Beside(Some(FullAccess)));
        let id = draft.listed()[0].id;
        draft.bring_unsent(id, Some(AskFirst)).unwrap();
        assert_eq!((&*draft.edit.text, &draft.pick), ("theirs", &Picked::default()));
    }

    #[test]
    fn a_draft_brings_its_picks_when_the_person_takes_it_up() {
        let mut other = draft();
        write(&mut other, "theirs");
        other.pick.agent = Some("plan".into());
        let mut draft = draft();
        write(&mut draft, "mine");
        draft.pick.agent = Some("build".into());
        draft.load(other.to_save().unwrap(), Comes::Beside(None));
        draft.bring_unsent(draft.listed()[0].id, None).unwrap();
        assert_eq!((&*draft.edit.text, draft.pick.agent.as_deref()), ("theirs", Some("plan")));
        draft.bring_unsent(draft.listed()[0].id, None).unwrap();
        assert_eq!((&*draft.edit.text, draft.pick.agent.as_deref()), ("mine", Some("build")));
        // What makes room was written for the mode that held.
        draft.bring_unsent(draft.listed()[0].id, Some(PermissionMode::FullAccess)).unwrap();
        assert_eq!(draft.listed()[0].pick.permissions, Some(PermissionMode::FullAccess));
    }

    /// Whatever the harness still confirms, the last thing that was picked is what the next message goes out with.
    #[test]
    fn a_permission_that_is_picked_back_holds() {
        use PermissionMode::{AskFirst, FullAccess};
        let mut draft = draft();
        let pick = |draft: &mut Draft, mode, now| {
            draft.pick.permissions = Some(mode);
            draft.settle(&runs(now));
        };
        pick(&mut draft, FullAccess, AskFirst);
        write(&mut draft, "one");
        let with = draft.pick.clone();
        draft.post("one".into(), with, Some(&runs(AskFirst))).unwrap();
        // It isn't confirmed yet, and the session still says that it asks.
        pick(&mut draft, AskFirst, AskFirst);
        assert_eq!(draft.pick.permissions, Some(AskFirst));
        draft.settle(&runs(FullAccess));
        assert_eq!(draft.pick.permissions, Some(AskFirst));
        // Once it holds, a change made elsewhere shows.
        write(&mut draft, "two");
        let with = draft.pick.clone();
        draft.post("two".into(), with, Some(&runs(FullAccess))).unwrap();
        draft.settle(&runs(AskFirst));
        assert_eq!(draft.pick.permissions, None);
    }

    #[test]
    fn only_what_the_session_runs_with_is_let_go_of() {
        let model = |id: &str| Some(ModelChoice { provider: "p".into(), id: id.into(), effort: None });
        let all = Picked { agent: Some("plan".into()), model: model("a"), permissions: Some(PermissionMode::AskFirst) };
        let mut draft = draft();
        draft.pick = all.clone();
        draft.settle(&Session { model: model("b"), agent: Some("plan".into()), ..Session::default() });
        assert_eq!(draft.pick, Picked { agent: None, ..all });
    }
}
