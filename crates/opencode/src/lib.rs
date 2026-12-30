//! The adapter: OpenCode behind the interface of [`types::agents`]. It is the only crate that turns OpenCode's words into
//! ours, and the one that stays when all of OpenCode's views are replaced. `README.md` says what it can do today.

mod accounts;
mod approvals;
mod authors;
mod calls;
mod catalog;
mod checkouts;
mod computer;
mod display;
mod engine;
mod files;
mod flights;
mod going_back;
mod guard;
mod halts;
mod holes;
mod kinds;
mod outdated;
mod permissions;
mod raw;
mod reasons;
mod requests;
#[cfg(not(target_arch = "wasm32"))]
mod running;
mod runs;
mod save;
mod server;
mod sessions;
mod talk;
#[cfg(not(target_arch = "wasm32"))]
mod terminal;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod translate;
mod usage;
mod work;

pub use computer::Computer;
pub use engine::Opencode;
pub use server::{COMES_BY_INPUT, PASSWORD, address, directory, find_server, password, shown, take_password};
