//! The one way in which the user and an agent change the same file. What the user types is saved after a moment. When an
//! agent changed the file meanwhile, both changes are brought together, and where both changed the same lines the user is
//! asked. Nothing that the user typed is ever dropped without their choice.
//!
//! [`Shared`] is the state of one file and does nothing itself: [`Shared::next`] says what to ask of the harness, and the
//! answers go in again. An editor with a view of its own, such as the one for whiteboards, uses it the same way with the
//! file's text.

use serde::{Deserialize, Serialize};
use types::Time;

use crate::merge::{Clash, Keep, Merged, merge};
use crate::texts::Texts;

/// What is saved: a text that rested this long.
const REST: Time = 1_000;
/// A save that failed is tried again after this. There may be room on the disk by then.
const LATER: Time = 15_000;
/// Agents wait this long after the last key.
pub const QUIET: Time = 3 * 60_000;
/// The plugin is told again that the user types. Shorter than [`QUIET`], so that it never runs out between.
pub const AGAIN: Time = 60_000;

/// Something to ask of the harness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Write the file, made from the version `from`.
    Write { text: String, from: Option<String> },
    /// Read it again.
    Read,
    /// Tell the plugin that agents wait until then.
    Typing { until: Time },
}

#[derive(Clone, Debug)]
pub struct Shared {
    /// What the user sees, and the file as both had it last. Its version stands below: without one there is no such file.
    texts: Texts,
    version: Option<String>,
    /// What is on its way to the file.
    writing: Option<String>,
    /// What was on its way when nobody said what became of it, and whether a part of it is there.
    wrote: Option<String>,
    half: bool,
    /// The file changed, or may have.
    old: bool,
    reading: bool,
    /// Both changed the same lines: the file as it is, and the choice.
    clash: Option<(String, Option<String>, Clash)>,
    /// Somebody deleted the file. Only the user says whether it is made again ([`Self::again`]).
    deleted: bool,
    /// The user said so, and it isn't there yet.
    makes: bool,
    /// The last save was refused, because somebody changed the file. Whether that is so shows when it is read.
    refused: bool,
    /// Why it wasn't saved. The next key tries again, and so does time.
    failed: Option<String>,
    again: Option<Time>,
    /// Why it couldn't be read. The next key tries again, and so does whatever says that the file changed.
    unread: Option<String>,
    typed: Option<Time>,
    told: Option<Time>,
    /// Nobody sees the file, so nobody can answer what it waits for.
    unseen: bool,
    /// What other windows left of the same file. Each comes in once all before it is in the file, against its own base:
    /// they can have been made from different versions.
    more: Vec<Unsaved>,
    /// What isn't saved came from one of them.
    another: bool,
}

/// What the user typed and no file has, for the next window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsaved {
    pub text: String,
    /// What it was made from.
    pub base: String,
    pub version: Option<String>,
    /// What was on its way to the file, which may have a part of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrote: Option<String>,
}

impl Shared {
    pub fn new(text: String, version: String) -> Shared {
        Shared {
            texts: Texts::both(text),
            version: Some(version),
            writing: None,
            wrote: None,
            half: false,
            refused: false,
            old: false,
            reading: false,
            clash: None,
            deleted: false,
            makes: false,
            failed: None,
            again: None,
            unread: None,
            typed: None,
            told: None,
            unseen: false,
            more: Vec::new(),
            another: false,
        }
    }

    /// What an earlier window left. The file is read first, and what changed in it meanwhile is brought together with it.
    pub fn left(left: Unsaved, now: Time) -> Shared {
        let Unsaved { text, base, version, wrote } = left;
        let shared = Shared::new(String::new(), String::new());
        Shared { texts: Texts::new(text, base), version, wrote, old: true, typed: Some(now), ..shared }
    }

    /// What another window left of the same file.
    pub fn left_too(&mut self, left: Unsaved) {
        self.more.push(left);
    }

    /// Takes in what another window left, once nothing before it waits. Returns whether the text that the user sees changed.
    pub fn another(&mut self, now: Time) -> bool {
        let rests = !self.unsaved() && !self.old && !self.reading && self.writing.is_none() && self.failed().is_none();
        if !rests || self.more.is_empty() {
            return false;
        }
        let Unsaved { text, base, .. } = self.more.remove(0);
        let before = std::mem::replace(&mut self.texts, Texts::new(text, base));
        (self.typed, self.another) = (Some(now), true);
        let version = self.version.clone();
        self.take(before.base().to_owned(), version);
        self.texts.text() != before.text()
    }

    /// Whether what the user is asked about came from another window of theirs.
    pub fn from_another(&self) -> bool {
        self.another
    }

    /// What isn't in the file yet, by this window and by others.
    pub fn to_keep(&self) -> Vec<Unsaved> {
        let (text, base) = (self.texts.text().to_owned(), self.texts.base().to_owned());
        let version = self.version.clone();
        let wrote = self.on_its_way().cloned();
        let own = self.unsaved().then_some(Unsaved { text, base, version, wrote });
        own.into_iter().chain(self.more.iter().cloned()).collect()
    }

    /// Whether `known` is what [`Self::to_keep`] gives. Copies nothing, because a text can be large.
    pub fn is_kept(&self, known: &[Unsaved]) -> bool {
        let is_own = |one: &Unsaved| {
            let same = one.text == self.texts.text() && one.base == self.texts.base() && one.version == self.version;
            same && one.wrote.as_ref() == self.on_its_way()
        };
        let more = if self.unsaved() {
            known.split_first().and_then(|(own, more)| is_own(own).then_some(more))
        } else {
            Some(known)
        };
        more == Some(&self.more[..])
    }

    /// What the file may have a part of.
    fn on_its_way(&self) -> Option<&String> {
        self.writing.as_ref().or(self.wrote.as_ref())
    }

    /// Whether there is anything of it.
    pub fn keeps(&self) -> bool {
        self.unsaved() || !self.more.is_empty()
    }

    /// Why nothing saves the text before the user does something about it.
    pub fn stuck(&self) -> Option<&str> {
        let clash = self.clash.as_ref().map(|_| "the same lines also changed in the file");
        let deleted = self.deleted.then_some("the file was deleted");
        deleted.or(self.failed()).or(clash).filter(|_| self.unsaved())
    }

    /// Whether the file is open anywhere. Agents don't wait for an answer that nobody can give.
    pub fn seen(&mut self, seen: bool) {
        self.unseen = !seen;
    }

    /// The window closes: what rests is written at once.
    pub fn hurry(&mut self) {
        self.typed = self.typed.map(|_| Time::MIN / 2);
    }

    pub fn text(&self) -> &str {
        self.texts.text()
    }

    /// Whether there is something that isn't in the file yet.
    pub fn unsaved(&self) -> bool {
        self.texts.differ() || self.makes || self.half
    }

    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref().or(self.unread.as_deref())
    }

    /// Both changed the same lines, and the user has to choose.
    pub fn clash(&self) -> Option<&Clash> {
        self.clash.as_ref().map(|(_, _, clash)| clash)
    }

    /// Whether agents wait at `now`.
    pub fn typing(&self, now: Time) -> bool {
        self.typed.is_some_and(|typed| self.holds() || now < typed + QUIET)
    }

    /// Whether agents wait however long it takes: the text isn't saved, and it will be or somebody sees that it isn't.
    fn holds(&self) -> bool {
        self.unsaved() && !(self.unseen && self.stuck().is_some())
    }

    /// The user changed the text.
    pub fn type_in(&mut self, text: String, now: Time) {
        self.texts.set_text(text);
        self.typed = Some(now);
        (self.failed, self.unread) = (None, None);
    }

    /// The file changed on disk, or an event about it may have been missed.
    pub fn changed(&mut self) {
        self.old = true;
    }

    /// There is a connection again. An answer that was on its way may never come, and what failed may work now.
    pub fn lost(&mut self) {
        self.wrote = self.writing.take().or(self.wrote.take());
        (self.writing, self.reading, self.old, self.told) = (None, false, true, None);
        (self.failed, self.unread) = (None, None);
    }

    /// What to do now. Call it until it says nothing more.
    pub fn next(&mut self, now: Time) -> Option<Next> {
        if self.typing(now) && self.told.is_none_or(|told| now >= told + AGAIN) {
            self.told = Some(now);
            return Some(Next::Typing { until: now + QUIET });
        }
        if !self.typing(now) && self.told.take().is_some() {
            return Some(Next::Typing { until: 0 });
        }
        if self.writing.is_some() || self.reading {
            return None;
        }
        if self.old {
            (self.old, self.reading) = (false, true);
            return Some(Next::Read);
        }
        if self.waits_for_room() && now >= *self.again.get_or_insert(now + LATER) {
            self.again = None;
            self.writing = Some(self.texts.text().to_owned());
            return Some(Next::Write { text: self.texts.text().to_owned(), from: self.version.clone() });
        }
        if self.unsaved() && self.waits() == Waits::ForRest && now >= self.typed.unwrap_or(now) + REST {
            self.writing = Some(self.texts.text().to_owned());
            return Some(Next::Write { text: self.texts.text().to_owned(), from: self.version.clone() });
        }
        None
    }

    /// Whether nothing but the failed save is in the way, which is tried again by itself.
    fn waits_for_room(&self) -> bool {
        let asks = self.clash.is_some() || self.deleted || self.unread.is_some();
        self.failed.is_some() && self.unsaved() && !asks && self.version.is_some()
    }

    /// When [`Self::next`] may have something again without anything happening.
    pub fn wake(&self) -> Option<Time> {
        let typed = self.typed?;
        let save = (self.unsaved() && self.writing.is_none() && !self.reading && self.waits() == Waits::ForRest)
            .then_some(typed + REST);
        let tell = self.told.map(|told| if self.holds() { told + AGAIN } else { (told + AGAIN).min(typed + QUIET) });
        let again = self.again.filter(|_| self.waits_for_room() && self.writing.is_none());
        save.into_iter().chain(tell).chain(again).min()
    }

    fn waits(&self) -> Waits {
        if self.clash.is_some() || self.deleted || self.failed().is_some() { Waits::ForUser } else { Waits::ForRest }
    }

    /// The file has what was on its way.
    pub fn written(&mut self, version: String) {
        let Some(text) = self.writing.take() else { return };
        (self.makes, self.half) = (false, false);
        (self.wrote, self.failed) = (None, None);
        self.texts.set_base(text);
        self.version = Some(version);
        self.another &= self.unsaved();
    }

    /// Somebody else had changed the file, so nothing was written.
    pub fn refused(&mut self) {
        self.writing = None;
        (self.old, self.refused) = (true, true);
    }

    /// It wasn't written, or nobody knows. Reading the file says which.
    pub fn not_written(&mut self, why: String) {
        self.wrote = self.writing.take().or(self.wrote.take());
        self.old = true;
        (self.failed, self.again) = (Some(why), None);
    }

    /// Takes a file with `there` in it for what is left of a save from here, when it is that, and returns whether it is.
    /// Nobody else changed anything then, so all of it is written over that. Such a file needn't be text: it can end in the
    /// middle of a letter.
    pub fn broke_off(&mut self, there: &[u8], version: &str) -> bool {
        let Some(wrote) = &self.wrote else { return false };
        let before = self.texts.base().as_bytes();
        // The half of an earlier save, when a later one didn't arrive at all.
        let is_known = self.version.as_deref() == Some(version) && there != before;
        if !is_known && !types::is_half_written(there, wrote.as_bytes(), before) {
            return false;
        }
        (self.reading, self.unread, self.half) = (false, None, true);
        self.version = Some(version.to_owned());
        true
    }

    /// The file as it is now. Returns whether the text that the user sees changed.
    pub fn arrived(&mut self, text: String, version: String) -> bool {
        (self.reading, self.unread) = (false, None);
        // Saving it at once again would be refused again, and so on.
        if std::mem::take(&mut self.refused)
            && self.version.as_ref() == Some(&version)
            && text == self.texts.base()
            && self.unsaved()
        {
            (self.failed, self.again) = (Some(types::REFUSED_UNCHANGED.to_owned()), None);
        }
        self.take(text, Some(version))
    }

    /// It couldn't be read, so nobody knows what is in it. What the user typed stays, and the next key tries again.
    pub fn unread(&mut self, why: String) {
        self.reading = false;
        self.unread = Some(why);
    }

    /// There is no such file any more. What was in it and what the user typed stay, and they say what becomes of it.
    pub fn gone(&mut self) {
        (self.reading, self.writing) = (false, None);
        (self.wrote, self.half) = (None, false);
        (self.clash, self.unread, self.failed) = (None, None, None);
        // Without a version it wasn't there before either, and the user is making it.
        self.deleted = self.version.is_some();
    }

    /// Whether the user has to say what becomes of a deleted file.
    pub fn deleted(&self) -> bool {
        self.deleted
    }

    /// The user wants the deleted file back, with what they see.
    pub fn again(&mut self, now: Time) {
        (self.deleted, self.makes) = (false, true);
        self.texts.set_base(String::new());
        self.version = None;
        self.typed = Some(now - REST);
    }

    fn take(&mut self, theirs: String, version: Option<String>) -> bool {
        (self.deleted, self.makes) = (false, false);
        (self.wrote, self.half) = (None, false);
        let changed = match merge(self.texts.base(), self.texts.text(), &theirs) {
            Merged::Both(text) => {
                let changed = text != self.texts.text();
                (self.texts, self.version, self.clash) = (Texts::new(text, theirs), version, None);
                changed
            }
            Merged::Clash(clash) => {
                self.clash = Some((theirs, version, clash));
                false
            }
        };
        if !self.unsaved() {
            (self.failed, self.another) = (None, false);
        }
        changed
    }

    /// The user chose what becomes of the lines that both changed. What they typed since the question stays too.
    pub fn choose(&mut self, keep: Keep, now: Time) {
        let Some((theirs, version, _)) = self.clash.take() else { return };
        let Merged::Clash(clash) = merge(self.texts.base(), self.texts.text(), &theirs) else {
            self.take(theirs, version);
            return;
        };
        (self.texts, self.version) = (Texts::new(clash.keep(keep), theirs), version);
        self.typed = Some(now);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Waits {
    ForRest,
    ForUser,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file on disk with its versions, as the harness has it.
    struct Disk {
        text: Option<String>,
        version: u32,
    }

    impl Disk {
        fn change(&mut self, text: &str) {
            (self.text, self.version) = (Some(text.to_owned()), self.version + 1);
        }

        /// Does what the window asks for, until it asks for nothing more. Returns until when agents were told to wait.
        fn serve(&mut self, shared: &mut Shared, now: Time) -> Option<Time> {
            let (mut until, mut steps) = (None, 0);
            while let Some(next) = shared.next(now) {
                steps += 1;
                assert!(steps < 20, "it never comes to rest: {next:?}");
                match next {
                    Next::Typing { until: time } => until = Some(time),
                    Next::Read => match &self.text {
                        Some(text) => drop(shared.arrived(text.clone(), self.version.to_string())),
                        None => shared.gone(),
                    },
                    Next::Write { text, from } => {
                        if from == self.text.as_ref().map(|_| self.version.to_string()) {
                            self.change(&text);
                            shared.written(self.version.to_string());
                        } else {
                            shared.refused();
                        }
                    }
                }
            }
            until
        }

        fn text(&self) -> &str {
            self.text.as_deref().expect("there is a file")
        }
    }

    const TEXT: &str = "door\nlamp\nwindow\n";

    fn opened() -> (Disk, Shared) {
        (Disk { text: Some(TEXT.into()), version: 1 }, Shared::new(TEXT.into(), "1".into()))
    }

    #[test]
    fn what_the_user_types_is_saved_after_a_moment() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\nbig lamp\nwindow\n".into(), 0);
        disk.serve(&mut shared, REST - 1);
        assert_eq!(disk.text(), TEXT);
        assert_eq!(shared.wake(), Some(REST));
        disk.serve(&mut shared, REST);
        assert_eq!(disk.text(), "door\nbig lamp\nwindow\n");
        assert!(!shared.unsaved());
    }

    /// With a file of 100,000 lines open anywhere, each letter in any message took 145 ms, and a window that nobody touched
    /// used 40 percent of a processor core.
    #[test]
    fn a_file_that_nobody_changes_is_never_compared_again() {
        use crate::texts::COMPARED;
        let (mut disk, mut shared) = opened();
        let look = |shared: &mut Shared, now| {
            COMPARED.set(0);
            for _ in 0..100 {
                assert_eq!(shared.next(now), None);
                shared.seen(true);
                _ = (shared.wake(), shared.keeps(), shared.stuck().is_some(), shared.typing(now), shared.another(now));
            }
            COMPARED.get()
        };
        assert_eq!(look(&mut shared, 0), 0);
        COMPARED.set(0);
        shared.type_in("door\nbig lamp\nwindow\n".into(), 0);
        assert_eq!((COMPARED.get(), shared.unsaved()), (1, true));
        disk.serve(&mut shared, 0);
        assert_eq!(look(&mut shared, 0), 0, "also while it waits to be saved");
        disk.serve(&mut shared, REST);
        assert!(!shared.unsaved());
        disk.serve(&mut shared, 2 * QUIET);
        assert_eq!(look(&mut shared, 2 * QUIET), 0);
    }

    #[test]
    fn a_change_by_an_agent_at_the_same_moment_is_kept_too() {
        let (mut disk, mut shared) = opened();
        shared.type_in("red door\nlamp\nwindow\n".into(), 0);
        disk.change("door\nlamp\nwindow\nharbor\n");
        disk.serve(&mut shared, REST);
        assert_eq!(disk.text(), "red door\nlamp\nwindow\nharbor\n");
        assert_eq!(shared.text(), disk.text());
    }

    #[test]
    fn a_file_that_could_not_be_read_is_not_taken_for_a_deleted_one() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\nbig lamp\nwindow\n".into(), 0);
        shared.changed();
        assert!(matches!(shared.next(0), Some(Next::Typing { .. })));
        assert_eq!(shared.next(0), Some(Next::Read));
        shared.unread("no connection".into());
        assert_eq!((shared.next(REST), shared.stuck()), (None, Some("no connection")));
        // It can be read again, and another line changed meanwhile.
        disk.change("door\nlamp\nwindow\nharbor\n");
        shared.changed();
        disk.serve(&mut shared, REST);
        assert_eq!(disk.text(), "door\nbig lamp\nwindow\nharbor\n");
        // Or somebody changed the same line: nothing is there twice afterwards.
        shared.type_in("door\nmy lamp\nwindow\nharbor\n".into(), REST);
        shared.unread("no connection".into());
        disk.change("door\ntheir lamp\nwindow\nharbor\n");
        shared.changed();
        disk.serve(&mut shared, REST);
        shared.choose(Keep::Both, REST);
        assert_eq!(shared.text(), "door\nmy lamp\ntheir lamp\nwindow\nharbor\n");
    }

    #[test]
    fn a_save_that_failed_is_tried_again_after_a_reconnect() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\nbig lamp\nwindow\n".into(), 0);
        while shared.next(REST).is_some() {}
        shared.not_written("no connection".into());
        assert_eq!(shared.next(REST), Some(Next::Read));
        shared.unread("no connection".into());
        assert_eq!((shared.next(2 * REST), shared.stuck()), (None, Some("no connection")));
        shared.lost();
        disk.serve(&mut shared, 5 * 60_000);
        assert_eq!((disk.text(), shared.stuck()), ("door\nbig lamp\nwindow\n", None));
    }

    #[test]
    fn agents_wait_for_an_answer_only_while_somebody_can_give_it() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\nbig lamp\nwindow\n".into(), 0);
        disk.change("door\nsmall lamp\nwindow\n");
        disk.serve(&mut shared, REST);
        assert!(shared.clash().is_some());
        let mut now = REST;
        while now < 4 * QUIET {
            now = shared.wake().expect("agents are told again");
            assert_eq!(disk.serve(&mut shared, now), Some(now + QUIET));
        }
        shared.seen(false);
        now += QUIET;
        assert_eq!(disk.serve(&mut shared, now), Some(0), "the file is free");
        assert_eq!((shared.wake(), shared.clash().is_some()), (None, true), "and the text is still there");
    }

    /// Lets a window take in what others left of a file, in this order, until nothing moves any more.
    fn takes_in(disk: &mut Disk, left: &[(&str, &str)]) -> Shared {
        let left = left.iter().map(|(base, text)| Unsaved {
            text: (*text).to_owned(),
            base: (*base).to_owned(),
            version: Some("0".to_owned()),
            wrote: None,
        });
        let mut left = left.collect::<Vec<_>>().into_iter();
        let mut next = Shared::left(left.next().unwrap(), 0);
        left.for_each(|left| next.left_too(left));
        settles(disk, &mut next, 0);
        next
    }

    fn settles(disk: &mut Disk, shared: &mut Shared, from: Time) {
        for at in 1..10 {
            disk.serve(shared, from + at * 2_000);
            shared.another(from + at * 2_000);
        }
    }

    #[test]
    fn what_two_windows_left_overwrites_nothing_that_came_between() {
        // One was made before an agent changed the lamp, and the other after that.
        let old = (TEXT, "door\nmy lamp\nwindow\n");
        let new = ("door\nagent's lamp\nwindow\n", "door\nagent's lamp\nmy window\n");
        for left in [[old, new], [new, old]] {
            let mut disk = Disk { text: Some("door\nagent's lamp\nwindow\n".into()), version: 2 };
            let mut next = takes_in(&mut disk, &left);
            assert!(next.clash().is_some(), "{left:?}: the lamp is asked about, and the file has {:?}", disk.text());
            assert!(disk.text().contains("agent's lamp") && !disk.text().contains("my lamp"), "{:?}", disk.text());
            // What waits goes to a window after this one, too.
            assert!(next.to_keep().iter().any(|kept| kept.text.contains("my lamp")));
            next.choose(Keep::Theirs, 30_000);
            settles(&mut disk, &mut next, 30_000);
            assert_eq!(disk.text(), "door\nagent's lamp\nmy window\n");
            assert!(!next.keeps());
        }
    }

    #[test]
    fn the_user_decides_when_two_windows_left_the_same_lines_changed() {
        let (one, two) = ((TEXT, "door\nsmall lamp\nwindow\n"), (TEXT, "door\nbig lamp\nwindow\n"));
        let (mut disk, _) = opened();
        let mut next = takes_in(&mut disk, &[one, two, (TEXT, "door\nlamp\nwindow\nharbor\n")]);
        assert!(next.clash().is_some() && next.from_another() && next.text().contains("big lamp"));
        assert_eq!((disk.text(), next.to_keep().len()), ("door\nsmall lamp\nwindow\n", 2));
        next.choose(Keep::Mine, 30_000);
        settles(&mut disk, &mut next, 30_000);
        assert_eq!(
            (disk.text(), next.keeps(), next.from_another()),
            ("door\nbig lamp\nwindow\nharbor\n", false, false)
        );
    }

    #[test]
    fn what_an_earlier_window_left_is_brought_together_with_the_file() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\nbig lamp\nwindow\n".into(), 0);
        let left = shared.to_keep().pop().expect("it isn't saved");
        disk.change("door\nlamp\nwindow\nharbor\n");
        let mut next = Shared::left(left, 9_000);
        disk.serve(&mut next, 9_000 + REST);
        assert_eq!((disk.text(), next.to_keep()), ("door\nbig lamp\nwindow\nharbor\n", Vec::new()));
    }

    #[test]
    fn changes_to_the_same_line_ask_and_nothing_is_written_until_then() {
        for (keep, wanted) in
            [(Keep::Mine, "big lamp\n"), (Keep::Theirs, "small lamp\n"), (Keep::Both, "big lamp\nsmall lamp\n")]
        {
            let (mut disk, mut shared) = opened();
            shared.type_in("door\nbig lamp\nwindow\n".into(), 0);
            disk.change("door\nsmall lamp\nwindow\n");
            shared.changed();
            disk.serve(&mut shared, 10 * REST);
            assert_eq!(shared.clash().unwrap().places(), 1);
            assert_eq!(disk.text(), "door\nsmall lamp\nwindow\n");
            // They go on typing elsewhere before they choose.
            shared.type_in("door\nbig lamp\nwindow\nsea\n".into(), 11 * REST);
            disk.serve(&mut shared, 20 * REST);
            shared.choose(keep, 20 * REST);
            disk.serve(&mut shared, 21 * REST);
            assert_eq!(disk.text(), format!("door\n{wanted}window\nsea\n"));
            assert!(shared.clash().is_none());
        }
    }

    #[test]
    fn a_deleted_file_is_made_again_only_when_the_user_says_so() {
        // The watch says it first, or the harness when the text is to be written.
        for watched in [true, false] {
            let (mut disk, mut shared) = opened();
            shared.type_in("door\n".into(), 0);
            disk.text = None;
            if watched {
                shared.changed();
                disk.serve(&mut shared, REST);
            } else {
                while !matches!(shared.next(REST), Some(Next::Write { .. })) {}
                shared.gone();
            }
            // Neither time, nor typing on, nor a new connection is a yes.
            shared.type_in("door\nlamp\n".into(), 2 * REST);
            disk.serve(&mut shared, 10 * REST);
            shared.lost();
            disk.serve(&mut shared, 20 * REST);
            assert_eq!((&disk.text, shared.deleted(), shared.text()), (&None, true, "door\nlamp\n"));
            // Nor is the next window.
            let mut next = Shared::left(shared.to_keep().pop().unwrap(), 20 * REST);
            disk.serve(&mut next, 30 * REST);
            assert!(disk.text.is_none() && next.deleted());
            next.again(30 * REST);
            disk.serve(&mut next, 30 * REST);
            assert_eq!((disk.text(), next.keeps(), next.deleted()), ("door\nlamp\n", false, false));
        }
    }

    /// Nothing was typed in it. Whoever is there goes on, and nothing is lost or made without them.
    #[test]
    fn a_file_that_goes_away_leaves_what_was_in_it() {
        let (mut disk, mut shared) = opened();
        disk.text = None;
        shared.changed();
        disk.serve(&mut shared, REST);
        assert_eq!((shared.deleted(), shared.text(), shared.keeps(), shared.stuck()), (true, TEXT, false, None));
        shared.type_in("door\n".into(), REST);
        disk.serve(&mut shared, 9 * REST);
        assert!(disk.text.is_none() && shared.stuck().is_some());
        shared.again(9 * REST);
        disk.serve(&mut shared, 9 * REST);
        assert_eq!((disk.text(), shared.deleted()), ("door\n", false));
    }

    #[test]
    fn an_empty_file_can_be_made_again_and_one_that_comes_back_is_brought_together() {
        let (mut disk, mut shared) = opened();
        shared.type_in(String::new(), 0);
        disk.text = None;
        shared.changed();
        disk.serve(&mut shared, REST);
        shared.again(REST);
        disk.serve(&mut shared, REST);
        assert_eq!((disk.text(), shared.keeps()), ("", false));

        let (mut disk, mut shared) = opened();
        shared.type_in("big door\nlamp\nwindow\n".into(), 0);
        disk.text = None;
        shared.changed();
        disk.serve(&mut shared, REST);
        disk.change("door\nlamp\nwindow\nharbor\n");
        shared.changed();
        disk.serve(&mut shared, 9 * REST);
        assert_eq!((disk.text(), shared.deleted()), ("big door\nlamp\nwindow\nharbor\n", false));
    }

    #[test]
    fn what_failed_is_said_and_tried_again_with_the_next_key() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\n".into(), 0);
        while !matches!(shared.next(REST), Some(Next::Write { .. })) {}
        shared.not_written("The disk is full.".into());
        disk.serve(&mut shared, 2 * REST);
        assert_eq!((shared.failed(), disk.text()), (Some("The disk is full."), TEXT));
        shared.type_in("door".into(), 3 * REST);
        disk.serve(&mut shared, 4 * REST);
        assert_eq!((shared.failed(), disk.text()), (None, "door"));
    }

    #[test]
    fn a_save_that_is_refused_for_nothing_rests_and_is_said() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\n".into(), 0);
        while !matches!(shared.next(REST), Some(Next::Write { .. })) {}
        shared.refused();
        disk.serve(&mut shared, REST);
        assert_eq!((disk.text(), shared.failed()), (TEXT, Some(types::REFUSED_UNCHANGED)));
        disk.serve(&mut shared, REST + LATER);
        assert_eq!((disk.text(), shared.failed()), ("door\n", None));
    }

    #[test]
    fn what_failed_is_tried_again_by_itself() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\n".into(), 0);
        while !matches!(shared.next(REST), Some(Next::Write { .. })) {}
        shared.not_written("The disk is full.".into());
        disk.serve(&mut shared, REST);
        assert_eq!((shared.failed(), shared.wake()), (Some("The disk is full."), Some(REST + LATER)));
        disk.serve(&mut shared, REST + LATER);
        assert_eq!((disk.text(), shared.failed(), shared.unsaved()), ("door\n", None, false));
    }

    /// As in the editors: a save arrives up to any byte, and the end that is missing is nobody's change.
    #[test]
    fn a_save_that_breaks_off_is_never_taken_for_a_change() {
        let (before, wrote) = (TEXT, "żółw\ndoor\nlamp\nwindow\n");
        for end in 0..wrote.len() {
            for window in ["same", "new"] {
                for goes_on in [false, true] {
                    let (mut disk, mut shared) = opened();
                    shared.type_in(wrote.into(), 0);
                    while !matches!(shared.next(REST), Some(Next::Write { .. })) {}
                    let half = &wrote.as_bytes()[..end];
                    if window == "new" {
                        shared = Shared::left(shared.to_keep().pop().unwrap(), REST);
                    } else {
                        shared.not_written("The disk is full.".into());
                    }
                    let wanted = if goes_on { format!("{wrote}harbor\n") } else { wrote.to_owned() };
                    if goes_on {
                        shared.type_in(wanted.clone(), REST);
                    }
                    while !matches!(shared.next(REST), Some(Next::Read)) {}
                    assert_eq!(shared.broke_off(half, "half"), half != before.as_bytes());
                    disk = Disk { text: disk.text, version: 7 };
                    shared.version = Some("7".into());
                    for step in 1..4 {
                        disk.serve(&mut shared, REST + step * LATER);
                    }
                    assert!(shared.clash().is_none());
                    assert_eq!((shared.text(), disk.text()), (&*wanted, &*wanted), "{end} {window}");
                    assert!(!shared.unsaved());
                }
            }
        }
    }

    #[test]
    fn agents_wait_until_it_is_saved_and_nothing_was_typed_for_a_few_minutes() {
        let (mut disk, mut shared) = opened();
        assert_eq!(disk.serve(&mut shared, 0), None);
        shared.type_in("door\n".into(), 0);
        assert_eq!(disk.serve(&mut shared, 0), Some(QUIET));
        // Told again before it runs out, for as long as it goes on.
        let (mut until, mut now) = (QUIET, 0);
        while let Some(wake) = shared.wake() {
            now = wake;
            if let Some(told) = disk.serve(&mut shared, now) {
                assert!(now < until, "the agents were free between");
                until = told;
            }
        }
        assert_eq!((now, until), (QUIET, 0));
        assert!(!shared.typing(now));

        // Something unsaved keeps them waiting.
        shared.type_in("lamp\n".into(), now);
        disk.change("window\n");
        shared.changed();
        disk.serve(&mut shared, now + 10 * QUIET);
        assert!(shared.clash().is_some() && shared.typing(now + 100 * QUIET));
    }

    /// Both change lines of their own in any order. In the end both have everything.
    #[test]
    fn whatever_the_order_no_change_is_lost() {
        for order in 0..256_u32 {
            let (mut disk, mut shared) = opened();
            let mut now = 0;
            for step in 0..8 {
                now += 700;
                if order >> step & 1 == 0 {
                    shared.type_in(format!("mine {step}\n{}", shared.text()), now);
                } else {
                    let text = format!("{}theirs {step}\n", disk.text());
                    disk.change(&text);
                    if step % 3 > 0 {
                        shared.changed();
                    }
                }
                disk.serve(&mut shared, now);
            }
            shared.changed();
            disk.serve(&mut shared, now + REST);
            assert_eq!(shared.text(), disk.text());
            for step in 0..8 {
                let line = format!("{} {step}\n", if order >> step & 1 == 0 { "mine" } else { "theirs" });
                assert_eq!(disk.text().matches(&line).count(), 1, "{line} in {}", disk.text());
            }
        }
    }
}
