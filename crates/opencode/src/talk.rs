//! One open session: what was said, and the messages on their way to the server.

use std::collections::{HashMap, HashSet};

use opencode_kit::client::Incoming;
use opencode_kit::model::{Message, Transcript, UNSEEN};
use serde_json::Value;

use crate::runs::Runs;

pub struct Talk {
    pub id: String,
    pub directory: String,
    pub talk: Transcript,
    /// The messages arrived. Until then `talk` may be missing some.
    pub loaded: bool,
    /// Why the messages didn't load.
    pub load_problem: Option<String>,
    /// A message was sent at this moment of [`Runs`], so a run is expected to start after it.
    expected: Option<u64>,
    /// Messages on their way to the server, by id, to give back when one doesn't get there.
    outbox: HashMap<String, String>,
    /// Replies whose text may have a hole, because the connection dropped while they were being written.
    gapped: HashSet<String>,
}

impl Talk {
    /// `exists` says whether the server has the session. If so, its messages are still to be read.
    pub fn new(id: String, directory: String, exists: bool) -> Talk {
        Talk {
            talk: Transcript::new(id.clone(), Vec::new()),
            id,
            directory,
            loaded: !exists,
            load_problem: None,
            expected: None,
            outbox: HashMap::new(),
            gapped: HashSet::new(),
        }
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

    /// The server's events come in from now on. `exists` says whether it has the session, which is then read again.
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

    /// Takes in an event about this session. Returns whether the messages have to be read again.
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

    /// The person's message `id` goes to the server. Returns whether it waits behind other messages.
    pub fn post(&mut self, id: String, text: String, runs: &mut Runs) -> bool {
        let waits = !self.outbox.is_empty();
        self.outbox.insert(id.clone(), text.clone());
        self.expected = Some(runs.mark());
        self.talk.merge(vec![Message::User { id, text: text.into() }]);
        waits
    }

    /// The server took message `id`.
    pub fn sent(&mut self, id: &str, runs: &mut Runs) -> bool {
        let sent = self.outbox.remove(id).is_some();
        if sent && self.awaits(runs) {
            // A list of what runs that was asked for before this can't know of it.
            self.expected = Some(runs.mark());
        }
        sent
    }

    /// Message `id` didn't get to the server. Returns its text.
    pub fn give_back(&mut self, id: &str) -> Option<String> {
        let text = self.outbox.remove(id)?;
        if self.outbox.is_empty() {
            self.expected = None;
        }
        self.talk.messages.retain(|m| m.id() != id);
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk() -> (Talk, Runs) {
        (Talk::new("ses_root".into(), "/work".into(), false), Runs::default())
    }

    fn say((talk, runs): &mut (Talk, Runs), id: &str) -> String {
        talk.post(id.into(), id.into(), runs);
        id.into()
    }

    #[test]
    fn a_run_is_expected_until_every_message_came_back() {
        let mut both = talk();
        let (one, two) = (say(&mut both, "one"), say(&mut both, "two"));
        let (mut talk, runs) = both;
        assert_eq!(talk.give_back(&one).as_deref(), Some("one"));
        assert!(talk.busy(&runs), "the second message may still start a run");
        talk.give_back(&two);
        assert!(!talk.busy(&runs));
        assert!(talk.talk.messages.is_empty());
        assert_eq!(talk.give_back(&two), None);
    }

    #[test]
    fn a_list_asked_for_before_the_message_arrived_says_nothing_about_its_run() {
        let mut both = talk();
        let id = say(&mut both, "hello");
        let (mut talk, mut runs) = both;
        let asked = runs.now();
        talk.runs_listed(asked);
        assert!(talk.busy(&runs), "the message is still on its way");
        talk.sent(&id, &mut runs);
        talk.runs_listed(asked);
        assert!(talk.busy(&runs));
        talk.runs_listed(runs.now());
        assert!(!talk.busy(&runs));
    }

    #[test]
    fn a_run_that_was_already_over_is_not_expected_again() {
        let mut both = talk();
        let id = say(&mut both, "hello");
        let (mut talk, mut runs) = both;
        runs.changed("ses_root", true);
        runs.changed("ses_root", false);
        talk.sent(&id, &mut runs);
        assert!(!talk.busy(&runs));
    }
}
