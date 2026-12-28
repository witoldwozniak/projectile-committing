//! Hands terminals to the display. This file belongs to the part "Display", so that the display itself needs nothing of
//! OpenCode's client.
//!
//! OpenCode's `terminal` crate draws what a program prints, and attaches to a terminal with the server's address and
//! sign-in, which only this crate has. So the part adds the function here, and takes "unused" off both entries for
//! `terminal` in `crates/opencode-crates.json`:
//!
//! ```text
//! impl Opencode {
//!     /// Attaches to the terminal `id` of `Update::Terminals`. It connects in the background.
//!     pub fn terminal(&self, id: &str, config: TerminalConfig, waker: Waker) -> Result<TerminalSession, String> {
//!         TerminalSession::spawn_persistent_pty(self.server.clone(), id.to_owned(), config, false, waker)
//!     }
//! }
//! ```
//!
//! `DisplayHost` gets a function of the same shape, and `crates/app/src/parts/display/mod.rs` carries it out with
//! `s.agents.terminal(…)`. The commands `Terminals`, `StartTerminal` and `EndTerminal` are the adapter's:
//! `Server::terminal_list`, `terminal_create` and `terminal_remove` in OpenCode's `opencode-kit`.
//!
//! Nothing uses the crate before that, because building it fetches Zig and Ghostty.
