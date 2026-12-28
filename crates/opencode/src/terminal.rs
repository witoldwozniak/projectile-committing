//! Hands terminals to the display. This file belongs to the part "Display", so that the display itself needs nothing of
//! OpenCode's client.
//!
//! OpenCode's `terminal` crate draws what a program prints, and attaches to a terminal with the server's address and
//! sign-in, which only this crate has. The commands `Terminals`, `StartTerminal` and `EndTerminal` are the adapter's. The
//! phone's browser gets no terminals, so nothing of this is in the build for it.

use rune::Waker;
use terminal::{TerminalConfig, TerminalSession};

use crate::Opencode;

impl Opencode {
    /// Attaches to the terminal `id` of [`types::Update::Terminals`]. It connects in the background.
    pub fn terminal(&self, id: &str, config: TerminalConfig, waker: Waker) -> Result<TerminalSession, String> {
        TerminalSession::spawn_persistent_pty(self.server.clone(), id.to_owned(), config, false, waker)
    }
}
