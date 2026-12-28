//! One conversation, the coordinator's or a thread's: what was said, what the person is typing, and the messages on
//! their way to the server. A conversation that isn't on screen stays current and keeps its unsent text.

use std::collections::{HashMap, HashSet};

use opencode_kit::client::{self, Incoming, Prompt};
use opencode_kit::model::{Message, ModelRef, Transcript, UNSEEN};
use opencode_kit::plain_error::plain_error;
use opencode_kit::wire_error::WireError;
use rune::TextEdit;
use serde_json::Value;

use crate::runs::Runs;

pub struct Chat {
    pub id: String,
    pub directory: String,
    pub edit: TextEdit,
    pub talk: Transcript,
    /// The messages arrived. Until then `talk` may be missing some.
    pub loaded: bool,
    /// Why the messages didn't load.
    pub load_problem: Option<String>,
    /// Why the last message wasn't sent.
    pub problem: Option<String>,
    /// Something to know about it until the person sends a message or looks elsewhere.
    pub notice: Option<String>,
    /// A message was sent at this moment of [`Runs`], so a run is expected to start after it.
    expected: Option<u64>,
    /// Messages on their way to the server, by id, to give back when one doesn't get there.
    outbox: HashMap<String, String>,
    /// The unsent messages at the start of the text box, so that the next one lands behind them.
    returned: String,
    /// One of those may have arrived after all.
    maybe_arrived: bool,
    /// Replies whose text may have a hole, because the connection dropped while they were being written.
    gapped: HashSet<String>,
}

pub fn plain(error: &WireError) -> String {
    plain_error(&error.to_string())
}

impl Chat {
    /// `exists` says whether the server has the conversation. If so, its messages are still to be read.
    pub fn new(id: String, directory: String, exists: bool) -> Chat {
        Chat {
            talk: Transcript::new(id.clone(), Vec::new()),
            id,
            directory,
            edit: TextEdit::new(""),
            loaded: !exists,
            load_problem: None,
            problem: None,
            notice: None,
            expected: None,
            outbox: HashMap::new(),
            returned: String::new(),
            maybe_arrived: false,
            gapped: HashSet::new(),
        }
    }

    /// Whether a message that didn't get to the server is back in the text box.
    pub fn unsent(&self) -> bool {
        self.problem.is_some() && self.has_text()
    }

    pub fn has_text(&self) -> bool {
        !self.edit.text.trim().is_empty()
    }

    /// Everything the person wrote that isn't in the conversation: what's on its way, then what's in the text box.
    pub fn unarrived_text(&self) -> String {
        let mut going: Vec<(&String, &String)> = self.outbox.iter().collect();
        // The ids grow.
        going.sort_unstable();
        let typed = self.has_text().then_some(&self.edit.text);
        going.into_iter().map(|(_, text)| text).chain(typed).cloned().collect::<Vec<_>>().join("\n\n")
    }

    /// The first words that were said or are about to be.
    pub fn first_words(&self) -> Option<String> {
        let said = self.talk.messages.iter().find_map(|message| match message {
            Message::User { text, .. } => Some(text.to_string()),
            _ => None,
        });
        let words = said.as_deref().unwrap_or(&self.edit.text);
        words.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned)
    }

    /// Whether the server works on it. The transcript alone can't say: between two steps of a run, and after a run that
    /// failed before its first step, it looks the same either way.
    pub fn busy(&self, runs: &Runs) -> bool {
        runs.on(&self.id) || self.awaits(runs)
    }

    /// Whether a run is expected and nothing was heard of it.
    fn awaits(&self, runs: &Runs) -> bool {
        self.expected.is_some_and(|since| !runs.changed_since(&self.id, since))
    }

    /// Whether the server took every message and still has to say whether a run starts. A message that was stopped in
    /// time starts none, and the server doesn't say so.
    pub fn wonders(&self, runs: &Runs) -> bool {
        self.awaits(runs) && self.outbox.is_empty()
    }

    /// The server listed what runs, asked for at the moment `asked`.
    pub fn runs_listed(&mut self, asked: u64) {
        if self.outbox.is_empty() && self.expected.is_some_and(|since| since <= asked) {
            self.expected = None;
        }
    }

    /// The connection dropped or is back: what's being written now may miss a piece.
    pub fn gap(&mut self) {
        self.gapped.extend(self.talk.open_steps());
    }

    /// The server's events come in from now on. `exists` says whether it has the conversation, which is then read again.
    pub fn listen(&mut self, exists: bool) {
        // A reply that's being written now started before anything of it could be heard.
        self.gapped = if exists { self.talk.open_steps() } else { HashSet::new() };
    }

    pub fn messages(&mut self, messages: Vec<Message>) {
        self.talk.merge_caught(messages, &mut self.gapped);
        self.loaded = true;
        self.load_problem = None;
    }

    /// Takes in a part of a reply that's being written. Returns whether the messages have to be read again.
    pub fn stream(&mut self, message: Incoming, now: i64) -> bool {
        match message {
            Incoming::Delta(d) if self.has_hole(&d.assistant_message_id) => {}
            Incoming::Delta(d) => {
                let text = d.event_type() == "session.text.delta";
                let part = d.ordinal.map(|o| o as usize);
                self.talk.apply_delta_direct(&d.session_id, &d.assistant_message_id, text, part, &d.delta, now);
            }
            Incoming::StepStreamed(s) => {
                self.talk.apply_step_streamed_direct(&s.session_id, &s.assistant_message_id, now);
            }
            Incoming::PartLifecycle(p) => {
                let (text, ended) = (p.event_type().starts_with("session.text."), p.event_type().ends_with(".ended"));
                let part = p.ordinal.map(|o| o as usize);
                let (session, reply) = (&p.session_id, &p.assistant_message_id);
                self.talk.apply_part_lifecycle_direct(
                    session,
                    reply,
                    text,
                    ended,
                    part,
                    p.text.as_deref(),
                    p.text_phase,
                    now,
                );
            }
            Incoming::ToolProgress { session_id, assistant_message_id, id, raw_metadata, mut prepared, .. } => {
                let raw = raw_metadata.as_deref();
                self.talk.apply_tool_progress_prepared(&session_id, &assistant_message_id, &id, raw, &mut prepared);
            }
            Incoming::ToolEvent(e) => {
                let applied = e.payload.as_ref().and_then(|payload| {
                    self.talk.apply_tool_event_prepared(&e.session_id, &e.assistant_message_id, &e.id, payload, now)
                });
                return applied.is_none();
            }
            _ => unreachable!("not a part of a reply"),
        }
        false
    }

    /// Takes in an event about this conversation. Returns whether the messages have to be read again.
    pub fn event(&mut self, ty: &str, data: &Value, now: i64) -> bool {
        self.talk.apply_caught_from(ty, data, now, &mut self.gapped).1
    }

    /// Whether a piece of text for `reply` can't be added, because pieces before it may be missing. The whole text
    /// arrives when that part of the reply ends.
    fn has_hole(&mut self, reply: &str) -> bool {
        if self.gapped.contains(UNSEEN) && !self.talk.contains_id(reply) {
            self.gapped.insert(reply.to_owned());
        }
        self.gapped.contains(reply)
    }

    /// Takes what's in the text box to send it. `None` when there's nothing to send. Also says whether it waits behind
    /// other messages.
    pub fn post(&mut self, agent: Option<String>, model: Option<ModelRef>, runs: &mut Runs) -> Option<(Prompt, bool)> {
        let text = self.edit.text.trim().to_owned();
        if text.is_empty() {
            return None;
        }
        self.problem = None;
        self.notice = None;
        let id = client::message_id();
        let prompt = Prompt { id: Some(id.clone()), text: text.clone(), agent, model, ..Prompt::default() };
        let waits = !self.outbox.is_empty();
        self.outbox.insert(id.clone(), text.clone());
        self.returned.clear();
        self.maybe_arrived = false;
        self.expected = Some(runs.mark());
        self.talk.merge(vec![Message::User { id, text: text.into() }]);
        self.edit = TextEdit::new("");
        self.edit.focused = true;
        Some((prompt, waits))
    }

    /// The server took message `id`.
    pub fn sent(&mut self, id: &str, runs: &mut Runs) {
        if self.outbox.remove(id).is_some() && self.awaits(runs) {
            // A list of what runs that was asked for before this can't know of it.
            self.expected = Some(runs.mark());
        }
    }

    /// A message that didn't get to the server goes back into the text box, before anything typed since and behind
    /// those that came back earlier.
    pub fn give_back(&mut self, id: &str, error: &WireError) {
        let Some(text) = self.outbox.remove(id) else { return };
        if self.outbox.is_empty() {
            self.expected = None;
        }
        self.talk.messages.retain(|m| m.id() != id);
        let mut typed = std::mem::take(&mut self.edit.text);
        match typed.strip_prefix(self.returned.as_str()) {
            Some(rest) if rest.is_empty() || rest.starts_with('\n') => {
                typed = rest.trim_start_matches('\n').to_owned();
            }
            _ => self.returned.clear(),
        }
        self.maybe_arrived |= !error.failed_for_sure();
        self.problem = Some(if self.maybe_arrived {
            let advice = "Look for it in the conversation before you send it again.";
            format!("A message may have arrived, although the server didn't confirm it ({}). {advice}", plain(error))
        } else {
            format!("Your message wasn't sent: {}", plain(error))
        });
        if !self.returned.is_empty() {
            self.returned.push_str("\n\n");
        }
        self.returned.push_str(&text);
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
    use opencode_kit::wire_error::WireKind;

    fn chat() -> (Chat, Runs) {
        (Chat::new("ses_root".into(), "/work".into(), false), Runs::default())
    }

    fn say((chat, runs): &mut (Chat, Runs), text: &str) -> String {
        chat.edit = TextEdit::new(text);
        chat.post(None, None, runs).expect("something to send").0.id.expect("every message has an id")
    }

    fn refused() -> WireError {
        let mut error = WireError::from(String::new());
        error.kind = WireKind::Unreachable("connection refused".into());
        assert!(error.failed_for_sure(), "{error:?}");
        error
    }

    #[test]
    fn unsent_messages_come_back_in_order_and_before_what_was_typed_since() {
        let mut both = chat();
        let (one, two) = (say(&mut both, "one"), say(&mut both, "two"));
        let (mut chat, runs) = both;
        chat.edit = TextEdit::new("three");
        chat.give_back(&one, &refused());
        assert_eq!(chat.edit.text, "one\n\nthree");
        assert!(chat.busy(&runs), "the second message may still start a run");
        chat.give_back(&two, &refused());
        assert_eq!(chat.edit.text, "one\n\ntwo\n\nthree");
        assert!(!chat.busy(&runs));
        assert!(chat.talk.messages.is_empty());
    }

    #[test]
    fn unsent_messages_survive_an_edit_of_what_came_back() {
        let mut both = chat();
        for typed in ["changed", "one more thing"] {
            let (one, two) = (say(&mut both, "one"), say(&mut both, "two"));
            both.0.give_back(&one, &refused());
            both.0.edit = TextEdit::new(typed);
            both.0.give_back(&two, &refused());
            assert_eq!(both.0.edit.text, format!("two\n\n{typed}"));
        }
    }

    #[test]
    fn a_message_that_may_have_arrived_is_never_called_unsent() {
        let mut both = chat();
        let (one, two) = (say(&mut both, "one"), say(&mut both, "two"));
        let mut unsure = refused();
        unsure.kind = WireKind::TimedOut;
        both.0.give_back(&one, &unsure);
        both.0.give_back(&two, &refused());
        assert!(both.0.problem.as_ref().is_some_and(|p| p.contains("may have arrived")), "{:?}", both.0.problem);

        let three = say(&mut both, "three");
        assert_eq!(both.0.problem, None);
        both.0.give_back(&three, &refused());
        assert!(both.0.problem.as_ref().is_some_and(|p| p.contains("wasn't sent")), "{:?}", both.0.problem);
    }

    #[test]
    fn a_list_asked_for_before_the_message_arrived_says_nothing_about_its_run() {
        let mut both = chat();
        let id = say(&mut both, "hello");
        let (mut chat, mut runs) = both;
        let asked = runs.now();
        chat.runs_listed(asked);
        assert!(chat.busy(&runs), "the message is still on its way");
        chat.sent(&id, &mut runs);
        chat.runs_listed(asked);
        assert!(chat.busy(&runs));
        chat.runs_listed(runs.now());
        assert!(!chat.busy(&runs));
    }

    #[test]
    fn a_run_that_was_already_over_is_not_expected_again() {
        let mut both = chat();
        let id = say(&mut both, "hello");
        let (mut chat, mut runs) = both;
        runs.changed("ses_root", true);
        runs.changed("ses_root", false);
        chat.sent(&id, &mut runs);
        assert!(!chat.busy(&runs));
    }
}
