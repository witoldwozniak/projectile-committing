//! The way back and forward in a document.

use super::camera::Fit;
use std::collections::VecDeque;

/// Places kept to go back to.
const KEEP: usize = 100;

/// A view position: the page at its top-left corner and the point there (page space, past the
/// page's edges when the view starts beside it), the zoom and how it fits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub page: usize,
    pub at: [f32; 2],
    pub zoom: f32,
    pub fit: Fit,
}

impl Spot {
    /// The same view, within a point on screen.
    pub fn near(&self, o: &Spot) -> bool {
        self.page == o.page
            && self.fit == o.fit
            && (self.zoom - o.zoom).abs() < 1e-3
            && (0..2).all(|i| ((self.at[i] - o.at[i]) * self.zoom).abs() < 1.0)
    }
}

#[derive(Default)]
pub struct History {
    back: VecDeque<Spot>,
    forward: Vec<Spot>,
    /// Where the last jump to a search hit landed: a jump to the next one from there continues
    /// the run.
    run: Option<Spot>,
}

impl History {
    /// About to jump away from `here`.
    pub fn push(&mut self, here: Spot) {
        self.forward.clear();
        self.run = None;
        if self.back.back().is_some_and(|b| b.near(&here)) {
            return;
        }
        if self.back.len() == KEEP {
            self.back.pop_front();
        }
        self.back.push_back(here);
    }

    /// Jumped from `here` to a search hit, landing at `now`: one place for a run of them.
    /// Returns whether `here` was kept.
    pub fn searched(&mut self, here: Spot, now: Spot) -> bool {
        let kept = !self.run.is_some_and(|r| r.near(&here));
        if kept {
            self.push(here);
        }
        self.run = Some(now);
        kept
    }

    pub fn back(&mut self, here: Spot) -> Option<Spot> {
        let to = self.back.pop_back()?;
        self.forward.push(here);
        self.run = None;
        Some(to)
    }

    pub fn forward(&mut self, here: Spot) -> Option<Spot> {
        let to = self.forward.pop()?;
        if self.back.len() == KEEP {
            self.back.pop_front();
        }
        self.back.push_back(here);
        self.run = None;
        Some(to)
    }
}
