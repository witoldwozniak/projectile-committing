//! What OpenCode's own views need until each is replaced by one of ours, and with it goes the last caller of its
//! function here. Nothing new may use this.

use opencode_kit::client::Server;
use opencode_kit::model::Transcript;

use crate::Opencode;

impl Opencode {
    /// For OpenCode's message view, until "Conversation" replaces it. `None` until the messages arrived.
    pub fn raw_transcript(&self, session: &str) -> Option<&Transcript> {
        self.talks.get(session).filter(|talk| talk.loaded).map(|talk| &talk.talk)
    }

    /// For the live tests, which ask the server itself.
    pub fn raw_server(&self) -> &Server {
        &self.server
    }
}
