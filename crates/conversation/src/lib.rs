//! The messages of a conversation or a thread, and what can be done with one. This crate belongs to the "Conversation"
//! part of docs/plan.md.
//!
//! | File | What it holds |
//! |---|---|
//! | `page.rs` | What makes one row: turns, reply threads, the red line, and what the tracker knows about a message |
//! | `view.rs` | The rows, drawn |
//! | `pace.rs` | How the words of an answer appear while it is written, however fast it comes |
//! | `steps.rs` | What an agent did on the way to its answer |
//! | `links.rs` | Finds links that name another address than the one they lead to |
//! | `files.rs` | The files that the agent worked with, to open them out of its words |
//! | `bounds.rs` | Keeps what is too long, too deep or too high from being cut off or covering the rest |
//! | `actions.rs` | The bar over a message, its menus, and what they store and send |
//! | `state.rs` | What the view keeps for itself, and how it changes with what the harness says |

use host::{Host, Place};
use look::Look;
use rune::{KeyEvent, LocalTime, Tx, Waker};
use types::Item;
use types::tracker::MessageRef;

mod actions;
mod bounds;
mod files;
mod icons;
mod links;
mod ours;
mod pace;
mod page;
mod scenes;
mod state;
mod steps;
#[cfg(test)]
mod tests;
mod view;
mod when;

pub use actions::went_back;
pub use scenes::scenes;
pub use state::{
    State, fields, hear, hear_tracker, marks, poll, seek, sent, show_work, shows_itself, shows_work, take_field, unmark,
};
pub use view::{view, view_key};

/// The window, as this part sees it.
pub trait ConversationHost: Host {
    fn conversation(&self) -> &State;
    fn conversation_mut(&mut self) -> &mut State;
    /// Has the window draw again, once a picture was read beside it.
    fn waker(&self) -> Waker;
    /// What the tab of `item` on the display is called ([`rune::El::matched`]), so that a card can turn into it.
    fn tab_name(&self, item: &Item) -> String;
    /// Whether `item`, in the chat of `session`, has a tab on the display that is on screen, or won't get one there.
    fn has_tab(&self, session: &str, item: &Item) -> bool;
    /// Whether the chat of `session` is on screen. A thread's can be on the display, beside the main one.
    fn on_screen(&self, session: &str) -> bool {
        matches!(self.place(), Place::Session(here) | Place::Message(MessageRef { session: here, .. }) if here == session)
    }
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

/// Whether a menu of a message is open, which can lie over anything beside it.
pub fn covers<H: ConversationHost>(s: &H) -> bool {
    s.conversation().menu.is_some()
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: ConversationHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
