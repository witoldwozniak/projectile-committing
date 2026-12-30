//! What this program has to know after it was killed: how far it got with the tracker's changes, what agents still have to
//! be told, and what the user was told already.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use types::Time;
use types::tracker::{Content, Record};

use crate::files::{self, Found};
use crate::notices::Notice;
use crate::phones::Pairing;

/// Its file in the data folder.
pub const FILE: &str = "delivery.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    /// The number of the last change of the tracker that was taken in.
    pub seen: u64,
    /// The tracker's name for the row of changes that this number counts in.
    pub history: String,
    /// What an agent has to be told of, in its order. One leaves when the harness said that it has it.
    pub waiting: Vec<Waiting>,
    /// The letters by which one agent started another, as far as they count for the limits in `policy.rs`.
    pub talks: Vec<Talk>,
    /// Those who wrote too many, by the name of the limit.
    pub held: BTreeMap<String, Held>,
    /// How many letters weren't kept since then, by who wrote them and for whom.
    pub dropped: Vec<Dropped>,
    /// When the user wrote or answered something in a session the last time, as far as it is known.
    pub acted: BTreeMap<String, Time>,
    /// Events that the tracker doesn't have yet, by the ids of their records.
    pub unsaved: BTreeMap<String, Content>,
    /// Letters that were given up, in words for the user.
    pub lost: Vec<Lost>,
    /// The notices that may still be on a screen, by their keys.
    pub shown: BTreeMap<String, Shown>,
    /// The requests that the user was told of, while they wait.
    pub requests: BTreeSet<String>,
    /// The same for the events that ask something about a task.
    pub questions: BTreeSet<String>,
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
    /// The phones that were paired and aren't dealt with, by the ids of their pairings.
    pub phones: BTreeMap<String, Pairing>,
    /// When each of the others was dealt with. The program for phones may say one again, because it missed the answer.
    pub settled_phones: BTreeMap<String, Time>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub record: Record,
    /// The history that its revision is from.
    pub history: String,
    /// The session that it goes to, once it was sent. Another coordinator may be the latest by the next try, and it may
    /// have arrived already.
    pub to: Option<String>,
    /// When it was sent the first time.
    #[serde(default)]
    pub sent: Option<Time>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    pub letter: String,
    pub from: String,
    pub to: String,
    pub at: Time,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dropped {
    pub from: String,
    pub to: String,
    pub count: usize,
}

/// A conversation between agents that waits for the user, or that the user ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub since: Time,
    pub stopped: bool,
    /// How the user is asked.
    pub notice: Notice,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lost {
    pub what: String,
    pub at: Time,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub notice: Notice,
    pub at: Time,
}

impl Known {
    /// A time that is still to come was written before the clock went back. From then on it counts as now.
    pub fn no_later_than(&mut self, now: Time) {
        let times = self.talks.iter_mut().map(|talk| &mut talk.at);
        let times = times.chain(self.held.values_mut().map(|held| &mut held.since));
        let times = times.chain(self.lost.iter_mut().map(|lost| &mut lost.at));
        let times = times.chain(self.shown.values_mut().map(|shown| &mut shown.at));
        let times = times.chain(self.acted.values_mut());
        let times = times.chain(self.phones.values_mut().map(|phone| &mut phone.at));
        let times = times.chain(self.settled_phones.values_mut());
        let times = times.chain(self.waiting.iter_mut().filter_map(|waiting| waiting.sent.as_mut()));
        times.chain([&mut self.runs]).for_each(|at| *at = (*at).min(now));
    }
}

pub struct Memory {
    file: PathBuf,
    saved: Known,
    pub now: Known,
}

const DAMAGED: &str = "The app's notes on what the agents still have to be told were damaged, so it began new ones. What you \
                       did with a message right before may not have reached the agent, and you may be told of some things \
                       again.";

impl Memory {
    /// Reads the file. The first time there is none, and what happened before `now` isn't news.
    pub fn read(file: PathBuf, now: Time) -> Result<Memory, String> {
        let new = || Known { runs: now, ..Known::default() };
        let (saved, lost) = match files::look(&file)? {
            Found::This(known) => (known, None),
            Found::Nothing => (new(), None),
            Found::Damaged(why) => {
                // Without this program nothing gets to an agent, and the tracker doesn't run either.
                let aside = file.with_extension(format!("damaged-{now}.json"));
                fs::rename(&file, &aside).map_err(|problem| format!("{why}. It can't be put aside: {problem}"))?;
                eprintln!("{why}. It is {} now.", aside.display());
                (new(), Some(Lost { what: DAMAGED.into(), at: now }))
            }
        };
        let mut known = saved.clone();
        known.lost.extend(lost);
        Ok(Memory { file, now: known, saved })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::nowhere;

    #[test]
    fn a_damaged_file_is_put_aside_and_the_user_hears_of_it() {
        for damage in [&b""[..], b"{\"seen\": 7, \"wai", b"\0\0\0\0", b"\xff\xfe", b"{\"seen\": \"seven\"}"] {
            let folder = nowhere();
            let file = folder.join(FILE);
            fs::write(&file, damage).unwrap();
            let mut memory = Memory::read(file.clone(), 5).unwrap();
            assert_eq!((memory.now.runs, memory.now.lost.len()), (5, 1), "{damage:?}");
            // Nothing of it is gone: somebody may still want to read it.
            assert_eq!(fs::read(folder.join("delivery.damaged-5.json")).unwrap(), damage);
            memory.keep().unwrap();
            let again = Memory::read(file, 9).unwrap();
            assert_eq!(again.now, memory.now, "it is said once, and the new file is whole");
            fs::remove_dir_all(folder).unwrap();
        }
    }
}
