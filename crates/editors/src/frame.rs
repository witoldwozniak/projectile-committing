//! What all editors have in common: [`File`], one open file from reading to saving, and what is drawn around the editor.

use base64::Engine;
use look::{space, text};
use rune::{El, Tx, col, row};
use serde::{Deserialize, Serialize};
use types::{Command, Refusal, Ticket, Update};

use crate::{Editor, EditorsHost};

/// Typing is saved once it rested this long, in seconds.
const REST: f64 = 0.8;
/// Typing that never rests is saved this long after it began, in seconds.
const LONGEST: f64 = 5.0;
/// How long after a save that failed it is tried again, in seconds. There may be room on the disk by then.
const AGAIN: f64 = 15.0;
/// How long closing waits for the page to finish what the user is in the middle of, in seconds. A large sheet takes 1.5 on
/// a slow computer, and browsers slow down pages that are out of sight.
const LAST_WORDS: f64 = 5.0;

/// When a file is so large that the user hears of it. The harness takes no more than 64 MB (`crates/opencode/src/files.rs`).
#[cfg(not(target_arch = "wasm32"))]
const LARGE: [usize; 2] = [16 << 20, 48 << 20];

/// One file that is open in an editor. It holds two versions of the text: the one on disk, as far as is known, and the
/// one the user sees. When they differ, the user's is saved. When the one on disk changes, both are brought together.
pub struct File {
    editor: &'static dyn Editor,
    pub directory: String,
    pub path: String,
    stands: Stands,
    /// Whether the other one of [`Stands::Torn`] can be opened. Otherwise the user can't take it: they would be left with nothing.
    theirs_opens: bool,
    /// The text and the version on disk, as far as is known. The version is `None` when there is no file yet.
    base: (String, Option<String>),
    mine: String,
    /// Grows whenever [`Self::text`] changes by something other than [`Self::change`].
    turn: u64,
    /// What a view that is behind shows, by turn, with what it has sent since. The newest one is [`Self::mine`].
    given: Vec<(u64, String)>,
    /// When the user last changed something that isn't saved.
    changed: Option<f64>,
    /// When they changed the first thing that isn't saved.
    first: Option<f64>,
    /// What was sent off to be written when the connection broke. It may be on disk.
    unsure: Option<String>,
    /// Only a part of it is there.
    half: bool,
    /// The last save was refused, because somebody changed the file. Whether that is so shows when it is read.
    refused: bool,
    /// The last save failed, and when it is tried again. The user is told that it isn't saved until it is.
    failed: bool,
    again: Option<f64>,
    /// The user is in the middle of something that only the page knows, such as a cell that is being written.
    busy: bool,
    /// The user gave up what the page was in the middle of, so nobody waits for it until it sends something.
    given_up: bool,
    /// How it stood before it was [`Stands::Unsaved`] because the page didn't finish in time.
    unheard: Option<Stands>,
    asked: Option<Asked>,
    /// It may have changed on disk.
    stale: bool,
    watched: bool,
    watch: Option<Ticket>,
    /// Why others' changes aren't noticed before the next save.
    blind: Option<String>,
    closing: bool,
    /// Until when closing waits for the page.
    page: Option<f64>,
    /// The user changed something since [`Self::typed`] was asked.
    typed: bool,
    /// How many of `LARGE` the user was told of.
    #[cfg(not(target_arch = "wasm32"))]
    told_large: usize,
    /// It isn't a file of the project, so nothing is asked about it, whatever happens.
    outside: bool,
    /// It may be moved at any moment, so nothing is written: that would make a second one in its old place.
    pub(crate) held: bool,
}

/// What the user did and no file has, for the next window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Left {
    text: String,
    /// What it was made from.
    base: String,
    version: Option<String>,
    /// What was on its way to the disk, and may be there.
    unsure: Option<String>,
    /// The user had to pick: why, and what the other one is.
    torn: Option<(String, String)>,
}

/// The same, where it is.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct LeftRef<'a> {
    text: &'a str,
    base: &'a str,
    version: Option<&'a str>,
    unsure: Option<&'a str>,
    torn: Option<(&'a str, &'a str)>,
}

impl Left {
    fn as_ref(&self) -> LeftRef<'_> {
        LeftRef {
            text: &self.text,
            base: &self.base,
            version: self.version.as_deref(),
            unsure: self.unsure.as_deref(),
            torn: self.torn.as_ref().map(|(why, theirs)| (&**why, &**theirs)),
        }
    }
}

impl LeftRef<'_> {
    fn to_owned(self) -> Left {
        Left {
            text: self.text.to_owned(),
            base: self.base.to_owned(),
            version: self.version.map(str::to_owned),
            unsure: self.unsure.map(str::to_owned),
            torn: self.torn.map(|(why, theirs)| (why.to_owned(), theirs.to_owned())),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stands {
    /// It isn't here yet.
    Reads,
    /// It can't be opened, and why.
    Shut(String),
    /// It can be changed.
    Open,
    /// It can be changed, and isn't saved until the user tries again or changes more. When the file is gone, changing more
    /// isn't enough.
    Unsaved(String),
    /// Somebody else changed the same, or made something of it that the editor can't open. The user picks with
    /// [`File::keep`], and nothing is saved until then.
    Torn { why: String, theirs: String, version: Option<String> },
}

/// What the user picks when a file is [`Stands::Torn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Mine,
    Theirs,
}

/// What went out and has no answer yet.
enum Asked {
    Read(Option<Ticket>),
    Write(Option<Ticket>, String),
}

impl Asked {
    fn is(&self, answered: Ticket) -> bool {
        let (Asked::Read(ticket) | Asked::Write(ticket, _)) = self;
        *ticket == Some(answered)
    }
}

impl File {
    pub(crate) fn open(editor: &'static dyn Editor, directory: &str, path: &str) -> File {
        File {
            editor,
            directory: directory.to_owned(),
            path: path.to_owned(),
            stands: Stands::Reads,
            theirs_opens: false,
            base: (String::new(), None),
            mine: String::new(),
            turn: 0,
            given: Vec::new(),
            changed: None,
            first: None,
            unsure: None,
            half: false,
            refused: false,
            failed: false,
            again: None,
            busy: false,
            given_up: false,
            unheard: None,
            asked: None,
            stale: true,
            watched: false,
            watch: None,
            blind: None,
            closing: false,
            page: None,
            typed: false,
            #[cfg(not(target_arch = "wasm32"))]
            told_large: 0,
            outside: false,
            held: false,
        }
    }

    /// A file that stays shut: its path leads out of the project's folder, through a link on the disk.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn outside(editor: &'static dyn Editor, directory: &str, path: &str) -> File {
        let mut file = File::open(editor, directory, path);
        file.stands = Stands::Shut("it is a link to a file outside of the project".to_owned());
        (file.outside, file.stale) = (true, false);
        file
    }

    /// A file with what an earlier window left. It is read first, and then both are brought together.
    pub(crate) fn left(editor: &'static dyn Editor, directory: &str, path: &str, left: Left) -> File {
        let mut file = File::open(editor, directory, path);
        let Left { text, base, version, unsure, torn } = left;
        file.stands = Stands::Open;
        if let Some((why, theirs)) = torn {
            file.tear(why, theirs, version.clone());
        }
        (file.mine, file.base, file.unsure) = (text, (base, version), unsure);
        file
    }

    /// What the user did and isn't on disk.
    pub(crate) fn to_keep(&self) -> Option<Left> {
        self.unsaved().map(LeftRef::to_owned)
    }

    /// Whether `known` is what [`Self::to_keep`] gives. Copies nothing, because a text can be large.
    pub(crate) fn is_kept(&self, known: &Left) -> bool {
        self.unsaved().is_some_and(|left| left == known.as_ref())
    }

    pub(crate) fn unsaved(&self) -> Option<LeftRef<'_>> {
        let nothing = self.is_unchanged() || matches!(self.stands, Stands::Reads | Stands::Shut(_));
        // Two changes of the same can stand against each other with the user's text in both places.
        let (torn, version) = match &self.stands {
            Stands::Torn { why, theirs, version } => (Some((&**why, &**theirs)), version),
            _ => (None, &self.base.1),
        };
        let unsure = match &self.asked {
            Some(Asked::Write(_, text)) => Some(&**text),
            _ => self.unsure.as_deref(),
        };
        let (text, base) = (&*self.mine, &*self.base.0);
        (!nothing).then_some(LeftRef { text, base, version: version.as_deref(), unsure, torn })
    }

    /// Whether something of the user's is on its way to the disk, and nobody has to do anything for that.
    pub(crate) fn is_saving(&self) -> bool {
        self.stands == Stands::Open && (!self.is_on_disk() || self.busy) || matches!(self.asked, Some(Asked::Write(..)))
    }

    /// Whether the user changed something since this was last asked.
    pub(crate) fn typed(&mut self) -> bool {
        std::mem::take(&mut self.typed)
    }

    /// Says once for each of [`LARGE`] that the file has become that large by what the user did.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn grows(&mut self) -> Option<String> {
        let size = |text: &str| LARGE.iter().filter(|large| text.len() >= **large).count();
        let (now, before) = (size(&self.mine), size(&self.base.0).max(self.told_large));
        self.told_large = now.max(self.told_large);
        let mb = self.mine.len().div_ceil(1 << 20);
        (now > before).then(|| {
            format!(
                "{} is {mb} MB now. Pictures make it large, and one that grows much further can't be saved.",
                self.name()
            )
        })
    }

    /// Whether the answer with this ticket is for this file. It says itself what went wrong.
    pub(crate) fn asked_for(&self, ticket: Ticket) -> bool {
        self.answers(ticket) || self.watch == Some(ticket)
    }

    /// The tickets that no answer came to yet.
    pub(crate) fn waits(&self) -> impl Iterator<Item = Ticket> + use<> {
        let asked = self.asked.as_ref().and_then(|(Asked::Read(ticket) | Asked::Write(ticket, _))| *ticket);
        asked.into_iter().chain(self.watch)
    }

    /// No view will send anything any more that it made of a turn before `turn`.
    pub(crate) fn seen(&mut self, turn: u64) {
        self.given.retain(|(given, _)| *given >= turn);
    }

    /// A new file, which is written at once. If there is one already, the answer says so, and that one is read.
    pub(crate) fn create(editor: &'static dyn Editor, directory: &str, path: &str) -> File {
        let mut file = File::open(editor, directory, path);
        file.stale = false;
        file.mine = editor.blank();
        file
    }

    pub fn editor(&self) -> &'static dyn Editor {
        self.editor
    }

    /// Its name without the folder.
    fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    pub fn stands(&self) -> &Stands {
        &self.stands
    }

    /// What the user sees. Empty until the file is here.
    pub fn text(&self) -> &str {
        &self.mine
    }

    /// Grows whenever [`Self::text`] changes by something other than [`Self::change`]. A view that has text of its own
    /// takes it again then.
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// Whether all that the user did is on disk.
    pub fn is_saved(&self) -> bool {
        self.is_on_disk() && !self.busy
    }

    /// Whether what is known here is on disk.
    pub(crate) fn is_on_disk(&self) -> bool {
        self.stands != Stands::Reads && self.is_unchanged() && self.base.1.is_some()
    }

    /// Whether the user has nothing that the disk doesn't. They can also have taken back what is on its way there, or may
    /// have arrived there.
    fn is_unchanged(&self) -> bool {
        let writes = matches!(&self.asked, Some(Asked::Write(_, text)) if *text != self.mine);
        self.mine == self.base.0 && !writes && self.unsure.is_none()
    }

    /// Whether it isn't on the disk, as far as is known. Nothing but its editor can show it then.
    pub fn is_gone(&self) -> bool {
        self.base.1.is_none()
    }

    /// Whether the user has it in front of them.
    pub fn is_open(&self) -> bool {
        matches!(self.stands, Stands::Open | Stands::Unsaved(_) | Stands::Torn { .. })
    }

    /// The user made `text` out of what [`Self::text`] was at `turn`. If somebody else's change came in since, both are
    /// brought together.
    pub fn change(&mut self, text: String, turn: u64, now: f64) {
        self.given_up = false;
        self.typed |= text != self.mine;
        if let (Stands::Shut(why), true) = (&self.stands, self.turn > 0) {
            // A page sent it off just before somebody else made something of the file that can't be opened.
            let (theirs, version) = self.base.clone();
            let why = why.clone();
            self.tear(why, theirs, version);
            self.give(text);
            return;
        }
        assert!(self.is_open(), "{} was changed before it was open", self.path);
        assert!(turn <= self.turn, "a turn that wasn't yet");
        self.given.retain(|(given, _)| *given >= turn);
        if turn == self.turn {
            if text != self.mine {
                self.mine = text;
                self.touched(now);
            }
            return;
        }
        // The view is behind what is here now.
        let (_, from) = self.given.first_mut().expect("every turn that a view has is kept until it has a newer one");
        if *from == text {
            return;
        }
        let from = std::mem::replace(from, text.clone());
        match self.editor.merge(&from, &text, &self.mine) {
            Ok(both) => self.give(both),
            Err(why) => {
                // The user picks. A view that is behind can still send more, which then is compared with `text`.
                let (theirs, version) = self.base.clone();
                self.tear(why, theirs, version);
                self.give(text);
            }
        }
        self.touched(now);
    }

    fn touched(&mut self, now: f64) {
        self.changed = Some(now);
        self.first.get_or_insert(now);
        self.unheard = None;
        self.failed = false;
        // One that isn't on the disk any more is made again only with [`Self::save`].
        if self.base.1.is_some()
            && let Stands::Unsaved(_) = self.stands
        {
            self.stands = Stands::Open;
        }
    }

    /// Replaces what the user sees.
    fn give(&mut self, text: String) {
        if text != self.mine {
            let before = std::mem::replace(&mut self.mine, text);
            self.given.push((self.turn, before));
            self.turn += 1;
        }
    }

    /// Saves without waiting for a pause, also what didn't save before.
    pub fn save(&mut self) {
        if let Stands::Unsaved(_) = self.stands {
            self.stands = Stands::Open;
        }
        self.unheard = None;
        self.failed = false;
        (self.changed, self.first) = (None, None);
    }

    /// The same for a window that closes. What didn't save before waits for the user.
    pub(crate) fn hurry(&mut self) {
        if self.stands == Stands::Open {
            (self.changed, self.first) = (None, None);
        }
    }

    /// Gives up what isn't saved. A file that is gone is shut then.
    pub fn discard(&mut self) {
        let Stands::Unsaved(why) = &self.stands else { return };
        self.stands = if self.base.1.is_some() { Stands::Open } else { Stands::Shut(why.clone()) };
        self.give(self.base.0.clone());
        (self.changed, self.first) = (None, None);
        (self.busy, self.given_up, self.unheard, self.failed) = (false, true, None, false);
        // With half of what was given up on the disk, what was there before has to be written again.
        if !self.half {
            self.unsure = None;
        }
    }

    /// Ends [`Stands::Torn`]. Does nothing when there is nothing to pick from.
    pub fn keep(&mut self, keep: Keep) {
        let Stands::Torn { theirs, version, .. } = &self.stands else { return };
        self.base = (theirs.clone(), version.clone());
        self.stands = Stands::Open;
        if keep == Keep::Theirs {
            if let Err(why) = self.editor.check(&self.base.0) {
                self.stands = Stands::Shut(why);
            }
            self.give(self.base.0.clone());
        }
        (self.changed, self.first) = (None, None);
    }

    /// The page says whether the user is in the middle of something.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_busy(&mut self, busy: bool) {
        self.typed |= busy && !self.busy && !self.given_up;
        self.busy = busy && !self.given_up;
        if !self.busy
            && let Some(before) = self.unheard.take()
        {
            // The page is done after all, and has sent what there was. What came from the disk meanwhile stays, also that the
            // file is gone.
            if self.base.1.is_some()
                && let Stands::Unsaved(_) = self.stands
            {
                self.stands = before;
            }
        }
    }

    /// The page is there, but didn't finish in time. What the user is in the middle of isn't lost yet, so the file comes
    /// back.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn unheard(&mut self) {
        self.page = None;
        if let Stands::Open | Stands::Unsaved(_) = self.stands {
            let why = "the editor didn't finish what you are in the middle of".to_owned();
            self.unheard = Some(std::mem::replace(&mut self.stands, Stands::Unsaved(why)));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_busy(&self) -> bool {
        self.busy
    }

    /// Only a page can fail to start.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn shut(&mut self, why: String) {
        self.stands = Stands::Shut(why);
    }

    pub(crate) fn keep_open(&mut self) {
        self.closing = false;
        self.page = None;
        self.given_up = false;
    }

    /// Whether the page has to finish now, and until when.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn last_words(&self) -> Option<f64> {
        self.page
    }

    /// The page has sent everything, or it takes too long.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn heard_out(&mut self) {
        self.page = None;
        self.busy = false;
    }

    /// Saves what isn't, and then is [`Self::is_closed`]. A page that is `there` finishes first. `Err` says why it has to
    /// stay.
    pub(crate) fn close(&mut self, there: bool, now: f64) -> Result<(), String> {
        match &self.stands {
            Stands::Torn { why, .. } => Err(why.clone()),
            Stands::Unsaved(why) if !self.is_unchanged() => Err(why.clone()),
            // It is gone, and nobody wants it back, unless something is still open in the page.
            Stands::Unsaved(_) => {
                self.closing = true;
                self.page = (there && self.busy).then_some(now + LAST_WORDS);
                Ok(())
            }
            _ => {
                self.save();
                self.closing = true;
                self.page = (there && !self.given_up).then_some(now + LAST_WORDS);
                Ok(())
            }
        }
    }

    pub(crate) fn is_closing(&self) -> bool {
        self.closing
    }

    pub(crate) fn is_closed(&self) -> bool {
        // The user has nothing in a file that is shut.
        let shut = matches!(self.stands, Stands::Shut(_));
        let writes = matches!(self.asked, Some(Asked::Write(..)));
        let is_new = self.stands == Stands::Reads && !self.stale && self.asked.is_none();
        self.closing
            && self.unheard.is_none()
            && self.page.is_none()
            && !writes
            && !is_new
            && (shut || self.is_unchanged())
    }

    /// Why a file that was closed has to be shown again. Says it once.
    pub(crate) fn comes_back(&mut self) -> Option<String> {
        let (Stands::Torn { why, .. } | Stands::Unsaved(why)) = &self.stands else { return None };
        if matches!(self.stands, Stands::Unsaved(_)) && self.is_unchanged() && self.unheard.is_none() {
            return None;
        }
        self.page = None;
        std::mem::take(&mut self.closing).then(|| why.clone())
    }

    /// When [`Self::next`] has something to save.
    pub(crate) fn due(&self) -> Option<f64> {
        if self.waits_for_room() && self.asked.is_none() {
            return self.again;
        }
        let waits = self.asked.is_none() && !self.is_on_disk() && self.stands == Stands::Open;
        self.rests().filter(|_| waits)
    }

    /// Whether the save that failed is tried again by itself.
    fn waits_for_room(&self) -> bool {
        self.failed && !self.closing && matches!(self.stands, Stands::Unsaved(_)) && !self.is_on_disk()
    }

    /// When what the user changed is to be saved.
    fn rests(&self) -> Option<f64> {
        Some((self.changed? + REST).min(self.first? + LONGEST))
    }

    /// What is to be asked for now. Goes out before the next call of this, and [`Self::sent`] is told.
    pub(crate) fn next(&mut self, now: f64) -> Option<Command> {
        if self.outside {
            return None;
        }
        let (directory, path) = (self.directory.clone(), self.path.clone());
        // Watching starts first, so that no change falls between the two.
        if !std::mem::replace(&mut self.watched, true) {
            return Some(Command::Watch { directory, path });
        }
        if self.asked.is_some() {
            return None;
        }
        if std::mem::take(&mut self.stale) {
            self.asked = Some(Asked::Read(None));
            return Some(Command::Read { directory, path });
        }
        let is_new = self.stands == Stands::Reads && self.base.1.is_none();
        let rested = self.closing || self.rests().is_none_or(|rests| now >= rests);
        let again = self.waits_for_room() && now >= *self.again.get_or_insert(now + AGAIN);
        if self.held || !(is_new || again || self.stands == Stands::Open && !self.is_on_disk() && rested) {
            return None;
        }
        self.again = None;
        (self.changed, self.first) = (None, None);
        if let Err(why) = self.editor.check(&self.mine) {
            self.stands = Stands::Unsaved(format!("it couldn't be opened again: {why}"));
            return None;
        }
        self.asked = Some(Asked::Write(None, self.mine.clone()));
        Some(Command::Write { directory, path, text: self.mine.clone(), from: self.base.1.clone() })
    }

    pub(crate) fn sent(&mut self, command: &Command, ticket: Ticket) {
        match (command, &mut self.asked) {
            (Command::Watch { .. }, _) => self.watch = Some(ticket),
            (Command::Read { .. }, Some(Asked::Read(place))) => *place = Some(ticket),
            (Command::Write { .. }, Some(Asked::Write(place, _))) => *place = Some(ticket),
            _ => unreachable!("{command:?} isn't from this file"),
        }
    }

    pub(crate) fn hear(&mut self, update: &Update) {
        match update {
            Update::FileChanged { directory, path } => {
                self.stale |= *directory == self.directory && *path == self.path;
            }
            // Changes may have been missed.
            Update::Connected => (self.stale, self.watched) = (self.stale || self.stands != Stands::Reads, false),
            Update::File { ticket, file, version } if self.answers(*ticket) => {
                self.asked = None;
                let data = file.data.as_deref().ok_or("its content didn't arrive".to_owned());
                let bytes = data.and_then(|data| {
                    base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|odd| format!("it arrived broken: {odd}"))
                });
                // It can end in the middle of a letter, and isn't text then.
                if bytes.as_ref().is_ok_and(|bytes| self.is_half(bytes, version)) {
                    return self.broke_off(version.clone());
                }
                match bytes.and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it isn't text".to_owned())) {
                    Ok(text) => self.arrived(text, version.clone()),
                    Err(why) => self.failed(why),
                }
            }
            Update::Written { ticket, version } if self.answers(*ticket) => {
                let Some(Asked::Write(_, text)) = self.asked.take() else { unreachable!("a read was written") };
                self.base = (text, Some(version.clone()));
                (self.unsure, self.half) = (None, false);
                if self.stands == Stands::Reads || self.failed && matches!(self.stands, Stands::Unsaved(_)) {
                    self.stands = Stands::Open;
                }
                self.failed = false;
            }
            Update::Refused { ticket, why } if self.watch == Some(*ticket) => {
                self.watch = None;
                self.blind = Some(why.words().to_owned());
            }
            Update::Refused { ticket, why } if self.answers(*ticket) => {
                match (self.asked.take(), why) {
                    (Some(Asked::Write(..)), Refusal::Changed(_)) => (self.stale, self.refused) = (true, true),
                    // Whether it was written shows when it is read.
                    (Some(Asked::Write(_, text)), Refusal::Unsure(_)) => {
                        (self.stale, self.unsure) = (true, Some(text));
                    }
                    (Some(Asked::Read(_)), why) | (_, why @ Refusal::NoFile { .. }) => {
                        if let Refusal::NoFile { .. } = why {
                            // Whatever was written is gone with it.
                            (self.unsure, self.half) = (None, false);
                        }
                        // It may be gone. If it isn't, writing it as a new one is refused, and it is read again.
                        self.base.1 = None;
                        self.failed(why.words().to_owned());
                    }
                    (_, why) => {
                        // A new file isn't made by itself later on.
                        self.failed = self.base.1.is_some();
                        self.failed(why.words().to_owned());
                    }
                }
            }
            _ => {}
        }
    }

    fn answers(&self, ticket: Ticket) -> bool {
        self.asked.as_ref().is_some_and(|asked| asked.is(ticket))
    }

    fn failed(&mut self, why: String) {
        match &mut self.stands {
            Stands::Reads | Stands::Shut(_) => self.stands = Stands::Shut(why),
            // What there is to pick from is known all the same.
            Stands::Torn { version, .. } => *version = None,
            _ => self.stands = Stands::Unsaved(why),
        }
    }

    /// Whether a file with `there` in it is what is left of a save from here.
    fn is_half(&self, there: &[u8], version: &str) -> bool {
        let Some(wrote) = &self.unsure else { return false };
        let before = self.base.0.as_bytes();
        // The half of an earlier save, when a later one didn't arrive at all.
        let is_known = self.base.1.as_deref() == Some(version) && there != before;
        is_known || types::is_half_written(there, wrote.as_bytes(), before)
    }

    /// Only a part of the last save is on the disk, as `version`. Nobody else changed anything, so all of it is written over
    /// that.
    fn broke_off(&mut self, version: String) {
        self.half = true;
        self.base.1 = Some(version.clone());
        match &mut self.stands {
            Stands::Torn { version: at, .. } => *at = Some(version),
            // It goes on saying why, until it is saved.
            Stands::Unsaved(_) if self.failed => {}
            stands => *stands = Stands::Open,
        }
    }

    /// The user has to pick.
    fn tear(&mut self, why: String, theirs: String, version: Option<String>) {
        self.theirs_opens = self.editor.check(&theirs).is_ok();
        self.stands = Stands::Torn { why, theirs, version };
    }

    /// The file on disk is `theirs`.
    fn arrived(&mut self, theirs: String, version: String) {
        let checked = self.editor.check(&theirs);
        let unsure = self.unsure.take();
        self.half = false;
        let refused = std::mem::take(&mut self.refused);
        if unsure.as_ref() == Some(&theirs) {
            // It was written after all.
            self.base.0.clone_from(&theirs);
        }
        let untouched =
            matches!(self.stands, Stands::Reads | Stands::Shut(_)) || self.mine == self.base.0 && unsure.is_none();
        if untouched || self.mine == theirs {
            self.stands = checked.map_or_else(Stands::Shut, |()| Stands::Open);
            self.give(theirs.clone());
            self.base = (theirs, Some(version));
            return;
        }
        if let Stands::Torn { why, theirs: known, version: at } = &mut self.stands
            && *known == self.base.0
        {
            // The user's text wasn't made from what is on disk, so only they can say what becomes of it.
            (*known, *at) = (theirs.clone(), Some(version.clone()));
            let opened = std::mem::replace(&mut self.theirs_opens, checked.is_ok());
            match checked {
                Err(problem) => *why = problem,
                // What was wrong with it isn't any more.
                Ok(()) if !opened => {
                    *why = "Somebody else changed this file too, so only one of the two can stay.".to_owned();
                }
                Ok(()) => {}
            }
            self.base = (theirs, Some(version));
            return;
        }
        if self.base.0 == theirs {
            // Saving it at once again would be refused again, and so on.
            if refused && self.base.1.as_ref() == Some(&version) {
                self.failed = true;
                self.failed(types::REFUSED_UNCHANGED.to_owned());
                return;
            }
            self.base.1 = Some(version);
            self.stands = Stands::Open;
            return;
        }
        let merge = |base: &str, theirs: &str| self.editor.merge(base, &self.mine, theirs);
        // What was written when the connection broke may be in it, and the user may have taken that back since. So it is
        // taken out first, which changes nothing when it isn't there.
        let without = unsure.as_ref().and_then(|wrote| self.editor.merge(wrote, &self.base.0, &theirs).ok());
        let merged = checked.and_then(|()| {
            let merged = merge(&self.base.0, without.as_ref().unwrap_or(&theirs));
            merged.or_else(|why| merge(unsure.as_ref().ok_or(why)?, &theirs))
        });
        match merged {
            Ok(both) => {
                self.stands = Stands::Open;
                self.give(both);
                self.base = (theirs, Some(version));
            }
            Err(why) => self.tear(why, theirs, Some(version)),
        }
    }
}

/// How wide words get that stand alone.
const WORDS: f32 = 480.0;

/// What stands above the editor, and in its place when the file isn't open.
pub(crate) fn view<H: EditorsHost>(s: &H, file: &File, editor: impl FnOnce(&H) -> El) -> El {
    let look = s.look();
    let key = |what: &str| format!("{what}-{}/{}", file.directory, file.path);
    let all = col().key(key("editor")).w_full().h_full().fill(look.chat);
    let instead = |words: String| {
        let words = rune::text(words).font(text::BODY).color(look.muted).wrap_anywhere().max_w(WORDS);
        col().w_full().h_full().center().padding(space::XL).child(words)
    };
    let button = |what: &str, words: &str, act: fn(&mut File)| {
        let (directory, path) = (file.directory.clone(), file.path.clone());
        look::button(look, &key(what), words).fill(look.selected).on_press(move |s: &mut H, tx: &mut Tx| {
            s.editors_mut().file_mut(&directory, &path).into_iter().for_each(act);
            crate::poll(s, tx);
        })
    };
    let bar = |what: &str, words: String, buttons: Vec<El>| {
        let words = rune::text(words).font(text::BODY).color(look.text).wrap_anywhere().w_full();
        // Without room beside the words, the buttons go below them.
        let words = col().grow(1.0).min_w(260.0).child(words);
        let buttons = row().shrink_by(0.0).gap(space::S).children(buttons);
        let bar = row().flex_wrap().w_full().items_center().gap(space::S).px(space::L).py(space::S).fill(look.raised);
        let bar = bar.role("alert").child(words).child(buttons);
        col().key(key(what)).w_full().shrink_by(0.0).child(bar).child(look::line_across(look))
    };
    let above = match file.stands() {
        Stands::Reads => return all.child(instead(format!("Reading {}…", file.path))),
        Stands::Shut(why) => return all.child(instead(format!("{} can't be opened here: {why}", file.name()))),
        Stands::Open => None,
        Stands::Unsaved(why) => {
            let discard = button("discard", "Discard", File::discard);
            let buttons = vec![button("again", "Try again", File::save), discard];
            Some(bar("unsaved", format!("Not saved: {why}"), buttons))
        }
        Stands::Torn { why, .. } => {
            let mine = button("mine", "Keep mine", |file| file.keep(Keep::Mine));
            let theirs = button("theirs", "Use the agent's", |file| file.keep(Keep::Theirs));
            let theirs = file.theirs_opens.then_some(theirs);
            Some(bar("torn", why.clone(), [mine].into_iter().chain(theirs).collect()))
        }
    };
    let blind = file.blind.as_ref().map(|why| {
        bar("blind", format!("What others change in this file shows only after the next save: {why}"), Vec::new())
    });
    let editor = col().key(key("content")).w_full().grow(1.0).min_h(0.0).child(editor(s));
    all.children(blind).children(above).child(editor)
}

#[cfg(test)]
mod tests {
    use types::Attachment;

    use super::*;
    use crate::docs::Docs;

    /// A file on a disk that somebody else writes to as well, and what is on its way there.
    struct Disk {
        file: File,
        text: Option<String>,
        /// What is there in its place after a save that broke off.
        half: Option<Vec<u8>>,
        tickets: u64,
        now: f64,
    }

    impl Disk {
        fn new(text: Option<&str>) -> Disk {
            let file = File::open(&Docs, "/work", "a.md");
            Disk { file, text: text.map(str::to_owned), half: None, tickets: 0, now: 0.0 }
        }

        fn version(&self) -> Option<String> {
            let half = self.half.as_ref().map(|half| format!("half:{half:?}"));
            half.or(self.text.as_ref().map(|text| format!("v:{text}")))
        }

        /// What the file asks for next, with its ticket.
        fn ask(&mut self) -> Option<(Command, Ticket)> {
            let command = self.file.next(self.now)?;
            self.tickets += 1;
            self.file.sent(&command, Ticket(self.tickets));
            Some((command, Ticket(self.tickets)))
        }

        /// Does as the adapter promises in `types::Command`.
        fn answer(&mut self, (command, ticket): (Command, Ticket)) {
            let refused = |why| Update::Refused { ticket, why };
            let update = match command {
                Command::Watch { .. } => return,
                Command::Read { .. } => match (&self.text, self.version()) {
                    (Some(text), Some(version)) => {
                        let bytes = self.half.as_deref().unwrap_or(text.as_bytes());
                        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                        let file = Attachment { name: "a.md".into(), mime: "text/markdown".into(), data: Some(data) };
                        Update::File { ticket, file, version }
                    }
                    _ => refused(Refusal::NoFile { why: "there is no such file".into(), path: "a.md".into() }),
                },
                Command::Write { from: Some(_), .. } if self.text.is_none() => {
                    refused(Refusal::NoFile { why: "it was deleted".into(), path: "a.md".into() })
                }
                Command::Write { from, .. } if from != self.version() => refused(Refusal::Changed("changed".into())),
                Command::Write { text, .. } => {
                    (self.text, self.half) = (Some(text), None);
                    Update::Written { ticket, version: self.version().unwrap() }
                }
                other => panic!("not for a file: {other:?}"),
            };
            self.file.hear(&update);
        }

        fn run(&mut self) {
            while let Some(asked) = self.ask() {
                self.answer(asked);
            }
        }

        fn rest(&mut self) {
            self.now += REST;
            self.run();
        }

        fn others(&mut self, text: &str) {
            self.text = Some(text.to_owned());
            self.file.hear(&Update::FileChanged { directory: "/work".into(), path: "a.md".into() });
        }

        fn others_deleted(&mut self) {
            self.text = None;
            self.file.hear(&Update::FileChanged { directory: "/work".into(), path: "a.md".into() });
        }

        fn typed(&mut self, text: &str) {
            let turn = self.file.turn();
            self.file.change(text.to_owned(), turn, self.now);
        }

        fn both(&self) -> (&str, &str) {
            (self.file.text(), self.text.as_deref().unwrap())
        }
    }

    const TEXT: &str = "one\n\ntwo\n\nthree\n";

    fn opened() -> Disk {
        let mut disk = Disk::new(Some(TEXT));
        disk.run();
        assert_eq!((disk.file.stands(), disk.file.text()), (&Stands::Open, TEXT));
        disk
    }

    #[test]
    fn typing_is_saved_when_it_rests() {
        let mut disk = opened();
        disk.typed("ONE\n");
        disk.run();
        assert_eq!(disk.both(), ("ONE\n", TEXT), "not while typing");
        assert_eq!(disk.file.due(), Some(REST));
        disk.rest();
        assert_eq!(disk.both(), ("ONE\n", "ONE\n"));
        assert!(disk.file.is_saved());
    }

    #[test]
    fn what_is_typed_while_it_saves_is_saved_next() {
        let mut disk = opened();
        disk.typed("a\n");
        disk.now += REST;
        let write = disk.ask().unwrap();
        disk.typed("ab\n");
        disk.answer(write);
        assert_eq!(disk.both(), ("ab\n", "a\n"));
        assert!(!disk.file.is_saved());
        disk.rest();
        assert_eq!(disk.both(), ("ab\n", "ab\n"));
    }

    #[test]
    fn a_change_by_somebody_else_shows() {
        let mut disk = opened();
        disk.others("new\n");
        disk.run();
        assert_eq!((disk.file.text(), disk.file.turn()), ("new\n", 2));
    }

    /// Whichever of the two comes first, and whether or not the window heard of it.
    #[test]
    fn two_changes_at_once_are_both_kept() {
        let (mine, theirs) = (TEXT.replace("one", "ONE"), TEXT.replace("three", "THREE"));
        let wanted = "ONE\n\ntwo\n\nTHREE\n";
        let mut heard = opened();
        heard.typed(&mine);
        heard.others(&theirs);
        heard.rest();
        assert_eq!(heard.both(), (wanted, wanted));

        let mut refused = opened();
        refused.typed(&mine);
        refused.text = Some(theirs);
        refused.rest();
        assert_eq!(refused.both(), (wanted, wanted));
    }

    #[test]
    fn the_same_lines_are_asked_about_and_nothing_is_written_meanwhile() {
        for (keep, wanted) in [(Keep::Mine, "MINE\n\ntwo\n\nthree\n!"), (Keep::Theirs, "THEIRS\n\ntwo\n\nthree\n")] {
            let mut disk = opened();
            disk.typed(&TEXT.replace("one", "MINE"));
            disk.others(&TEXT.replace("one", "THEIRS"));
            disk.rest();
            assert!(matches!(disk.file.stands(), Stands::Torn { .. }));
            disk.typed(&(TEXT.replace("one", "MINE") + "!"));
            disk.rest();
            assert_eq!(disk.text.as_deref().unwrap(), TEXT.replace("one", "THEIRS"));
            assert!(disk.file.close(false, disk.now).is_err());
            disk.file.keep(keep);
            disk.rest();
            assert_eq!(disk.both(), (wanted, wanted));
        }
    }

    /// A web page hears of a change later than it happens.
    #[test]
    fn a_view_that_is_behind_loses_nothing() {
        let mut disk = opened();
        let behind = disk.file.turn();
        disk.others(&TEXT.replace("three", "THREE"));
        disk.run();
        disk.file.change(TEXT.replace("one", "O"), behind, disk.now);
        disk.file.change(TEXT.replace("one", "ONE"), behind, disk.now);
        assert_eq!(disk.file.text(), "ONE\n\ntwo\n\nTHREE\n");
        disk.rest();
        assert_eq!(disk.both().1, "ONE\n\ntwo\n\nTHREE\n");
        disk.others("all new\n");
        disk.run();
        disk.file.change("mine\n".into(), behind, disk.now);
        assert!(matches!(disk.file.stands(), Stands::Torn { theirs, .. } if theirs == "all new\n"));
        assert_eq!(disk.file.text(), "mine\n");
    }

    #[test]
    fn an_answer_that_was_lost_is_looked_up() {
        let mut disk = opened();
        disk.typed("new\n");
        disk.now += REST;
        let (command, ticket) = disk.ask().unwrap();
        disk.text = Some("new\n".into());
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Unsure("the connection broke".into()) });
        assert!(matches!(command, Command::Write { .. }));
        disk.run();
        assert!(disk.file.is_saved());
    }

    #[test]
    fn a_failure_is_said_and_closing_waits() {
        let mut disk = opened();
        disk.typed("new\n");
        assert_eq!(disk.file.close(false, disk.now), Ok(()));
        assert!(!disk.file.is_closed());
        let (_, ticket) = disk.ask().expect("closing doesn't wait for a pause");
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Failed("the disk is full".into()) });
        assert_eq!(disk.file.comes_back().as_deref(), Some("the disk is full"));
        assert_eq!(disk.file.comes_back(), None);
        assert!(disk.file.close(false, disk.now).is_err() && !disk.file.is_closed());
        assert!(disk.ask().is_none(), "it doesn't try again and again");
        disk.file.save();
        assert_eq!(disk.file.close(false, disk.now), Ok(()));
        disk.run();
        assert!(disk.file.is_closed());
        assert_eq!(disk.both().1, "new\n");
    }

    #[test]
    fn a_new_file_never_replaces_one() {
        for (there, wanted) in [(None, Docs.blank()), (Some(TEXT), TEXT.to_owned())] {
            let mut disk = Disk::new(there);
            disk.file = File::create(&Docs, "/work", "a.md");
            disk.run();
            assert_eq!(disk.both(), (&*wanted, &*wanted));
            assert_eq!(disk.file.stands(), &Stands::Open);
        }
    }

    #[test]
    fn a_file_that_was_deleted_comes_back_when_the_user_wants() {
        let mut disk = opened();
        disk.others("");
        disk.text = None;
        disk.run();
        assert!(matches!(disk.file.stands(), Stands::Unsaved(_)));
        assert_eq!(disk.file.text(), TEXT);
        disk.file.save();
        disk.run();
        assert_eq!(disk.both().1, TEXT);
    }

    #[test]
    fn a_missing_file_and_one_that_is_no_text_stay_shut() {
        let mut disk = Disk::new(None);
        disk.run();
        assert_eq!(disk.file.stands(), &Stands::Shut("there is no such file".into()));
        let mut disk = Disk::new(Some(""));
        disk.ask();
        let (_, ticket) = disk.ask().unwrap();
        let file = Attachment { data: Some("//8=".into()), ..Attachment::default() };
        disk.file.hear(&Update::File { ticket, file, version: "1".into() });
        assert_eq!(disk.file.stands(), &Stands::Shut("it isn't text".into()));
        assert!(disk.ask().is_none());
    }

    /// The user writes, somebody else changes the same and deletes the file, and only then the page's change arrives.
    #[test]
    fn a_change_to_a_deleted_file_is_kept() {
        for keep in [Keep::Mine, Keep::Theirs] {
            let mut disk = opened();
            let behind = disk.file.turn();
            disk.others(&TEXT.replace("one", "THEIRS"));
            disk.run();
            disk.text = None;
            disk.others_deleted();
            disk.run();
            disk.file.change(TEXT.replace("one", "MINE"), behind, disk.now);
            assert!(matches!(disk.file.stands(), Stands::Torn { version: None, .. }), "{:?}", disk.file.stands());
            assert!(disk.file.text().contains("MINE"));
            disk.file.keep(keep);
            disk.rest();
            assert!(disk.both().1.contains(if keep == Keep::Mine { "MINE" } else { "THEIRS" }));
        }
    }

    #[test]
    fn picking_twice_does_nothing() {
        let mut disk = opened();
        disk.file.keep(Keep::Theirs);
        assert_eq!((disk.file.stands(), disk.file.text()), (&Stands::Open, TEXT));
    }

    /// The page still shows the user's text when they take the other one, and they go on writing in it.
    #[test]
    fn what_was_taken_is_never_overwritten_by_a_page_that_is_behind() {
        let mut disk = opened();
        let behind = disk.file.turn();
        let mine = TEXT.replace("one", "MINE");
        disk.file.change(mine.clone(), behind, disk.now);
        disk.others(&TEXT.replace("one", "THEIRS"));
        disk.run();
        disk.file.keep(Keep::Theirs);
        // Elsewhere: both stay.
        disk.file.change(mine.replace("three", "THREE"), behind, disk.now);
        assert_eq!(disk.file.text(), "THEIRS\n\ntwo\n\nTHREE\n");
        // In the same place: the user is asked again.
        disk.file.change(mine.replace("three", "THREE").replace("MINE", "MORE"), behind, disk.now);
        assert!(matches!(disk.file.stands(), Stands::Torn { .. }));
        disk.rest();
        assert!(disk.both().1.contains("THEIRS"));
    }

    #[test]
    fn a_page_that_is_behind_goes_on_while_the_user_is_asked() {
        let mut disk = opened();
        let behind = disk.file.turn();
        disk.others(&TEXT.replace("one", "THEIRS"));
        disk.run();
        for text in ["M", "MI", "MINE"] {
            disk.file.change(TEXT.replace("one", text), behind, disk.now);
        }
        assert_eq!(disk.file.text(), TEXT.replace("one", "MINE"));
        disk.file.keep(Keep::Mine);
        disk.rest();
        assert_eq!(disk.both().1, TEXT.replace("one", "MINE"));
    }

    /// Such as after a reconnect.
    #[test]
    fn a_question_stays_when_the_file_is_read_again() {
        for again in [None, Some("four"), Some("gone")] {
            let mut disk = opened();
            let behind = disk.file.turn();
            let theirs = TEXT.replace("one", "THEIRS");
            disk.others(&theirs);
            disk.run();
            disk.file.change(TEXT.replace("one", "MINE"), behind, disk.now);
            match again {
                None => disk.file.hear(&Update::Connected),
                Some("gone") => disk.others_deleted(),
                Some(more) => disk.others(&(theirs.clone() + more)),
            }
            disk.rest();
            disk.rest();
            assert!(matches!(disk.file.stands(), Stands::Torn { .. }), "{again:?}: {:?}", disk.file.stands());
            assert!(disk.text.as_ref().is_none_or(|text| text.contains("THEIRS")));
            disk.file.keep(Keep::Theirs);
            assert!(disk.file.text().contains("THEIRS"));
        }
    }

    #[test]
    fn typing_without_a_pause_is_saved_after_a_while() {
        let mut disk = opened();
        let mut saved = Vec::new();
        for step in 0..60 {
            disk.now = f64::from(step) * 0.2;
            disk.typed(&format!("{step}\n"));
            disk.run();
            if disk.both().1 == format!("{step}\n") {
                saved.push(step);
            }
        }
        // The first at 5 seconds, the next one 5 seconds after the first change behind it.
        assert_eq!(saved, [25, 51]);
    }

    /// The first save arrives, but not the word of it. The user has written on.
    #[test]
    fn nobody_is_asked_about_their_own_text() {
        for others in [false, true] {
            let mut disk = opened();
            disk.typed(&TEXT.replace("one", "MI"));
            disk.now += REST;
            let (command, ticket) = disk.ask().unwrap();
            let Command::Write { text, .. } = command else { panic!("{command:?}") };
            disk.text = Some(if others { text.replace("three", "THREE") } else { text });
            disk.typed(&TEXT.replace("one", "MINE"));
            disk.file.hear(&Update::Refused { ticket, why: Refusal::Unsure("the connection broke".into()) });
            disk.rest();
            assert_eq!(disk.file.stands(), &Stands::Open);
            let wanted = TEXT.replace("one", "MINE");
            assert_eq!(disk.both().1, if others { wanted.replace("three", "THREE") } else { wanted });
        }
    }

    #[test]
    fn a_deleted_file_closes_without_a_question_unless_something_would_be_lost() {
        let mut disk = opened();
        disk.others_deleted();
        disk.run();
        assert_eq!(disk.file.close(false, disk.now), Ok(()));
        disk.run();
        assert!(disk.file.is_closed() && disk.text.is_none(), "it doesn't come back by itself");
        assert_eq!(disk.file.comes_back(), None);

        let mut disk = opened();
        disk.typed("new\n");
        disk.others_deleted();
        disk.run();
        assert!(disk.file.close(false, disk.now).is_err());
        disk.file.discard();
        assert!(matches!(disk.file.stands(), Stands::Shut(_)));
        assert_eq!(disk.file.close(false, disk.now), Ok(()));
        disk.run();
        assert!(disk.file.is_closed() && disk.text.is_none());
    }

    #[test]
    fn a_new_file_that_couldn_t_be_made_closes() {
        let mut disk = Disk::new(None);
        disk.file = File::create(&Docs, "/work", "a.md");
        disk.ask();
        let (_, ticket) = disk.ask().unwrap();
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Failed("no such folder".into()) });
        disk.file.close(false, disk.now).unwrap();
        assert!(disk.ask().is_none() && disk.file.is_closed());
    }

    #[test]
    fn what_a_full_disk_refused_can_be_discarded() {
        let mut disk = opened();
        disk.typed("new\n");
        disk.now += REST;
        let (_, ticket) = disk.ask().unwrap();
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Failed("the disk is full".into()) });
        assert!(disk.file.close(false, disk.now).is_err());
        disk.file.discard();
        assert_eq!((disk.file.stands(), disk.file.text()), (&Stands::Open, TEXT));
        assert_eq!(disk.file.close(false, disk.now), Ok(()));
        disk.run();
        assert!(disk.file.is_closed());
        assert_eq!(disk.both().1, TEXT);
    }

    #[test]
    fn a_file_is_read_again_after_a_reconnect() {
        let mut disk = opened();
        // Nobody heard of this one.
        disk.text = Some("new\n".into());
        disk.file.hear(&Update::Connected);
        assert!(matches!(disk.ask(), Some((Command::Watch { .. }, _))), "it is watched again, and first");
        disk.run();
        assert_eq!(disk.file.text(), "new\n");
    }

    #[test]
    fn closing_during_a_save_waits_for_what_was_written_since() {
        let mut disk = opened();
        disk.typed("a\n");
        disk.now += REST;
        let write = disk.ask().unwrap();
        disk.typed("ab\n");
        assert_eq!(disk.file.close(false, disk.now), Ok(()));
        assert!(!disk.file.is_closed());
        disk.answer(write);
        assert!(!disk.file.is_closed());
        disk.run();
        assert!(disk.file.is_closed());
        assert_eq!(disk.both().1, "ab\n");
    }

    /// The text is the one on disk again, but not for long: another one is on its way there.
    #[test]
    fn closing_waits_for_a_save_that_the_user_took_back() {
        let mut disk = opened();
        disk.typed("a\n");
        disk.now += REST;
        let write = disk.ask().unwrap();
        disk.typed(TEXT);
        disk.file.close(false, disk.now).unwrap();
        assert!(!disk.file.is_closed());
        disk.answer(write);
        disk.run();
        assert!(disk.file.is_closed());
        assert_eq!(disk.both().1, TEXT);
    }

    #[test]
    fn a_save_names_the_version_it_was_made_from() {
        let mut disk = opened();
        disk.typed("a\n");
        disk.now += REST;
        let Some((Command::Write { from, .. }, _)) = disk.ask() else { panic!("no save") };
        assert_eq!(from, Some(format!("v:{TEXT}")));
    }

    #[test]
    fn a_page_finishes_before_its_file_closes() {
        let mut disk = opened();
        disk.file.set_busy(true);
        assert!(!disk.file.is_saved(), "an open cell isn't saved");
        disk.file.close(true, disk.now).unwrap();
        disk.run();
        assert!(!disk.file.is_closed());
        assert_eq!(disk.file.last_words(), Some(LAST_WORDS));
        disk.typed("the cell\n");
        disk.file.heard_out();
        disk.run();
        assert!(disk.file.is_closed());
        assert_eq!(disk.both().1, "the cell\n");
    }

    /// The page hangs with an open cell when its file is closed.
    #[test]
    fn a_file_comes_back_when_its_page_doesn_t_finish() {
        let hung = || {
            let mut disk = opened();
            disk.file.set_busy(true);
            disk.file.close(true, disk.now).unwrap();
            disk.file.unheard();
            assert!(!disk.file.is_closed());
            assert!(disk.file.comes_back().unwrap().contains("in the middle of"));
            assert!(matches!(disk.file.stands(), Stands::Unsaved(_)));
            disk
        };
        // It sends the cell after all.
        let mut disk = hung();
        disk.typed("the cell\n");
        disk.file.set_busy(false);
        disk.rest();
        assert_eq!((disk.both().1, disk.file.stands()), ("the cell\n", &Stands::Open));
        // It ends the cell without a change.
        let mut disk = hung();
        disk.file.set_busy(false);
        assert_eq!(disk.file.stands(), &Stands::Open);
        // The user closes it all the same. Nobody waits for the page again.
        let mut disk = hung();
        disk.file.discard();
        disk.file.set_busy(true);
        assert_eq!(disk.file.close(true, disk.now), Ok(()));
        disk.run();
        assert!(disk.file.is_closed());
        assert_eq!(disk.both().1, TEXT);
    }

    #[test]
    fn a_page_that_is_done_late_doesn_t_open_a_broken_file() {
        let mut disk = Disk::new(Some(&crate::whiteboard::Whiteboard.blank()));
        disk.file = File::open(&crate::whiteboard::Whiteboard, "/work", "a.md");
        disk.run();
        disk.file.set_busy(true);
        disk.file.close(true, disk.now).unwrap();
        disk.file.unheard();
        disk.others("{");
        disk.run();
        assert!(matches!(disk.file.stands(), Stands::Shut(_)));
        disk.file.set_busy(false);
        assert!(matches!(disk.file.stands(), Stands::Shut(_)), "{:?}", disk.file.stands());
    }

    #[test]
    fn an_open_cell_of_a_deleted_file_is_asked_for() {
        let deleted = || {
            let mut disk = opened();
            disk.file.set_busy(true);
            disk.others_deleted();
            disk.run();
            disk.file.close(true, disk.now).unwrap();
            disk.run();
            assert!(!disk.file.is_closed() && disk.file.last_words().is_some());
            disk
        };
        let mut disk = deleted();
        disk.typed("the cell\n");
        disk.file.heard_out();
        disk.run();
        assert!(!disk.file.is_closed() && disk.file.is_gone() && disk.text.is_none());
        assert!(disk.file.comes_back().is_some(), "only the user can say what becomes of it");
        disk.file.save();
        disk.run();
        assert_eq!(disk.both().1, "the cell\n");
        // There was nothing in the cell, so the file stays deleted, also when the page took too long.
        let mut disk = deleted();
        disk.file.unheard();
        assert!(disk.file.comes_back().is_some());
        disk.file.set_busy(false);
        disk.rest();
        assert_eq!(disk.text, None);
        assert_eq!(disk.file.close(true, disk.now), Ok(()));
        assert!(disk.file.is_closed());
    }

    /// Lines of a document that both sides change at random, with a view that is behind, lost answers, deleted files and
    /// picks. The user's newest words are on the disk at the end, or were given up by a pick, and theirs are never
    /// overwritten without one.
    #[test]
    fn nothing_is_lost_in_any_order() {
        // A small generator, so that a failure can be repeated by its number.
        fn next(seed: &mut u64, below: u64) -> u64 {
            *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (*seed >> 33) % below
        }
        for run in 0..3000_u64 {
            let mut seed = run;
            let text = |lines: &[u64]| lines.iter().map(|line| format!("{line}\n\n")).collect::<String>();
            let lines =
                |text: &str| -> Vec<u64> { text.split_whitespace().map(|line| line.parse().unwrap()).collect() };
            let mut disk = Disk::new(Some(&text(&[0; 6])));
            disk.run();
            // The page: the turn that it has, and what it shows.
            let (mut turn, mut shown) = (disk.file.turn(), disk.file.text().to_owned());
            // What each side wrote last into each line, and who was picked against since.
            let (mut mine, mut theirs, mut word) = ([0_u64; 6], [0_u64; 6], 1);
            let mut picked = false;
            for _ in 0..40 {
                match next(&mut seed, 9) {
                    0..=2 => {
                        let at = next(&mut seed, 6) as usize;
                        let mut all = lines(&shown);
                        (all[at], mine[at], theirs[at]) = (word, word, 0);
                        word += 1;
                        shown = text(&all);
                        disk.file.change(shown.clone(), turn, disk.now);
                    }
                    3 => {
                        let at = next(&mut seed, 6) as usize;
                        let mut all = lines(disk.text.as_deref().unwrap());
                        // Words of the user that are on the disk may be replaced by somebody who saw them.
                        (all[at], theirs[at], mine[at]) = (word, word, 0);
                        word += 1;
                        disk.others(&text(&all));
                    }
                    4 | 5 => (turn, shown) = (disk.file.turn(), disk.file.text().to_owned()),
                    6 => disk.rest(),
                    7 => {
                        disk.now += REST;
                        if let Some((Command::Write { text, from, .. }, ticket)) = disk.ask() {
                            let refused = from != disk.version();
                            if !refused {
                                disk.text = Some(text);
                            }
                            let why = if refused { Refusal::Changed("".into()) } else { Refusal::Unsure("".into()) };
                            disk.file.hear(&Update::Refused { ticket, why });
                        } else {
                            // A read or a watch that isn't answered would be asked for no more.
                            disk = {
                                disk.file.asked = None;
                                disk.file.stale = true;
                                disk
                            };
                        }
                    }
                    _ => {
                        if matches!(disk.file.stands(), Stands::Torn { .. }) {
                            disk.file.keep(if next(&mut seed, 2) == 0 { Keep::Mine } else { Keep::Theirs });
                            picked = true;
                        }
                    }
                }
            }
            disk.file.save();
            disk.rest();
            if picked || matches!(disk.file.stands(), Stands::Torn { .. }) {
                continue;
            }
            assert!(disk.file.is_saved(), "run {run}: {:?}", disk.file.stands());
            let end = lines(disk.both().1);
            for at in 0..6 {
                let wanted = mine[at].max(theirs[at]);
                assert!(
                    end[at] >= wanted || end[at] == mine[at] || end[at] == theirs[at],
                    "run {run}, line {at}: {end:?}"
                );
                if theirs[at] == 0 && mine[at] > 0 {
                    assert_eq!(end[at], mine[at], "run {run}, line {at}: the user's word is lost");
                }
            }
        }
    }

    /// A save arrives whole, not at all, or up to any byte, and the answer to it can be lost, or the window with it. Whatever
    /// the user typed last is on the disk once it has room again, with what others changed, and nobody is asked.
    #[test]
    fn a_save_that_breaks_off_is_never_taken_for_a_change() {
        let mut halves = 0;
        for run in 0..3000_u64 {
            let mut seed = run;
            let mut next = |below: usize| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (seed >> 33) as usize % below
            };
            let text = |mine: &str, theirs: usize| format!("{mine}\n\nżółw\n\n{theirs}\n\nthe end\n");
            let word = |next: &mut dyn FnMut(usize) -> usize| "ż".repeat(next(6)) + &"o".repeat(next(4) + 1);
            let (mut mine, mut theirs) = ("one".to_owned(), 0);
            let mut disk = Disk::new(Some(&text(&mine, theirs)));
            disk.run();
            for _ in 0..12 {
                mine = word(&mut next);
                let theirs_here = disk.file.text().split("\n\n").nth(2).unwrap().parse().unwrap();
                disk.typed(&text(&mine, theirs_here));
                // Nobody works on a file of which only a half is there.
                if disk.half.is_none() && next(3) == 0 {
                    theirs += 1;
                    let there = disk.text.as_deref().unwrap().split("\n\n").next().unwrap().to_owned();
                    disk.others(&text(&there, theirs));
                }
                disk.now += REST;
                while let Some(asked) = disk.ask() {
                    let (Command::Write { text, from, .. }, ticket) = &asked else {
                        disk.answer(asked);
                        continue;
                    };
                    if *from != disk.version() || next(3) == 0 {
                        disk.answer(asked);
                        continue;
                    }
                    let (text, ticket) = (text.clone(), *ticket);
                    let mut why = Refusal::Unsure("nobody knows".into());
                    match next(5) {
                        0 => why = Refusal::Failed("no room".into()),
                        1 => (disk.text, disk.half) = (Some(text), None),
                        // Over the old text, the same with the new length, as OpenCode's server does it, or alone.
                        way => {
                            let end = next(text.len());
                            let old = disk.half.clone().unwrap_or(disk.text.clone().unwrap().into_bytes());
                            let rest = if way > 1 && disk.half.is_none() { old.get(end..) } else { None };
                            let mut there = [&text.as_bytes()[..end], rest.unwrap_or_default()].concat();
                            if way == 3 && disk.half.is_none() {
                                there.resize(text.len(), 0);
                            }
                            if there == text.as_bytes() {
                                (disk.text, disk.half) = (Some(text), None);
                            } else if Some(&*there) != disk.text.as_deref().map(str::as_bytes) {
                                disk.half = Some(there);
                                halves += 1;
                            } else {
                                disk.half = None;
                            }
                        }
                    }
                    if next(3) == 0 && disk.file.to_keep().is_some() {
                        disk = next_window(disk);
                    } else {
                        disk.file.hear(&Update::Refused { ticket, why });
                    }
                    break;
                }
                let stands = disk.file.stands();
                assert!(!matches!(stands, Stands::Torn { .. } | Stands::Shut(_)), "run {run}: {stands:?}");
                assert!(disk.file.text().starts_with(&format!("{mine}\n")), "run {run}: {}", disk.file.text());
                assert!(disk.file.text().ends_with("the end\n"), "run {run}: {}", disk.file.text());
            }
            // The disk has room, and the user does nothing more.
            for _ in 0..3 {
                disk.now += AGAIN;
                disk.run();
            }
            let wanted = text(&mine, theirs);
            assert_eq!((disk.both(), &disk.half), ((&*wanted, &*wanted), &None), "run {run}");
            assert!(disk.file.is_saved(), "run {run}");
        }
        assert!(halves > 3000, "{halves}");
    }

    #[test]
    fn a_save_that_is_refused_for_nothing_rests_and_is_said() {
        let mut disk = opened();
        let new = TEXT.replace("one", "eins");
        disk.typed(&new);
        disk.now += REST;
        let (_, ticket) = disk.ask().unwrap();
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Changed("it was changed".into()) });
        let read = disk.ask().unwrap();
        disk.answer(read);
        assert!(disk.ask().is_none(), "not at once again");
        assert_eq!(disk.file.stands(), &Stands::Unsaved(types::REFUSED_UNCHANGED.into()));
        assert_eq!(disk.file.text(), new);
        // Somebody did change it while it rested.
        let theirs = TEXT.replace("three", "drei");
        disk.others(&theirs);
        disk.run();
        let both = new.replace("three", "drei");
        assert_eq!((disk.both(), disk.file.is_saved()), ((&*both, &*both), true));
    }

    #[test]
    fn what_was_given_up_after_half_of_it_was_written_leaves_the_file_as_it_was() {
        let mut disk = opened();
        let new = TEXT.replace("one", "eins");
        disk.typed(&new);
        disk.now += REST;
        let (_, ticket) = disk.ask().unwrap();
        disk.half = Some(new.as_bytes()[..6].to_vec());
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Unsure("nobody knows".into()) });
        let read = disk.ask().unwrap();
        disk.answer(read);
        let (_, ticket) = disk.ask().unwrap();
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Failed("no room".into()) });
        assert_eq!(disk.file.stands(), &Stands::Unsaved("no room".into()));
        disk.file.discard();
        disk.run();
        assert_eq!((disk.both(), &disk.half), ((TEXT, TEXT), &None));
    }

    #[test]
    fn a_save_that_failed_is_tried_again_by_itself() {
        let mut disk = opened();
        let new = TEXT.replace("one", "eins");
        disk.typed(&new);
        disk.now += REST;
        for _ in 0..2 {
            let (_, ticket) = disk.ask().unwrap();
            disk.file.hear(&Update::Refused { ticket, why: Refusal::Failed("no room".into()) });
            assert!(disk.ask().is_none());
            assert_eq!(disk.file.stands(), &Stands::Unsaved("no room".into()));
            assert_eq!(disk.file.due(), Some(disk.now + AGAIN));
            disk.now += AGAIN;
        }
        disk.run();
        assert_eq!((disk.both(), disk.file.stands()), ((&*new, &*new), &Stands::Open));
        assert!(disk.file.is_saved() && disk.file.due().is_none());
    }

    /// The user takes back what is on its way to the disk, and its answer never comes. `there`: it was written all the same.
    fn taken_back(there: bool) -> Disk {
        let mut disk = opened();
        disk.typed(&TEXT.replace("one", "998"));
        disk.now += REST;
        let (command, ticket) = disk.ask().unwrap();
        disk.typed(TEXT);
        assert!(!disk.file.is_saved(), "what is on the disk isn't known");
        let Command::Write { text, .. } = command else { panic!("not a write") };
        if there {
            disk.text = Some(text);
        }
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Unsure("the connection broke".into()) });
        disk
    }

    #[test]
    fn what_was_taken_back_while_it_was_written_doesnt_come_back() {
        for there in [true, false] {
            // Somebody else changes another line before it is read.
            let mut disk = taken_back(there);
            let theirs = disk.text.clone().unwrap().replace("three", "four");
            disk.others(&theirs);
            disk.rest();
            let wanted = TEXT.replace("three", "four");
            assert_eq!(disk.both(), (&*wanted, &*wanted), "{there}");
            // The file is closed at once.
            let mut disk = taken_back(there);
            assert_eq!(disk.file.close(false, disk.now), Ok(()));
            assert!(!disk.file.is_closed(), "{there}");
            disk.run();
            assert!(disk.file.is_closed());
            assert_eq!(disk.both(), (TEXT, TEXT), "{there}");
            // The window ends, before the answer or after it.
            let mut disk = next_window(taken_back(there));
            disk.rest();
            assert_eq!(disk.both(), (TEXT, TEXT), "{there}");
            assert!(disk.file.is_saved());
        }
        let mut disk = opened();
        disk.typed("998\n");
        disk.now += REST;
        let (Command::Write { text, .. }, _) = disk.ask().unwrap() else { panic!("not a write") };
        disk.typed(TEXT);
        disk.text = Some(text);
        let mut disk = next_window(disk);
        disk.rest();
        assert_eq!(disk.both(), (TEXT, TEXT));
    }

    #[test]
    fn a_file_that_is_gone_after_a_lost_answer_still_closes() {
        let mut disk = taken_back(true);
        disk.others_deleted();
        disk.rest();
        assert!(matches!(disk.file.stands(), Stands::Unsaved(_)));
        assert_eq!(disk.file.close(false, disk.now), Ok(()));
        assert!(disk.file.is_closed());
    }

    /// As in [`nothing_is_lost_in_any_order`], but the user's line goes back and forth between two words.
    #[test]
    fn the_last_of_two_words_is_on_the_disk_in_any_order() {
        for run in 0..3000_u64 {
            let mut seed = run;
            let mut next = |below: u64| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (seed >> 33) % below
            };
            let text = |mine: u64, theirs: u64| format!("{mine}\n\nbetween\n\n{theirs}\n");
            let line = |text: &str, at: usize| text.split_whitespace().nth(at).unwrap().parse::<u64>().unwrap();
            let mut disk = Disk::new(Some(&text(7, 0)));
            disk.run();
            let (mut mine, mut theirs) = (7, 0);
            for _ in 0..30 {
                match next(6) {
                    0 | 1 => {
                        mine = 7 + next(2);
                        let now = text(mine, line(disk.file.text(), 2));
                        disk.typed(&now);
                    }
                    2 => {
                        theirs += 1;
                        let now = text(line(disk.text.as_deref().unwrap(), 0), theirs);
                        disk.others(&now);
                    }
                    3 => disk.rest(),
                    4 if disk.file.to_keep().is_some() => disk = next_window(disk),
                    _ => {
                        // It is typed on while the answer to a write is lost, and then it was written or it wasn't.
                        disk.now += REST;
                        match disk.ask() {
                            Some((Command::Write { text: wrote, from, .. }, ticket)) => {
                                mine = 7 + next(2);
                                let now = text(mine, line(disk.file.text(), 2));
                                disk.typed(&now);
                                if from == disk.version() && next(2) == 0 {
                                    disk.text = Some(wrote);
                                }
                                disk.file.hear(&Update::Refused { ticket, why: Refusal::Unsure("".into()) });
                            }
                            Some(asked) => disk.answer(asked),
                            None => {}
                        }
                    }
                }
            }
            assert_eq!(disk.file.close(false, disk.now), Ok(()), "run {run}: {:?}", disk.file.stands());
            disk.rest();
            assert!(disk.file.is_closed(), "run {run}: {:?}", disk.file.stands());
            let wanted = text(mine, theirs);
            assert_eq!(disk.both(), (&*wanted, &*wanted), "run {run}");
        }
    }

    /// The file as the next window finds it, on the same disk.
    fn next_window(before: Disk) -> Disk {
        let left = serde_json::to_string(&before.file.to_keep().expect("something isn't saved")).unwrap();
        let file = File::left(&Docs, "/work", "a.md", serde_json::from_str(&left).unwrap());
        Disk { file, ..before }
    }

    #[test]
    fn what_a_window_left_is_brought_together_with_what_is_on_disk() {
        let mut disk = opened();
        assert_eq!(disk.file.to_keep(), None);
        disk.typed("one\n\nTWO\n\nthree\n");
        disk.text = Some("ONE\n\ntwo\n\nthree\n".into());
        let mut disk = next_window(disk);
        assert!(disk.file.is_saving());
        disk.run();
        let both = "ONE\n\nTWO\n\nthree\n";
        assert_eq!((disk.both(), disk.file.to_keep(), disk.file.is_saving()), ((both, both), None, false));
    }

    #[test]
    fn a_question_that_a_window_left_is_asked_by_the_next_one() {
        let mut disk = opened();
        disk.typed("mine\n");
        disk.others("theirs\n");
        disk.run();
        assert!(matches!(disk.file.stands(), Stands::Torn { .. }) && !disk.file.is_saving());
        for keep in [Keep::Mine, Keep::Theirs] {
            let mut next = next_window(Disk {
                file: File::left(&Docs, "/work", "a.md", disk.file.to_keep().unwrap()),
                text: disk.text.clone(),
                ..Disk::new(None)
            });
            next.run();
            assert_eq!(next.both(), ("mine\n", "theirs\n"));
            assert!(matches!(next.file.stands(), Stands::Torn { .. }));
            next.file.keep(keep);
            next.run();
            let kept = if keep == Keep::Mine { "mine\n" } else { "theirs\n" };
            assert_eq!(next.both(), (kept, kept));
        }
    }

    #[test]
    fn a_write_without_an_answer_is_known_to_the_next_window() {
        let mut disk = opened();
        disk.typed("first\n");
        disk.now += REST;
        disk.ask().expect("it is written");
        // It got there, the user went on, and the window closed.
        disk.text = Some("first\n".into());
        disk.typed("first and second\n");
        let mut disk = next_window(disk);
        disk.run();
        assert_eq!(disk.both(), ("first and second\n", "first and second\n"));
    }

    #[test]
    fn a_deleted_file_is_not_made_again_by_the_next_window_alone() {
        let mut disk = opened();
        disk.typed("mine\n");
        disk.text = None;
        let mut disk = next_window(disk);
        disk.run();
        assert!(matches!(disk.file.stands(), Stands::Unsaved(_)));
        assert_eq!((disk.file.text(), &disk.text), ("mine\n", &None));
        disk.file.save();
        disk.run();
        assert_eq!(disk.both(), ("mine\n", "mine\n"));
    }

    #[test]
    fn only_what_the_user_does_counts_as_typed() {
        let mut disk = opened();
        disk.others("other\n");
        disk.run();
        assert!(!disk.file.typed());
        disk.typed("other\nmine\n");
        assert!(disk.file.typed() && !disk.file.typed());
        disk.file.set_busy(true);
        assert!(disk.file.typed());
        disk.file.set_busy(true);
        assert!(!disk.file.typed(), "a cell that stays open isn't typing");
    }

    #[test]
    fn what_no_view_shows_any_more_is_forgotten() {
        let mut disk = opened();
        for round in 0..100 {
            disk.others(&format!("round {round}\n"));
            disk.run();
            disk.file.seen(disk.file.turn());
        }
        assert!(disk.file.given.is_empty());
    }

    #[test]
    fn a_file_that_was_deleted_is_made_again_only_when_the_user_says_so() {
        let mut disk = opened();
        disk.typed("mine\n");
        // Nobody has heard of it when it is saved.
        disk.text = None;
        disk.rest();
        assert_eq!(disk.file.stands(), &Stands::Unsaved("it was deleted".into()));
        disk.now += 60.0;
        disk.run();
        assert_eq!((disk.file.text(), &disk.text), ("mine\n", &None));
        assert!(disk.file.close(false, disk.now).is_err());
        disk.file.save();
        disk.run();
        assert_eq!((disk.both(), disk.file.is_saved()), (("mine\n", "mine\n"), true));

        disk.typed("more\n");
        disk.text = None;
        disk.rest();
        disk.file.discard();
        disk.run();
        assert!(matches!(disk.file.stands(), Stands::Shut(_)) && disk.text.is_none());
    }

    #[test]
    fn typing_on_does_not_make_a_deleted_file_again() {
        // The deletion is heard of by itself, or only when something is saved.
        for heard in [true, false] {
            let mut disk = opened();
            disk.typed("mine\n");
            disk.text = None;
            if heard {
                disk.others_deleted();
                disk.run();
            } else {
                disk.rest();
            }
            for text in ["mine and\n", "mine and more\n"] {
                disk.typed(text);
                disk.rest();
                assert!(matches!(disk.file.stands(), Stands::Unsaved(_)), "heard: {heard}");
                assert_eq!((disk.file.text(), &disk.text), (text, &None));
            }
            assert!(disk.file.to_keep().is_some());
            disk.file.save();
            disk.run();
            assert_eq!(disk.both(), ("mine and more\n", "mine and more\n"));
            disk.typed("again\n");
            disk.rest();
            assert_eq!(disk.both(), ("again\n", "again\n"));
        }
    }

    #[test]
    fn a_file_that_grows_large_is_spoken_of_once() {
        let mut disk = opened();
        assert_eq!(disk.file.grows(), None);
        disk.typed(&"x".repeat(LARGE[0]));
        let said = disk.file.grows().unwrap();
        assert!(said.starts_with("a.md is 16 MB now."), "{said}");
        disk.rest();
        disk.typed(&"y".repeat(LARGE[0] + 5));
        assert_eq!(disk.file.grows(), None);
        disk.typed(&"z".repeat(LARGE[1]));
        assert!(disk.file.grows().is_some() && disk.file.grows().is_none());
        // One that was large already is no news.
        let mut disk = Disk::new(Some(&"x".repeat(LARGE[0])));
        disk.run();
        disk.typed("small now\n");
        assert_eq!(disk.file.grows(), None);
    }

    #[test]
    fn a_page_that_finishes_late_does_not_bring_a_deleted_file_back() {
        let mut disk = opened();
        disk.file.set_busy(true);
        disk.file.close(true, disk.now).unwrap();
        disk.file.unheard();
        assert!(disk.file.comes_back().is_some());
        disk.others_deleted();
        disk.run();
        disk.file.set_busy(false);
        disk.rest();
        assert_eq!((disk.file.stands(), &disk.text), (&Stands::Unsaved("there is no such file".into()), &None));
        disk.file.save();
        disk.run();
        assert_eq!(disk.both(), (TEXT, TEXT));
    }

    #[test]
    fn a_question_about_a_half_written_file_goes_when_it_is_whole() {
        use crate::whiteboard::Whiteboard;
        let board = |x: i32, words: &str| {
            format!(
                r#"{{"type": "excalidraw", "elements": [{{"id": "a", "type": "rectangle", "x": {x}}}], "files": {{"b": "{words}"}}}}"#
            )
        };
        for same in [true, false] {
            let mut disk = Disk { file: File::open(&Whiteboard, "/work", "a.md"), ..Disk::new(Some(&board(1, "one"))) };
            disk.rest();
            disk.typed(&board(2, "one"));
            let whole = board(1, if same { "one" } else { "two" });
            disk.others(&whole[..40]);
            disk.run();
            assert!(matches!(disk.file.stands(), Stands::Torn { .. }), "{:?}", disk.file.stands());
            // It comes in pieces, and the user goes on.
            disk.typed(&board(3, "one"));
            disk.others(&whole[..60]);
            disk.run();
            disk.others(&whole);
            disk.rest();
            assert_eq!(disk.file.stands(), &Stands::Open, "nobody has to pick any more");
            let (mine, text) = disk.both();
            assert_eq!(mine, text);
            assert!(text.contains("\"x\": 3") && text.contains(if same { "one" } else { "two" }), "{text}");
        }
    }
}
