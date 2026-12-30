//! The window's connection to the tracker ([`types::tracker::Tracker`]). The tracker itself is a program of its own,
//! written in Blood, in `tracker/`. Both belong to the "Tracker" part of docs/plan.md. How they talk is in
//! `format/README.md`.
//!
//! [`http`] is one call to the tracker, with the proof before it, for every program of ours that has a token.
//! [`Connection`] is the window's connection. A browser has neither threads nor files, so there and in tests is [`Nowhere`], which
//! keeps nothing and says so.

#[cfg(not(target_family = "wasm"))]
mod connection;
#[cfg(not(target_family = "wasm"))]
pub mod http;

#[cfg(not(target_family = "wasm"))]
pub use connection::{Connection, access_file};

use types::tracker::{Change, Tracker, Update};
use types::{Refusal, Ticket, Waker};

/// Stands in where there is no tracker. Every change is refused, so nothing looks saved that isn't.
#[derive(Default)]
pub struct Nowhere {
    tickets: u64,
    news: Vec<Update>,
}

impl Tracker for Nowhere {
    fn connect(&mut self, _: Waker) {}

    fn send(&mut self, _: Change) -> Ticket {
        self.tickets += 1;
        let ticket = Ticket(self.tickets);
        let why = Refusal::NotSupported("There is nothing here that keeps tasks, so this can't be saved.".into());
        self.news.push(Update::Refused { ticket, why });
        ticket
    }

    fn poll(&mut self) -> Vec<Update> {
        std::mem::take(&mut self.news)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_looks_saved() {
        let mut tracker = Nowhere::default();
        let ticket = tracker.send(Change::Remove { id: "issue_1".into(), revision: 1 });
        let news = tracker.poll();
        assert!(matches!(&news[..], [Update::Refused { ticket: about, .. }] if *about == ticket));
        assert!(tracker.poll().is_empty());
    }
}
