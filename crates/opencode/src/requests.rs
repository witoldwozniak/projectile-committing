//! What agents wait on a person for: approvals and questions. They arrive as events and as lists read from the server,
//! in any order, and either can be out of date by the time it lands. This keeps one list out of both.

use std::collections::HashSet;

use opencode_kit::model::Pending;

/// The session OpenCode files a request under that no conversation made, such as a question from an MCP server.
pub const GLOBAL: &str = "global";

#[derive(Debug)]
struct Waiting {
    request: Pending,
    /// How many lists had been asked for when it arrived. A list asked for before that can't say it is gone.
    arrived: u64,
}

#[derive(Debug, Default)]
pub struct Requests {
    waiting: Vec<Waiting>,
    /// Answers on their way to the server.
    sent: HashSet<String>,
    /// Requests that were answered here or anywhere else. A late list may still name them.
    answered: HashSet<String>,
    reads: u64,
}

fn is_form(request: &Pending) -> bool {
    matches!(request, Pending::Form { .. })
}

impl Requests {
    /// The number to ask the server for a list with, and to hand back in [`Self::listed`].
    pub fn next_read(&mut self) -> u64 {
        self.reads += 1;
        self.reads
    }

    pub fn arrived(&mut self, request: Pending) {
        if !self.answered.contains(request.id()) && !self.waits(request.id()) {
            self.waiting.push(Waiting { request, arrived: self.reads });
        }
    }

    /// The server's list of `session`'s approvals, or of its questions (`forms`), as of read number `read`. A list for
    /// [`GLOBAL`] holds those of one `directory`.
    pub fn listed(&mut self, session: &str, directory: Option<&str>, forms: bool, read: u64, list: Vec<Pending>) {
        assert!(read <= self.reads, "a list nobody asked for");
        let named: HashSet<&str> = list.iter().map(Pending::id).collect();
        self.waiting.retain(|w| {
            let place = w.request.session() == session && (session != GLOBAL || w.request.directory() == directory);
            let covered = place && is_form(&w.request) == forms && w.arrived < read;
            !covered || named.contains(w.request.id())
        });
        self.sent.retain(|id| self.waiting.iter().any(|w| w.request.id() == id));
        list.into_iter().for_each(|request| self.arrived(request));
    }

    /// `id` was answered, here or anywhere else.
    pub fn answered(&mut self, id: &str) {
        self.waiting.retain(|w| w.request.id() != id);
        self.sent.remove(id);
        self.answered.insert(id.to_owned());
    }

    /// Takes the request to answer it. `None` when it's gone or an answer is already on its way.
    pub fn send(&mut self, id: &str) -> Option<Pending> {
        let request = self.get(id)?.clone();
        self.sent.insert(id.to_owned()).then_some(request)
    }

    /// The answer to the request that `path` (the address it was sent to) names didn't get through: it can be answered
    /// again. Returns the request.
    pub fn failed(&mut self, path: &str) -> Option<Pending> {
        let id = path.split(['/', '?']).find(|part| self.sent.contains(*part))?.to_owned();
        self.sent.remove(&id);
        self.get(&id).cloned()
    }

    pub fn get(&self, id: &str) -> Option<&Pending> {
        self.iter().find(|r| r.id() == id)
    }

    pub fn waits(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    #[cfg(test)]
    pub fn is_sent(&self, id: &str) -> bool {
        self.sent.contains(id)
    }

    /// In the order they arrived.
    pub fn iter(&self) -> impl Iterator<Item = &Pending> {
        self.waiting.iter().map(|w| &w.request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approval(id: &str, session: &str) -> Pending {
        opencode_kit::model::parse_permission(&serde_json::json!({
            "id": id, "sessionID": session, "action": "shell", "resources": ["ls"],
        }))
        .expect("an approval")
    }

    fn question(id: &str, session: &str) -> Pending {
        opencode_kit::model::parse_form(&serde_json::json!({ "id": id, "sessionID": session, "fields": [] }))
            .expect("a question")
    }

    fn ids(requests: &Requests) -> Vec<&str> {
        requests.iter().map(Pending::id).collect()
    }

    #[test]
    fn an_event_and_a_list_make_one_request() {
        let mut requests = Requests::default();
        let read = requests.next_read();
        requests.arrived(approval("a", "s"));
        requests.listed("s", None, false, read, vec![approval("a", "s"), approval("b", "s")]);
        assert_eq!(ids(&requests), ["a", "b"]);
    }

    #[test]
    fn a_list_drops_what_was_answered_while_we_were_away() {
        let mut requests = Requests::default();
        requests.arrived(approval("old", "s"));
        let read = requests.next_read();
        requests.listed("s", None, false, read, vec![]);
        assert!(ids(&requests).is_empty());
    }

    #[test]
    fn a_list_does_not_drop_what_arrived_after_it_was_asked_for() {
        let mut requests = Requests::default();
        let read = requests.next_read();
        requests.arrived(approval("new", "s"));
        requests.listed("s", None, false, read, vec![]);
        assert_eq!(ids(&requests), ["new"]);
    }

    #[test]
    fn a_late_list_does_not_bring_back_an_answered_request() {
        let mut requests = Requests::default();
        requests.arrived(approval("a", "s"));
        let read = requests.next_read();
        requests.answered("a");
        requests.listed("s", None, false, read, vec![approval("a", "s")]);
        assert!(ids(&requests).is_empty());
    }

    #[test]
    fn a_list_only_speaks_for_its_own_session_and_kind() {
        let mut requests = Requests::default();
        requests.arrived(approval("a", "other"));
        requests.arrived(question("q", "s"));
        let read = requests.next_read();
        requests.listed("s", None, false, read, vec![]);
        assert_eq!(ids(&requests), ["a", "q"]);
    }

    #[test]
    fn a_list_of_one_directory_says_nothing_about_another() {
        let mut requests = Requests::default();
        for directory in ["/here", "/there"] {
            requests.arrived(
                opencode_kit::model::parse_form(&serde_json::json!({
                    "id": directory, "sessionID": GLOBAL, "fields": [], "location": {"directory": directory},
                }))
                .expect("a question"),
            );
        }
        let read = requests.next_read();
        requests.listed(GLOBAL, Some("/here"), true, read, vec![]);
        assert_eq!(ids(&requests), ["/there"]);
    }

    #[test]
    fn an_answer_is_sent_once() {
        let mut requests = Requests::default();
        requests.arrived(approval("a", "s"));
        assert!(requests.send("a").is_some());
        assert!(requests.send("a").is_none());
        assert!(requests.is_sent("a"));
        assert!(requests.send("gone").is_none());
    }

    #[test]
    fn a_failed_answer_can_be_given_again() {
        let mut requests = Requests::default();
        requests.arrived(approval("a", "s"));
        requests.arrived(approval("ab", "s"));
        requests.send("ab");
        assert!(requests.failed("/api/session/s/permission/abc/reply").is_none());
        let failed = requests.failed("/api/session/s/permission/ab/reply").expect("the request");
        assert_eq!(failed.id(), "ab");
        assert!(requests.send("ab").is_some());
    }

    #[test]
    fn an_answer_is_no_longer_on_its_way_once_its_request_is_gone() {
        let mut requests = Requests::default();
        requests.arrived(approval("a", "s"));
        requests.arrived(approval("b", "s"));
        requests.send("a");
        requests.send("b");
        requests.answered("a");
        assert!(!requests.is_sent("a"));
        let read = requests.next_read();
        requests.listed("s", None, false, read, vec![]);
        assert!(!requests.is_sent("b"));
    }

    /// Whatever the order in which events and lists land, a request that waits on the server is shown, and one that was
    /// answered is not.
    #[test]
    fn any_order_ends_in_the_servers_state() {
        // A small deterministic generator: no seed to report, the same cases on every run.
        let mut state = 0x9e37_79b9_u32;
        let mut pick = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as usize % n
        };
        for _ in 0..2_000 {
            let mut requests = Requests::default();
            // The server's own state, and what it sent that hasn't landed. Events keep their order; lists don't.
            let (mut server, mut events, mut lists) = (Vec::<String>::new(), Vec::new(), Vec::new());
            let mut made = 0;
            for _ in 0..30 {
                match pick(5) {
                    0 => {
                        made += 1;
                        server.push(format!("r{made}"));
                        events.push((format!("r{made}"), true));
                    }
                    1 if !server.is_empty() => {
                        let id = server.remove(pick(server.len()));
                        events.push((id, false));
                    }
                    2 => lists.push((requests.next_read(), server.clone())),
                    3 if !events.is_empty() => land(&mut requests, events.remove(0)),
                    4 if !lists.is_empty() => list(&mut requests, lists.remove(pick(lists.len()))),
                    _ => {}
                }
            }
            events.into_iter().for_each(|e| land(&mut requests, e));
            lists.into_iter().for_each(|l| list(&mut requests, l));
            let mut shown = ids(&requests);
            shown.sort_unstable();
            server.sort_unstable();
            assert_eq!(shown, server);
        }

        fn land(requests: &mut Requests, (id, asked): (String, bool)) {
            if asked { requests.arrived(approval(&id, "s")) } else { requests.answered(&id) }
        }
        fn list(requests: &mut Requests, (read, ids): (u64, Vec<String>)) {
            requests.listed("s", None, false, read, ids.iter().map(|id| approval(id, "s")).collect());
        }
    }
}
