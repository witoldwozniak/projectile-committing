//! What this program has to know after it was killed: how far it got with the tracker's changes, what agents still have to
//! be told, and what the user was told already.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use types::Time;
use types::tracker::Record;

use crate::files;

/// Its file in the data folder.
pub const FILE: &str = "delivery.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    /// The number of the last change of the tracker that was taken in.
    pub seen: u64,
    /// The records that an agent has to be told of, in their order. One leaves when the harness said that it has it.
    pub waiting: Vec<Record>,
    /// The requests that the user was told of, while they wait.
    pub requests: BTreeSet<String>,
    /// Up to when the user was told of runs that ended.
    pub runs: Time,
    /// Sessions that stand still and that the user was told of.
    pub halted: BTreeSet<String>,
    /// The limits that the user was told of: that they are used up, and that they nearly are.
    pub used_up: BTreeSet<String>,
    pub nearly: BTreeSet<String>,
    /// The banked resets that were announced, with the name of the announcement, and when each ends.
    pub resets: BTreeMap<String, Time>,
    /// The reminders that came, by their ids, and the times they were due.
    pub reminders: BTreeMap<String, Time>,
}

pub struct Memory {
    file: PathBuf,
    saved: Known,
    pub now: Known,
}

impl Memory {
    /// Reads the file. The first time there is none, and what happened before `now` isn't news.
    pub fn read(file: PathBuf, now: Time) -> Result<Memory, String> {
        let saved = files::read(&file)?.unwrap_or(Known { runs: now, ..Known::default() });
        Ok(Memory { file, now: saved.clone(), saved })
    }

    /// Writes it down, if anything changed.
    pub fn keep(&mut self) -> Result<(), String> {
        if self.now != self.saved {
            files::write(&self.file, &self.now)?;
            self.saved = self.now.clone();
        }
        Ok(())
    }
}
