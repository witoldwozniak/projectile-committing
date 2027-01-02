//! What every part of the app agrees on: conversations and their messages, what agents wait for, models, the interface to
//! whatever runs the agents ([`agents`]), what the window knows ([`Store`]), and the format of the tracker ([`tracker`]).
//!
//! Nothing here knows OpenCode, Rune or a file system, so a program without a window can use it too. The crate belongs to
//! "Foundation" (`crates/README.md`): whoever needs a change here asks the coordinator for it.

pub mod accounts;
pub mod agents;
pub mod blind;
mod catalog;
mod command;
mod family;
mod half;
mod item;
pub mod letters;
mod message;
pub mod naming;
mod projects;
pub mod recordings;
mod request;
pub mod rules;
mod session;
mod settings;
mod setup;
mod store;
pub mod tracker;
pub mod unseen;
mod usage;

pub use agents::{Agents, Command, Prompt, Refusal, Ticket, Update, Waker};
pub use blind::Blind;
pub use catalog::{Agent, Catalog, Model, ModelChoice, Provider, Shortcut, ShortcutFrom, ShortcutKind};
pub use command::Fits;
pub use family::Family;
pub use half::{REFUSED_UNCHANGED, is_half_written};
pub use item::{Item, Profile};
pub use message::{
    Attachment, Author, Change, ChangeKind, Compaction, Failure, Message, Notice, Part, Reply, Retry, Shows, Step,
    StepState, Tokens, UserMessage,
};
pub use projects::{Decided, Project, Projects, is_own};
pub use request::{
    Answer, Approval, Ask, Automation, Choice, Deadline, Denied, Ended, Moved, Overdue, Question, QuestionKind,
    Questions, Request, Runs, redo, said_with_redo, wants,
};
pub use session::{COORDINATOR, Checkout, Halt, Halted, Outcome, Session};
pub use settings::{Colors, FileLinks, Notifications, Settings, Sound, WebLinks};
pub use setup::{AGENTS_TOKEN, Installed, ProjectCommand, Reach, Secret, Setup, Setups, Tool};
pub use store::{Deleted, Draft, State, Store, Talk, ThreadsNote, UsedUpBy, Waits, question_name};
pub use usage::{BankedReset, Context, Limit, Pace, Plan, Spent, UsageOf, UsedUp, Version, Versions};

/// Milliseconds since the start of 1970.
pub type Time = i64;
