//! The app on the phone: the same parts as in the window, one column at a time, with tabs at the bottom. The program on
//! the computer that serves it is `crates/phone-server/`. This crate belongs to the "Phone" part of docs/plan.md.
//!
//! - `app.rs` is what `crates/app/src/app.rs` is for the window: what is open, and what goes between the harness and the
//!   parts.
//! - `view.rs` lays it out.
//! - `link.rs` has the addresses of the places in the app, which a notification opens.
//! - `known.rs` keeps what the phone last knew, for when there is no connection.
//! - `records.rs` is the connection to the tracker, which goes through the program on the computer.
//! - `web.rs` is all that needs a browser.

mod app;
mod known;
mod link;
#[cfg(any(target_arch = "wasm32", test))]
mod records;
mod scenes;
mod view;
#[cfg(target_arch = "wasm32")]
pub mod web;

pub use app::{App, Keeper, Memory};
pub use scenes::scenes;
pub use view::view;
