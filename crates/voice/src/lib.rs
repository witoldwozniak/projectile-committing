//! The program that listens and speaks, beside the window. `README.md` here says how it fits together.
#![cfg(not(target_arch = "wasm32"))]

pub mod language;
pub mod policy;
pub mod spoken;
pub mod talk;
