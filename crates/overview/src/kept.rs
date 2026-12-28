//! What is kept for the next window, and for others that are open: the statements, and who asks a model right now.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use types::Time;

use crate::policy::ANSWERS;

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
    pub failed: Option<Failed>,
}

/// What a model wrote about a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub text: String,
    pub at: Time,
    /// The folder of the project.
    pub home: String,
    /// The newest report that it was made from, at which revision, when that was made and in which session.
    pub report: String,
    pub revision: u64,
    pub reported: Time,
    pub by: String,
    /// How many reports it was made from.
    pub reports: usize,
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
}

impl Kept {
    pub fn read(entries: &Map<String, Value>) -> Result<Kept, String> {
        serde_json::from_value(Value::Object(entries.clone())).map_err(|problem| problem.to_string())
    }

    /// Entries that this version doesn't know stay.
    pub fn write(&self, entries: &mut Map<String, Value>) {
        match serde_json::to_value(self).expect("all keys are text") {
            Value::Object(own) => entries.extend(own),
            _ => unreachable!("it has fields"),
        }
    }
}
