//! What is OpenCode's own and leaves this crate all the same.

use opencode_kit::client::Server;

use crate::Opencode;

impl Opencode {
    /// For the live tests, which ask the server itself.
    pub fn raw_server(&self) -> &Server {
        &self.server
    }
}
