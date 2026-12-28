use std::collections::HashMap;

use rune::TextEdit;
use types::Refusal;

/// What the person is writing in one conversation. It stays with the conversation while they look at another, and a
/// message that didn't get to the harness comes back here.
pub struct Draft {
    pub session: String,
    /// The folder the session works in, or will.
    pub directory: String,
    pub edit: TextEdit,
    /// Why the last message wasn't sent.
    pub problem: Option<String>,
    /// Something to know until the person sends a message or looks elsewhere.
    pub notice: Option<String>,
    /// Messages on their way to the harness, by id.
    outbox: HashMap<String, String>,
    /// The unsent messages at the start of the text box, so that the next one lands behind them.
    returned: String,
    /// One of those may have arrived after all.
    maybe_arrived: bool,
}

impl Draft {
    pub fn new(session: String, directory: String) -> Draft {
        Draft {
            session,
            directory,
            edit: TextEdit::new(""),
            problem: None,
            notice: None,
            outbox: HashMap::new(),
            returned: String::new(),
            maybe_arrived: false,
        }
    }

    /// Whether a message that didn't get to the harness is back in the text box.
    pub fn unsent(&self) -> bool {
        self.problem.is_some() && self.has_text()
    }

    pub fn has_text(&self) -> bool {
        !self.edit.text.trim().is_empty()
    }

    /// Whether a message is on its way.
    pub fn sending(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// Everything the person wrote that isn't in the conversation: what's on its way, then what's in the text box.
    pub fn unarrived_text(&self) -> String {
        let mut going: Vec<(&String, &String)> = self.outbox.iter().collect();
        // The ids grow.
        going.sort_unstable();
        let typed = self.has_text().then_some(&self.edit.text);
        going.into_iter().map(|(_, text)| text).chain(typed).cloned().collect::<Vec<_>>().join("\n\n")
    }

    /// What other parts of the window need to know of it.
    pub fn summary(&self) -> types::Draft {
        let text = self.unarrived_text();
        types::Draft {
            session: self.session.clone(),
            directory: self.directory.clone(),
            words: text.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned),
            unsent: self.unsent(),
        }
    }

    /// Takes what's in the text box to send it as the message `id`. `None` when there's nothing to send.
    pub fn post(&mut self, id: String) -> Option<String> {
        let text = self.edit.text.trim().to_owned();
        if text.is_empty() {
            return None;
        }
        self.problem = None;
        self.notice = None;
        self.outbox.insert(id, text.clone());
        self.returned.clear();
        self.maybe_arrived = false;
        self.edit = TextEdit::new("");
        self.edit.focused = true;
        Some(text)
    }

    /// The harness took message `id`.
    pub fn sent(&mut self, id: &str) {
        self.outbox.remove(id);
    }

    /// Message `id` didn't get to the harness. Its text goes back into the text box, before anything typed since and
    /// behind those that came back earlier.
    pub fn give_back(&mut self, id: &str, text: &str, why: &Refusal) {
        self.outbox.remove(id);
        let mut typed = std::mem::take(&mut self.edit.text);
        match typed.strip_prefix(self.returned.as_str()) {
            Some(rest) if rest.is_empty() || rest.starts_with('\n') => {
                typed = rest.trim_start_matches('\n').to_owned();
            }
            _ => self.returned.clear(),
        }
        self.maybe_arrived |= matches!(why, Refusal::Unsure(_));
        let why = why.words();
        self.problem = Some(if self.maybe_arrived {
            let advice = "Look for it in the conversation before you send it again.";
            format!("A message may have arrived, although the server didn't confirm it ({why}). {advice}")
        } else {
            format!("Your message wasn't sent: {why}")
        });
        if !self.returned.is_empty() {
            self.returned.push_str("\n\n");
        }
        self.returned.push_str(text);
        let focused = self.edit.focused;
        self.edit = TextEdit::new(&if typed.trim().is_empty() {
            self.returned.clone()
        } else {
            format!("{}\n\n{typed}", self.returned)
        });
        self.edit.focused = focused;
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
        assert_eq!(draft.post(text.into()).as_deref(), Some(text));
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
}
