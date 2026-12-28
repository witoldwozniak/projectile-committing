//! The window's connection to the tracker ([`types::tracker::Tracker`]). The tracker itself is a program of its own,
//! written in Blood, and will live in `tracker/`. Both belong to the "Tracker" part of docs/plan.md. How they talk is in
//! `format/README.md`.
//!
//! Until then there is [`Nowhere`], which keeps nothing and says so.

use types::tracker::{Change, Tracker, Update};
use types::{Refusal, Ticket, Waker};

/// Stands in while there is no tracker. Every change is refused, so nothing looks saved that isn't.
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
        let why = Refusal::NotSupported("This version has no work tracker yet, so it can't keep this.".into());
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
        let ticket = tracker.send(Change::Remove { id: "issue_1".into() });
        let news = tracker.poll();
        assert!(matches!(&news[..], [Update::Refused { ticket: about, .. }] if *about == ticket));
        assert!(tracker.poll().is_empty());
    }
}
