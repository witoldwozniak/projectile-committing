//! What every part of the app agrees on: conversations and their messages, what agents wait for, models, the interface to
//! whatever runs the agents ([`agents`]), what the window knows ([`Store`]), and the format of the tracker ([`tracker`]).
//!
//! Nothing here knows OpenCode, Rune or a file system, so a program without a window can use it too. The crate belongs to
//! "Foundation" (`crates/README.md`): whoever needs a change here asks the coordinator for it.

pub mod agents;
mod catalog;
mod family;
mod item;
mod message;
mod projects;
pub mod recordings;
mod request;
mod session;
mod store;
pub mod tracker;

pub use agents::{Agents, Command, Prompt, Refusal, Ticket, Update, Waker};
pub use catalog::{Agent, Catalog, Model, ModelChoice, Shortcut, ShortcutKind};
pub use family::Family;
pub use item::Item;
pub use message::{
    Attachment, Change, ChangeKind, Compaction, Failure, Message, Notice, Part, Reply, Retry, Step, StepState, Tokens,
    UserMessage,
};
pub use projects::{Project, Projects};
pub use request::{Answer, Approval, Ask, Choice, Question, QuestionKind, Questions, Request};
pub use session::{Outcome, Session};
pub use store::{Draft, State, Store, Talk, ThreadsNote, Waits};

/// Milliseconds since the start of 1970.
pub type Time = i64;
