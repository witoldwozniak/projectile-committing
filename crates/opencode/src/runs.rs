//! Which sessions the server works on. It says so in events and in lists, and a list can be out of date by the time it
//! lands, so each change gets a number and a list only counts for what it's newer than.

use std::collections::{HashMap, HashSet};

#[derive(Debug, Default)]
pub struct Runs {
    going: HashSet<String>,
    /// How many changes there were so far.
    changes: u64,
    /// The number of each session's last change.
    changed: HashMap<String, u64>,
}

impl Runs {
    pub fn on(&self, session: &str) -> bool {
        self.going.contains(session)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.going.iter().map(String::as_str)
    }

    /// The number to ask the server for a list with, and to hand back in [`Self::listed`].
    pub fn now(&self) -> u64 {
        self.changes
    }

    /// Marks a moment. A list asked for earlier is older than it.
    pub fn mark(&mut self) -> u64 {
        self.changes += 1;
        self.changes
    }

    /// Whether `session` started or ended a run after the moment `mark`.
    pub fn changed_since(&self, session: &str, mark: u64) -> bool {
        self.changed.get(session).is_some_and(|at| *at > mark)
    }

    pub fn changed(&mut self, session: &str, going: bool) {
        let at = self.mark();
        self.changed.insert(session.to_owned(), at);
        if going {
            self.going.insert(session.to_owned())
        } else {
            self.going.remove(session)
        };
    }

    /// The server's list of running sessions, asked for when [`Self::now`] was `asked`.
    pub fn listed(&mut self, ids: &[String], asked: u64) {
        assert!(asked <= self.changes, "a list from the future");
        let mut going: HashSet<String> = ids.iter().filter(|s| !self.changed_since(s, asked)).cloned().collect();
        going.extend(self.going.drain().filter(|s| self.changed.get(s).is_some_and(|at| *at > asked)));
        self.going = going;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_says_what_runs() {
        let mut runs = Runs::default();
        runs.changed("ended", true);
        runs.listed(&["going".into()], runs.now());
        assert!(runs.on("going") && !runs.on("ended"));
    }

    #[test]
    fn a_late_list_undoes_no_event() {
        let mut runs = Runs::default();
        runs.changed("stopped", true);
        let asked = runs.now();
        runs.changed("started", true);
        runs.changed("stopped", false);
        runs.listed(&["stopped".into()], asked);
        assert!(runs.on("started") && !runs.on("stopped"));
    }
}
