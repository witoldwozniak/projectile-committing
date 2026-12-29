//! What is kept for the next window, and for others that are open: the statements, and who asks a model right now.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use types::Time;

use crate::policy::{AFTER_FAILURES, ANSWERS, MINUTE};

/// The name of this part, for what it keeps.
pub const PART: &str = "overview";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The user doesn't want a model to be asked without a click.
    pub only_on_click: bool,
    /// By the id of the project's record.
    pub said: BTreeMap<String, Said>,
    pub asked: Option<Asked>,
    /// The last try for a project, when it failed. By the id of its record.
    pub failed: BTreeMap<String, Failed>,
    /// When a model was asked within the last hour.
    pub times: Vec<Time>,
}

/// What a model wrote about a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub text: String,
    pub at: Time,
    /// The folder of the project.
    pub home: String,
    /// The newest report that it was made from, at which revision, and when it was written.
    pub report: String,
    pub revision: u64,
    pub reported: Time,
    /// Tells the words of that report from others ([`crate::source::digest`]).
    pub words: String,
    /// How many reports it was made from.
    pub reports: usize,
    /// How many were left out, because their agent used another provider.
    pub others: usize,
}

/// A question that is under way, in this window or another one. There is one at a time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub project: String,
    pub at: Time,
}

impl Asked {
    /// Whether the answer can still come. The window that asked may be gone.
    pub fn runs(&self, now: Time) -> bool {
        (0..ANSWERS).contains(&(now - self.at))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failed {
    pub at: Time,
    pub why: String,
    /// Which model was asked.
    pub model: String,
    /// How often in a row.
    pub times: usize,
}

impl Failed {
    /// When it is asked again by itself.
    pub fn next(&self) -> Time {
        self.at + self.pause()
    }

    pub fn pause(&self) -> Time {
        AFTER_FAILURES[self.times.clamp(1, AFTER_FAILURES.len()) - 1]
    }
}

impl Kept {
    pub fn read(entries: &Map<String, Value>) -> Result<Kept, String> {
        serde_json::from_value(Value::Object(entries.clone())).map_err(|problem| problem.to_string())
    }

    /// What holds when nothing can be read: nobody is asked before the user says so again.
    pub fn unreadable() -> Kept {
        Kept { only_on_click: true, ..Kept::default() }
    }

    /// When the project `id` had its last turn.
    pub fn turn(&self, id: &str) -> Option<Time> {
        self.said.get(id).map(|said| said.at).max(self.failed.get(id).map(|failed| failed.at))
    }

    /// The questions of the last hour. A time after now is from a clock that was turned back.
    pub fn within_an_hour(&self, now: Time) -> impl Iterator<Item = Time> {
        self.times.iter().copied().filter(move |at| (0..60 * MINUTE).contains(&(now - at)))
    }

    /// Entries that this version doesn't know stay.
    pub fn write(&self, entries: &mut Map<String, Value>) {
        match serde_json::to_value(self).expect("all keys are text") {
            Value::Object(own) => entries.extend(own),
            _ => unreachable!("it has fields"),
        }
    }
}
