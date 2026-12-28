//! The sessions of the server as it last described them: the conversations, and the subagents they started. They arrive
//! one by one and as a list, and a list can be out of date by the time it lands.

use std::collections::{HashMap, HashSet};

use opencode_kit::model::SessionInfo;

struct Known {
    info: SessionInfo,
    /// How many had arrived when this one did. A list asked for before that knows less.
    arrived: u64,
}

#[derive(Default)]
pub struct Sessions {
    known: HashMap<String, Known>,
    arrivals: u64,
    /// The number each deleted session went at, so that a late list doesn't bring it back.
    gone: HashMap<String, u64>,
}

impl Sessions {
    /// The number to ask the server for its list with, and to hand back in [`Self::listed`].
    pub fn now(&self) -> u64 {
        self.arrivals
    }

    pub fn arrived(&mut self, info: SessionInfo) {
        self.arrivals += 1;
        self.gone.remove(&*info.id);
        self.known.insert(info.id.to_string(), Known { info, arrived: self.arrivals });
    }

    pub fn left(&mut self, id: &str) {
        self.arrivals += 1;
        self.known.remove(id);
        self.gone.insert(id.to_owned(), self.arrivals);
    }

    /// The server's list of conversations that aren't archived, asked for when [`Self::now`] was `asked`. Returns those
    /// it doesn't name although they were on it before: they were archived or deleted meanwhile, or are too old for it.
    pub fn listed(&mut self, list: Vec<SessionInfo>, asked: u64) -> Vec<String> {
        assert!(asked <= self.arrivals, "a list from the future");
        let named: HashSet<String> = list.iter().map(|info| info.id.to_string()).collect();
        for info in list {
            let newer = self.known.get(&*info.id).map(|known| known.arrived).or(self.gone.get(&*info.id).copied());
            if newer.is_none_or(|at| at <= asked) {
                self.arrived(info);
            }
        }
        let unnamed = self.known.iter().filter(|(id, known)| {
            !named.contains(*id) && known.arrived <= asked && known.info.parent.is_none() && !known.info.is_archived()
        });
        unnamed.map(|(id, _)| id.clone()).collect()
    }

    pub fn get(&self, id: &str) -> Option<&SessionInfo> {
        self.known.get(id).map(|known| &known.info)
    }

    /// Whether the server said that there's no such session any more.
    pub fn is_gone(&self, id: &str) -> bool {
        self.gone.contains_key(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &SessionInfo> {
        self.known.values().map(|known| &known.info)
    }

    /// The conversations a person started, without the archived ones.
    pub fn conversations(&self) -> impl Iterator<Item = &SessionInfo> {
        self.iter().filter(|info| info.parent.is_none() && !info.is_archived())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencode_kit::model::parse_session;
    use serde_json::json;

    fn session(id: &str, title: &str) -> SessionInfo {
        parse_session(&json!({"id": id, "title": title, "time": {"created": 1, "updated": 1}}))
    }

    fn title(sessions: &Sessions, id: &str) -> Option<String> {
        sessions.get(id).map(|info| info.title.to_string())
    }

    #[test]
    fn a_late_list_undoes_nothing_newer() {
        let mut sessions = Sessions::default();
        sessions.arrived(session("renamed", "old"));
        sessions.arrived(session("deleted", "old"));
        let asked = sessions.now();
        sessions.arrived(session("renamed", "new"));
        sessions.arrived(session("created", "new"));
        sessions.left("deleted");
        let missing = sessions.listed(vec![session("renamed", "old"), session("deleted", "old")], asked);
        assert_eq!(missing, Vec::<String>::new());
        assert_eq!(title(&sessions, "renamed").as_deref(), Some("new"));
        assert_eq!(title(&sessions, "created").as_deref(), Some("new"));
        assert_eq!(title(&sessions, "deleted"), None);
    }

    #[test]
    fn a_list_updates_what_it_names_and_reports_what_it_misses() {
        let mut sessions = Sessions::default();
        sessions.arrived(session("a", "old"));
        sessions.arrived(session("b", "old"));
        let child = json!({"id": "child", "title": "", "parentID": "a", "time": {"created": 1, "updated": 1}});
        sessions.arrived(parse_session(&child));
        assert_eq!(sessions.listed(vec![session("a", "new")], sessions.now()), ["b"]);
        assert_eq!(title(&sessions, "a").as_deref(), Some("new"));
    }
}
