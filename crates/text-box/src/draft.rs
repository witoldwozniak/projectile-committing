use std::collections::HashMap;

use rune::TextEdit;
use types::agents::PermissionMode;
use types::{Attachment, ModelChoice, Prompt, Refusal};

use crate::written::{self, Written};

/// What the person is writing in one conversation. It stays with the conversation while they look at another, and a
/// message that didn't get to the harness comes back here.
pub struct Draft {
    pub session: String,
    /// The folder the session works in, or will.
    pub directory: String,
    pub edit: TextEdit,
    /// What goes out with the text.
    pub files: Vec<Attachment>,
    /// What was picked for the next message.
    pub pick: Picked,
    /// Why the last message wasn't sent.
    pub problem: Option<String>,
    /// Something to know until the person sends a message or looks elsewhere.
    pub notice: Option<String>,
    /// The message in the queue that is being changed, and what was in the text box before that.
    pub(crate) changing: Option<(String, Written)>,
    /// The earlier message that was brought back, as its id and its text. Any change to it makes it a draft.
    pub(crate) recalled: Option<(String, String)>,
    /// Messages on their way to the harness, by id.
    outbox: HashMap<String, Written>,
    /// The unsent messages at the start of the text box, so that the next one lands behind them.
    returned: String,
    /// One of those may have arrived after all.
    maybe_arrived: bool,
}

/// Who answers the next message, and with what. `None` leaves it as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    pub agent: Option<String>,
    pub model: Option<ModelChoice>,
    pub permissions: Option<PermissionMode>,
}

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
            changing: None,
            recalled: None,
            outbox: HashMap::new(),
            returned: String::new(),
            maybe_arrived: false,
        }
    }

    /// The same for the new conversation `session`, because the harness no longer has this one: what is on its way, what
    /// is in the text box, and what was picked.
    pub fn moved_to(&self, session: String) -> Draft {
        let mut moved = Draft::new(session, self.directory.clone());
        // The queue goes with the conversation, so a message of it that is being changed counts too.
        let changed = self.changing.as_ref().map(|_| self.written());
        moved.set(written::join([self.on_the_way()].into_iter().chain(changed).chain([self.before_change()])));
        moved.pick = self.pick.clone();
        moved
    }

    /// Whether a message that didn't get to the harness is back in the text box.
    pub fn unsent(&self) -> bool {
        self.problem.is_some() && self.has_text()
    }

    pub fn has_text(&self) -> bool {
        !self.edit.text.trim().is_empty()
    }

    /// Whether there is something to send.
    pub fn is_empty(&self) -> bool {
        !self.has_text() && self.files.is_empty()
    }

    /// Whether a message is on its way.
    pub fn sending(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// What is in the text box.
    pub fn written(&self) -> Written {
        Written::of(&self.edit, &self.files)
    }

    /// Replaces what is in the text box. The caret goes to its end.
    pub(crate) fn set(&mut self, written: Written) {
        let focused = self.edit.focused;
        self.edit = written.edit();
        self.edit.focused = focused;
        self.files = written.files;
        self.recalled = None;
    }

    /// Empties the text box, and returns what was in it.
    pub(crate) fn take(&mut self) -> Written {
        let written = self.written();
        self.set(Written::default());
        self.returned.clear();
        written
    }

    /// The messages that are on their way.
    fn on_the_way(&self) -> Written {
        let mut going: Vec<(&String, &Written)> = self.outbox.iter().collect();
        // The ids grow.
        going.sort_unstable_by_key(|(id, _)| *id);
        written::join(going.into_iter().map(|(_, written)| written.clone()))
    }

    /// What is in the text box, or was before a message of the queue took its place.
    fn before_change(&self) -> Written {
        self.changing.as_ref().map_or_else(|| self.written(), |(_, before)| before.clone())
    }

    /// Everything the person wrote that isn't in the conversation: what's on its way, then what's in the text box. A
    /// message that is being changed is in the queue.
    fn unarrived(&self) -> Written {
        written::join([self.on_the_way(), self.before_change()])
    }

    /// The text of that.
    pub fn unarrived_text(&self) -> String {
        self.unarrived().text
    }

    /// What other parts of the window need to know of it.
    pub fn summary(&self) -> types::Draft {
        let written = self.unarrived();
        let line = written.text.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned);
        types::Draft {
            session: self.session.clone(),
            directory: self.directory.clone(),
            words: line.or_else(|| written.files.first().map(|file| file.name.clone())),
            unsent: self.unsent(),
        }
    }

    /// Takes what's in the text box to send it as the message `id`. `None` when there's nothing to send.
    pub fn post(&mut self, id: String) -> Option<Prompt> {
        if self.is_empty() {
            return None;
        }
        let written = self.take().trimmed();
        let (shortcut, text) = written.words();
        let prompt = Prompt { id: id.clone(), text, shortcut, files: written.files.clone(), ..Prompt::default() };
        self.problem = None;
        self.notice = None;
        self.outbox.insert(id, written);
        self.maybe_arrived = false;
        self.edit.focused = true;
        Some(prompt)
    }

    /// The harness took message `id`.
    pub fn sent(&mut self, id: &str) {
        self.outbox.remove(id);
    }

    /// The harness refused to take message `id`.
    pub(crate) fn take_back(&mut self, id: &str, why: &Refusal) {
        // It may have come back already.
        if self.outbox.contains_key(id) {
            self.give_back(id, "", why);
        }
    }

    /// Message `id` didn't get to the harness. It goes back into the text box, before anything typed since and behind
    /// those that came back earlier.
    pub fn give_back(&mut self, id: &str, text: &str, why: &Refusal) {
        // One that this window didn't send has only its text.
        let back = self.outbox.remove(id).unwrap_or_else(|| Written::plain(text));
        self.maybe_arrived |= matches!(why, Refusal::Unsure(_));
        let why = why.words();
        self.problem = Some(if self.maybe_arrived {
            let advice = "Look for it in the conversation before you send it again.";
            format!("A message may have arrived, although the server didn't confirm it ({why}). {advice}")
        } else {
            format!("Your message wasn't sent: {why}")
        });
        // It mustn't mix with a message of the queue that is being changed.
        if let Some((_, before)) = &mut self.changing {
            *before = written::join([back, std::mem::take(before)]);
            return;
        }
        let here = self.written();
        let is_there = here.text.strip_prefix(self.returned.as_str());
        if !is_there.is_some_and(|rest| rest.is_empty() || rest.starts_with('\n')) {
            self.returned.clear();
        }
        let (before, since) = here.split_at(self.returned.len());
        let before = written::join([before, back]);
        self.returned = before.text.clone();
        self.set(written::join([before, since]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        Draft::new("ses_root".into(), "/work".into())
    }

    /// Sends `text`, under itself as the id.
    fn say(draft: &mut Draft, text: &str) {
        draft.edit = TextEdit::new(text);
        assert_eq!(draft.post(text.into()).map(|prompt| prompt.text).as_deref(), Some(text));
    }

    fn refused() -> Refusal {
        Refusal::Failed("connection refused".into())
    }

    #[test]
    fn unsent_messages_come_back_in_order_and_before_what_was_typed_since() {
        let mut draft = draft();
        say(&mut draft, "one");
        say(&mut draft, "two");
        draft.edit = TextEdit::new("three");
        assert_eq!(draft.unarrived_text(), "one\n\ntwo\n\nthree");
        draft.give_back("one", "one", &refused());
        assert_eq!(draft.edit.text, "one\n\nthree");
        assert!(draft.sending());
        draft.give_back("two", "two", &refused());
        assert_eq!(draft.edit.text, "one\n\ntwo\n\nthree");
        assert!(!draft.sending() && draft.unsent());
    }

    #[test]
    fn unsent_messages_survive_an_edit_of_what_came_back() {
        let mut draft = draft();
        for typed in ["changed", "one more thing"] {
            say(&mut draft, "one");
            say(&mut draft, "two");
            draft.give_back("one", "one", &refused());
            draft.edit = TextEdit::new(typed);
            draft.give_back("two", "two", &refused());
            assert_eq!(draft.edit.text, format!("two\n\n{typed}"));
        }
    }

    #[test]
    fn a_message_that_may_have_arrived_is_never_called_unsent() {
        let mut draft = draft();
        say(&mut draft, "one");
        say(&mut draft, "two");
        draft.give_back("one", "one", &Refusal::Unsure("no answer".into()));
        draft.give_back("two", "two", &refused());
        assert!(draft.problem.as_ref().is_some_and(|p| p.contains("may have arrived")), "{:?}", draft.problem);

        say(&mut draft, "three");
        assert_eq!(draft.problem, None);
        draft.give_back("three", "three", &refused());
        assert!(draft.problem.as_ref().is_some_and(|p| p.contains("wasn't sent")), "{:?}", draft.problem);
    }

    fn picture() -> Attachment {
        Attachment { name: "lamp.png".into(), mime: "image/png".into(), data: Some("AAAA".into()) }
    }

    #[test]
    fn a_message_that_was_not_sent_comes_back_with_its_chips_and_files() {
        let mut draft = draft();
        draft.edit.insert("See ");
        draft.edit.insert_pill("file:docs/guide.md", "@guide.md");
        draft.files.push(picture());
        let was = draft.written();
        let prompt = draft.post("one".into()).unwrap();
        assert_eq!((&*prompt.text, prompt.files.len()), ("See @docs/guide.md", 1));
        assert!(draft.is_empty());
        draft.edit = TextEdit::new("and since");
        draft.give_back("one", &prompt.text, &refused());
        assert_eq!(draft.edit.text, "See @guide.md\n\nand since");
        assert_eq!((draft.written().chips, draft.files.clone()), (was.chips, was.files));
        assert_eq!(draft.post("two".into()).unwrap().text, "See @docs/guide.md\n\nand since");
    }

    #[test]
    fn files_alone_are_a_message() {
        let mut draft = draft();
        assert_eq!(draft.post("one".into()), None);
        draft.files.push(picture());
        assert_eq!(draft.summary().words.as_deref(), Some("lamp.png"));
        assert_eq!(draft.post("one".into()).unwrap().files, [picture()]);
    }

    #[test]
    fn a_new_conversation_takes_over_all_that_did_not_arrive() {
        let mut draft = draft();
        draft.files.push(picture());
        say(&mut draft, "on its way");
        draft.edit.insert_pill("thread:ses_a", "#first-room");
        draft.pick.agent = Some("plan".into());
        let moved = draft.moved_to("ses_new".into());
        assert_eq!(moved.edit.text, "on its way\n\n#first-room");
        assert_eq!((moved.files.len(), moved.written().chips.len(), moved.pick), (1, 1, draft.pick));
    }

    #[test]
    fn a_change_to_a_message_of_the_queue_is_handed_over_too() {
        let mut draft = draft();
        draft.changing = Some(("msg_queued".into(), Written::plain("half a thought")));
        draft.edit = TextEdit::new("queued, and changed");
        assert_eq!(draft.moved_to("ses_new".into()).edit.text, "queued, and changed\n\nhalf a thought");
    }

    #[test]
    fn a_message_that_comes_back_does_not_mix_with_one_that_is_being_changed() {
        let mut draft = draft();
        say(&mut draft, "one");
        draft.changing = Some(("msg_queued".into(), Written::plain("half a thought")));
        draft.edit = TextEdit::new("queued");
        draft.give_back("one", "one", &refused());
        assert_eq!(draft.edit.text, "queued");
        assert_eq!(draft.changing.as_ref().unwrap().1.text, "one\n\nhalf a thought");
    }
}
