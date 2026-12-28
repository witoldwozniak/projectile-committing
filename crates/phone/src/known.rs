//! What the phone last knew, for when it is opened without a connection: the same updates that the harness sends, so
//! nothing has to be drawn in another way. It stays on the phone and goes when the phone is removed.

use serde::{Deserialize, Serialize};
use types::{Project, Store, Time, Update};

/// The most conversations and messages that are kept. What is older has to come from the computer.
const CONVERSATIONS: usize = 60;
const MESSAGES: usize = 40;
/// The longest text, in bytes. Browsers give a page about 5 MB for all it keeps.
const LONGEST: usize = 1_500_000;

#[derive(Serialize, Deserialize)]
pub struct Known {
    /// When the computer was last heard.
    pub at: Time,
    pub updates: Vec<Update>,
}

impl Known {
    /// What there is to keep, with the messages of the session `open`.
    pub fn of(store: &Store, open: Option<&str>, at: Time) -> Known {
        let conversations = store.all_conversations().into_iter().take(CONVERSATIONS);
        let sessions: Vec<_> =
            conversations.flat_map(|root| std::iter::once(root).chain(store.threads(&root.id))).collect();
        let mut projects: Vec<Project> = Vec::new();
        for project in sessions.iter().filter_map(|session| store.projects.at(store.projects.home(session))) {
            if !projects.contains(project) {
                projects.push(project.clone());
            }
        }
        let mut updates = vec![Update::Projects(projects)];
        for session in sessions {
            updates.push(Update::Session(Box::new(session.clone())));
            if store.works(&session.id) {
                updates.push(Update::Works { session: session.id.clone(), works: true });
            }
        }
        updates.extend(store.requests().iter().cloned().map(Update::Asked));
        updates.push(Update::Waits(store.waits));
        if let Some((session, talk)) = open.and_then(|open| Some((open, store.talk(open)?))).filter(|(_, t)| t.loaded) {
            let from = talk.messages.len().saturating_sub(MESSAGES);
            let messages = talk.messages[from..].to_vec();
            updates.push(Update::Messages { session: session.to_owned(), messages, older: talk.older || from > 0 });
        }
        Known { at, updates }
    }

    /// `None`: it is too long to keep, so what was kept before stays.
    pub fn write(&self) -> Option<String> {
        let text = serde_json::to_string(self).expect("updates have text keys only");
        (text.len() <= LONGEST).then_some(text)
    }

    /// `None` for what an older or newer version of the app kept.
    pub fn read(text: &str) -> Option<Known> {
        serde_json::from_str(text).ok()
    }

    pub fn store(self) -> Store {
        let mut store = Store::default();
        self.updates.into_iter().for_each(|update| store.apply(update));
        store.arrange(&[]);
        store
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::recordings::{self, LIGHTHOUSE_COORDINATOR};

    #[test]
    fn what_was_known_is_there_again() {
        let mut store = recordings::store(&recordings::lighthouse());
        store.apply(Update::Asked(recordings::approval()));
        store.arrange(&[]);
        let text = Known::of(&store, Some(LIGHTHOUSE_COORDINATOR), 7).write().unwrap();
        let known = Known::read(&text).unwrap();
        assert_eq!(known.at, 7);
        let again = known.store();
        assert_eq!(again.projects.order(), store.projects.order());
        assert_eq!(again.requests(), store.requests());
        assert_eq!(again.all_conversations(), store.all_conversations());
        assert_eq!(again.threads(LIGHTHOUSE_COORDINATOR), store.threads(LIGHTHOUSE_COORDINATOR));
        let messages = |store: &Store| store.talk(LIGHTHOUSE_COORDINATOR).unwrap().messages.clone();
        let all = messages(&store);
        assert_eq!(messages(&again), all[all.len().saturating_sub(MESSAGES)..]);
        assert!(Known::read("{}").is_none());
    }
}
