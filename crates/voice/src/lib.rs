//! The program that listens and speaks, beside the window. `README.md` here says how it fits together.
#![cfg(not(target_arch = "wasm32"))]

pub mod aloud;
pub mod device;
pub mod ears;
pub mod echo;
pub mod folders;
pub mod hex;
pub mod kept;
pub mod language;
pub mod lock;
mod one;
mod patience;
pub mod phrases;
pub mod policy;
pub mod polish;
pub mod program;
pub mod sound;
pub mod spoken;
pub mod store;
pub mod talk;
pub mod unfinished;
pub mod voices;
