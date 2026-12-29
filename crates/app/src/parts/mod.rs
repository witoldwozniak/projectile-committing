//! What each part does in this window. A file or folder here belongs to the part it is named after (`crates/README.md`),
//! so that a builder can connect a new view without touching anybody else's. Today most of them connect a view of
//! OpenCode's, which goes when the part's own is done.

pub mod approvals;
pub mod conversation;
pub mod display;
pub mod duel;
pub mod overview;
pub mod pointing;
pub mod projects;
pub mod text_box;
pub mod tools;
pub mod voice;
