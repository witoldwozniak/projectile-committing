//! What OpenCode's own views need until each is replaced by one of ours, and with it goes the last caller of its
//! function here. Nothing new may use this.

use opencode_kit::client::Server;
use opencode_kit::model::{Pending, Transcript};
use serde_json::Value;

use crate::Opencode;
pub use crate::catalog::Answers;

impl Opencode {
    /// For OpenCode's message view, until "Conversation" replaces it. `None` until the messages arrived.
    pub fn raw_transcript(&self, session: &str) -> Option<&Transcript> {
        self.talks.get(session).filter(|talk| talk.loaded).map(|talk| &talk.talk)
    }

    /// For OpenCode's approvals and questions, until "Approvals and questions" replaces them.
    pub fn raw_requests(&self) -> impl Iterator<Item = &Pending> {
        self.requests.iter()
    }

    /// For OpenCode's pickers, until "Text box" replaces them.
    pub fn raw_catalog(&self, directory: &str) -> Option<&Answers> {
        self.answers.get(directory)
    }

    /// For OpenCode's file viewer, until "Display" replaces it.
    pub fn raw_server(&self) -> &Server {
        &self.server
    }

    /// Every event since the last call, for OpenCode's file viewer. They are kept from the first call on.
    pub fn raw_events(&mut self) -> Vec<(String, Value)> {
        self.events.get_or_insert_default().drain(..).collect()
    }
}
