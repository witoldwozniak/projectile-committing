//! What there is to say about a thread: new text of the agent, what it does, and what it waits for.

use std::collections::{HashMap, HashSet};

use types::{Ask as Asked, Message, Part, Request, StepState, Store};
use voice_wire::{Ask, Doing, Reading};

/// How far the thread was handed over.
#[derive(Default)]
pub struct Followed {
    /// The bytes of each piece of text.
    given: HashMap<String, usize>,
    done: HashSet<String>,
    read: HashSet<String>,
    /// The step that was told last.
    step: Option<String>,
    works: bool,
}

impl Followed {
    /// Everything that is there now counts as known, except for what the agent waits for.
    pub fn from_now(store: &Store, session: &str) -> Followed {
        let mut followed = Followed::default();
        followed.look(store, session);
        followed.read.clear();
        followed
    }

    /// What is new since the last time.
    pub fn look(&mut self, store: &Store, session: &str) -> Vec<Ask> {
        let mut asks = Vec::new();
        for message in store.talk(session).into_iter().flat_map(|talk| &talk.messages) {
            let Message::Reply(reply) = message else { continue };
            for (at, part) in reply.parts.iter().enumerate() {
                match part {
                    Part::Text { text } => {
                        let complete =
                            reply.completed.is_some() || reply.failure.is_some() || at + 1 < reply.parts.len();
                        self.text(format!("{}:{at}", reply.id), text, complete, &mut asks);
                    }
                    Part::Step(step) if step.state == StepState::Running && reply.completed.is_none() => {
                        if self.step.as_ref() != Some(&step.id) {
                            self.step = Some(step.id.clone());
                            asks.push(Ask::Doing { what: doing(&step.tool) });
                        }
                    }
                    Part::Step(_) | Part::Reasoning { .. } => {}
                }
            }
        }
        let directory = store.session(session).map_or("", |session| &session.directory);
        for request in store.requests() {
            if store.shows(session, directory, request) && self.read.insert(request.id.clone()) {
                asks.push(Ask::Read { what: reading(request) });
            }
        }
        let works = store.works(session);
        if self.works && !works {
            asks.push(Ask::Idle);
        }
        self.works = works;
        asks
    }

    fn text(&mut self, id: String, text: &str, complete: bool, asks: &mut Vec<Ask>) {
        if self.done.contains(&id) {
            return;
        }
        let given = self.given.entry(id.clone()).or_default();
        // Text that became shorter was replaced, and what was said can't be taken back.
        if let Some(new) = text.get(*given..).filter(|new| !new.is_empty()) {
            *given = text.len();
            asks.push(Ask::Answer { id: id.clone(), text: new.to_owned() });
        }
        if complete {
            self.done.insert(id.clone());
            self.given.remove(&id);
            asks.push(Ask::AnswerDone { id });
        }
    }
}

/// By the names that harnesses give their tools.
fn doing(tool: &str) -> Doing {
    match tool {
        "shell" | "bash" => Doing::Running,
        "read" | "glob" | "grep" | "list" | "lsp" => Doing::Reading,
        "edit" | "write" | "patch" | "apply_patch" | "multiedit" => Doing::Changing,
        "webfetch" | "websearch" | "web_search" | "codesearch" => Doing::Searching,
        "task" | "subagent" => Doing::Delegating,
        _ => Doing::Working,
    }
}

/// Longer ones are looked at anyway.
const LONG: usize = 120;

fn reading(request: &Request) -> Reading {
    match &request.ask {
        Asked::Approval(approval) => {
            let of = approval.resources.first().or(Some(&approval.message)).filter(|of| !of.is_empty());
            let of = of.unwrap_or(&approval.action);
            Reading::Approval { of: shorter(of) }
        }
        Asked::Questions(questions) => {
            let texts = questions.questions.iter().flat_map(|question| [&question.text, &question.title]);
            let text = texts.chain([&questions.title]).find(|text| !text.is_empty());
            Reading::Question { text: text.map_or(String::new(), |text| shorter(text)) }
        }
    }
}

fn shorter(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    match line.char_indices().nth(LONG) {
        Some((at, _)) => line[..at].rsplit_once(' ').map_or(&line[..at], |(before, _)| before).to_owned(),
        None => line.to_owned(),
    }
}
