//! The one way in which the user and an agent change the same file. What the user types is saved after a moment. When an
//! agent changed the file meanwhile, both changes are brought together, and where both changed the same lines the user is
//! asked. Nothing that the user typed is ever dropped without their choice.
//!
//! [`Shared`] is the state of one file and does nothing itself: [`Shared::next`] says what to ask of the harness, and the
//! answers go in again. An editor with a view of its own, such as the one for whiteboards, uses it the same way with the
//! file's text.

use types::Time;

use crate::merge::{Clash, Keep, Merged, merge};

/// What is saved: a text that rested this long.
const REST: Time = 1_000;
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
    /// What the user sees.
    text: String,
    /// The file as both had it last, and its version. `None`: there is no such file.
    base: String,
    version: Option<String>,
    /// What is on its way to the file.
    writing: Option<String>,
    /// The file changed, or may have.
    old: bool,
    reading: bool,
    /// Both changed the same lines: the file as it is, and the choice.
    clash: Option<(String, Option<String>, Clash)>,
    /// Why it wasn't saved. The next key tries again.
    failed: Option<String>,
    typed: Option<Time>,
    told: Option<Time>,
}

impl Shared {
    pub fn new(text: String, version: String) -> Shared {
        Shared {
            base: text.clone(),
            text,
            version: Some(version),
            writing: None,
            old: false,
            reading: false,
            clash: None,
            failed: None,
            typed: None,
            told: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether there is something that isn't in the file yet.
    pub fn unsaved(&self) -> bool {
        self.text != self.base
    }

    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Both changed the same lines, and the user has to choose.
    pub fn clash(&self) -> Option<&Clash> {
        self.clash.as_ref().map(|(_, _, clash)| clash)
    }

    /// Whether agents wait at `now`.
    pub fn typing(&self, now: Time) -> bool {
        self.typed.is_some_and(|typed| self.unsaved() || now < typed + QUIET)
    }

    /// The user changed the text.
    pub fn type_in(&mut self, text: String, now: Time) {
        self.text = text;
        self.typed = Some(now);
        self.failed = None;
    }

    /// The file changed on disk, or an event about it may have been missed.
    pub fn changed(&mut self) {
        self.old = true;
    }

    /// The connection broke: an answer that was on its way may never come.
    pub fn lost(&mut self) {
        (self.writing, self.reading, self.old, self.told) = (None, false, true, None);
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
        if self.unsaved() && self.waits() == Waits::ForRest && now >= self.typed.unwrap_or(now) + REST {
            self.writing = Some(self.text.clone());
            return Some(Next::Write { text: self.text.clone(), from: self.version.clone() });
        }
        None
    }

    /// When [`Self::next`] may have something again without anything happening.
    pub fn wake(&self) -> Option<Time> {
        let typed = self.typed?;
        let save = (self.unsaved() && self.writing.is_none() && !self.reading && self.waits() == Waits::ForRest)
            .then_some(typed + REST);
        let tell = self.told.map(|told| if self.unsaved() { told + AGAIN } else { (told + AGAIN).min(typed + QUIET) });
        save.into_iter().chain(tell).min()
    }

    fn waits(&self) -> Waits {
        if self.clash.is_some() || self.failed.is_some() { Waits::ForUser } else { Waits::ForRest }
    }

    /// The file has what was on its way.
    pub fn written(&mut self, version: String) {
        let Some(text) = self.writing.take() else { return };
        self.base = text;
        self.version = Some(version);
    }

    /// Somebody else had changed the file, so nothing was written.
    pub fn refused(&mut self) {
        self.writing = None;
        self.old = true;
    }

    /// It wasn't written, or nobody knows. Reading the file says which.
    pub fn not_written(&mut self, why: String) {
        self.writing = None;
        self.old = true;
        self.failed = Some(why);
    }

    /// The file as it is now. Returns whether the text that the user sees changed.
    pub fn arrived(&mut self, text: String, version: String) -> bool {
        self.reading = false;
        self.take(text, Some(version))
    }

    /// There is no such file any more, or it can't be read. What the user typed makes it again. Returns whether that is so.
    pub fn gone(&mut self) -> bool {
        self.reading = false;
        if !self.unsaved() {
            return false;
        }
        (self.base, self.version, self.clash) = (String::new(), None, None);
        true
    }

    fn take(&mut self, theirs: String, version: Option<String>) -> bool {
        let merged = merge(&self.base, &self.text, &theirs);
        let before = std::mem::take(&mut self.text);
        (self.text, self.clash) = match merged {
            Merged::Both(text) => {
                (self.base, self.version) = (theirs, version);
                (text, None)
            }
            Merged::Clash(clash) => (before.clone(), Some((theirs, version, clash))),
        };
        if !self.unsaved() {
            self.failed = None;
        }
        self.text != before
    }

    /// The user chose what becomes of the lines that both changed. What they typed since the question stays too.
    pub fn choose(&mut self, keep: Keep, now: Time) {
        let Some((theirs, version, _)) = self.clash.take() else { return };
        let Merged::Clash(clash) = merge(&self.base, &self.text, &theirs) else {
            self.take(theirs, version);
            return;
        };
        self.text = clash.keep(keep);
        (self.base, self.version) = (theirs, version);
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
            let mut until = None;
            while let Some(next) = shared.next(now) {
                match next {
                    Next::Typing { until: time } => until = Some(time),
                    Next::Read => match &self.text {
                        Some(text) => drop(shared.arrived(text.clone(), self.version.to_string())),
                        None => drop(shared.gone()),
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
    fn a_file_that_was_deleted_meanwhile_is_made_again_from_what_the_user_typed() {
        let (mut disk, mut shared) = opened();
        shared.type_in("door\n".into(), 0);
        disk.text = None;
        shared.changed();
        disk.serve(&mut shared, REST);
        assert_eq!(disk.text(), "door\n");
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
