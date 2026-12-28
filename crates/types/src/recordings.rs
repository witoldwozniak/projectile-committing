//! Conversations as the harness told them, for scenes and tests: each is a list of [`Update`]s, one to a line. They were
//! recorded from OpenCode with the stand-in model (`crates/opencode/README.md` says how), so a view that draws them draws
//! what really comes.

use serde::{Deserialize, Serialize};

use crate::{Store, Time, Update};

/// An update, and when it came.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Told {
    pub at: Time,
    pub update: Update,
}

/// Reads a recording. Panics with the line that isn't in the format.
pub fn read(text: &str) -> Vec<Told> {
    let lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
    let told = lines.map(|(at, line)| serde_json::from_str(line).unwrap_or_else(|e| panic!("line {}: {e}", at + 1)));
    told.collect()
}

pub fn write(told: &[Told]) -> String {
    told.iter().map(|told| serde_json::to_string(told).expect("updates have text keys only") + "\n").collect()
}

/// What the window knows after all of `told`.
pub fn store(told: &[Told]) -> Store {
    let mut store = Store::default();
    told.iter().for_each(|told| store.apply(told.update.clone()));
    store
}

/// A project with a Coordinator and a Worker: a reply as it is written, steps of each kind, one that fails, an approval, a
/// question, and a thread.
pub fn lighthouse() -> Vec<Told> {
    read(include_str!("../recordings/lighthouse.jsonl"))
}

/// The conversation with the Coordinator in [`lighthouse`].
pub const LIGHTHOUSE_COORDINATOR: &str = "ses_lighthouse";

/// Limits, use, a queue and terminals, and three threads that a used-up limit stopped. Written by hand, unlike
/// [`lighthouse`], because the adapter can't tell these yet. Whoever makes it able to records it anew.
pub fn usage() -> Vec<Told> {
    read(include_str!("../recordings/usage.jsonl"))
}

/// An approval that waits.
pub fn approval() -> crate::Request {
    let approval = crate::Approval {
        action: "shell".into(),
        resources: vec!["git push origin lamp".into()],
        can_always: true,
        always: vec!["git push *".into()],
        ..crate::Approval::default()
    };
    crate::Request {
        id: "per_waits".into(),
        session: Some(LIGHTHOUSE_COORDINATOR.into()),
        directory: None,
        ask: crate::Ask::Approval(approval),
    }
}
