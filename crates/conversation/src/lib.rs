//! The messages of a conversation or a thread, and what can be done with one. This crate belongs to the "Conversation"
//! part of docs/plan.md.
//!
//! | File | What it holds |
//! |---|---|
//! | `page.rs` | What makes one row: turns, reply threads, the red line, and what the tracker knows about a message |
//! | `view.rs` | The rows, drawn |
//! | `steps.rs` | What an agent did on the way to its answer |
//! | `actions.rs` | The bar over a message, its menus, and what they store and send |
//! | `state.rs` | What the view keeps for itself, and how it changes with what the harness says |

use host::Host;
use look::Look;
use rune::{KeyEvent, LocalTime, Tx};
use types::tracker;

mod actions;
mod icons;
mod page;
mod scenes;
mod state;
mod steps;
#[cfg(test)]
mod tests;
mod view;
mod when;

pub use scenes::scenes;
pub use state::{State, hear, poll, seek};
pub use view::view;

/// The window, as this part sees it.
pub trait ConversationHost: Host {
    fn conversation(&self) -> &State;
    fn conversation_mut(&mut self) -> &mut State;
}

/// How far the user's clock is ahead of UTC, in seconds.
fn offset<H: ConversationHost>(s: &H) -> i32 {
    LocalTime::at(s.now()).offset
}

/// The height of something to press that is no higher than its line, so that a conversation stays dense. For fingers it
/// is as high as everything else.
fn dense(look: &Look, height: f32) -> f32 {
    if for_fingers(look) { look.row } else { height }
}

fn for_fingers(look: &Look) -> bool {
    look.row >= look::size::TOUCH
}

/// Takes in what the tracker says about a change of this part. New records are in the store already, and the window
/// says what was refused.
pub fn hear_tracker<H: ConversationHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: ConversationHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
