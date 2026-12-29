//! What the display showed, where and when. The display writes it down, and a mark that somebody made on a picture of the
//! window finds its place with it.
//!
//! It can name what the user looked at, so it is short, stays in memory, and nothing here can write it to a file: no type
//! has `Serialize`, and [`Record`] prints nothing but its length.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use types::Time;

/// How long something is remembered, in milliseconds.
pub const REMEMBERS: Time = 10 * 60 * 1000;
/// The most that is remembered. Scrolling and typing make one with each frame.
const MOST: usize = 2000;

/// What was on screen from [`Self::at`] until the next one.
#[derive(Clone, PartialEq)]
pub struct Shown {
    pub at: Time,
    /// The size of the window's content, in the points that things were drawn in.
    pub window: [f32; 2],
    /// How many points of the desktop one of them was: more than 1 for a user who has everything larger.
    pub larger: f32,
    /// The folder of the session whose display it was.
    pub directory: String,
    /// What was to be seen. Nothing when something covered it, such as a menu.
    pub views: Vec<View>,
}

/// One thing on the display.
#[derive(Clone, PartialEq)]
pub struct View {
    /// Left, top, width and height in the window, in points: only what was to be seen of it.
    pub rect: [f32; 4],
    pub what: What,
}

/// What a [`View`] showed. Paths are those in [`Shown::directory`].
#[derive(Clone, PartialEq)]
pub enum What {
    /// The text of a file, line by line. Only what was to be seen of it is here, so that a large file costs no more than a
    /// small one.
    Lines {
        path: String,
        /// Another number for each other text.
        version: u64,
        rows: Vec<Row>,
        /// The beginning of each of these lines, from that of the first row on, one below the other.
        words: Arc<str>,
    },
    /// A file in a view that has no lines, such as formatted Markdown or a table.
    File {
        path: String,
    },
    /// A picture. The rectangle is that of the picture itself.
    Picture {
        path: String,
    },
    /// A web page, by the address that its tab was opened with. `None` for a page with the user's own sign-ins, or with an
    /// address that nobody may know: it never comes here.
    Page {
        address: Option<String>,
    },
    /// A web page of the project, by the file that its tab was opened with.
    OwnPage {
        path: String,
    },
    Terminal {
        name: String,
    },
    Folder,
    Changes,
    Chat,
}

/// A line of a file on screen. A long one can have several.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// In the window, in points.
    pub top: f32,
    pub bottom: f32,
    /// Counted from 1.
    pub line: u32,
}

/// The last ten minutes.
#[derive(Default)]
pub struct Record {
    all: VecDeque<Shown>,
}

impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Record({})", self.all.len())
    }
}

impl Record {
    /// Writes down what is on screen now. Call it with each frame: what didn't change costs nothing.
    pub fn note(&mut self, shown: Shown) {
        let now = shown.at;
        let same = |last: &Shown| {
            (last.window, &last.directory, &last.views) == (shown.window, &shown.directory, &shown.views)
        };
        if !self.all.back().is_some_and(same) {
            // The clock of the computer can be set back. What was written down after that would be out of order.
            self.all.retain(|before| before.at <= now);
            self.all.push_back(shown);
        }
        // The last one before that time still says what was on screen then.
        while self.all.len() > MOST || self.all.get(1).is_some_and(|second| second.at <= now - REMEMBERS) {
            self.all.pop_front();
        }
    }

    /// Everything that was on screen between `from` and `until`, in order. `None` when that isn't known from its start.
    pub fn between(&self, from: Time, until: Time) -> Option<impl Iterator<Item = &Shown>> {
        let first = self.all.iter().rposition(|shown| shown.at <= from)?;
        Some(self.all.range(first..).take_while(move |shown| shown.at <= until))
    }

    /// The version of the file `path` that was shown last.
    pub fn latest(&self, directory: &str, path: &str) -> Option<u64> {
        let views = self.all.iter().rev().filter(|shown| shown.directory == directory).flat_map(|shown| &shown.views);
        let mut versions = views.filter_map(|view| match &view.what {
            What::Lines { path: one, version, .. } if one == path => Some(*version),
            _ => None,
        });
        versions.next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(at: Time, name: &str) -> Shown {
        let view = View { rect: [0.0; 4], what: What::Terminal { name: name.into() } };
        Shown { at, window: [800.0, 600.0], larger: 1.0, directory: "/lighthouse".into(), views: vec![view] }
    }

    fn times(record: &Record) -> Vec<Time> {
        record.all.iter().map(|shown| shown.at).collect()
    }

    #[test]
    fn only_changes_are_written_down() {
        let mut record = Record::default();
        for (at, name) in [(1, "a"), (2, "a"), (3, "b"), (4, "b"), (5, "a")] {
            record.note(shown(at, name));
        }
        assert_eq!(times(&record), [1, 3, 5]);
    }

    #[test]
    fn it_forgets_after_ten_minutes_but_not_what_is_still_on_screen() {
        let mut record = Record::default();
        record.note(shown(0, "a"));
        record.note(shown(1000, "b"));
        record.note(shown(REMEMBERS + 999, "b"));
        assert_eq!(times(&record), [0, 1000]);
        record.note(shown(REMEMBERS + 1000, "b"));
        assert_eq!(times(&record), [1000], "b is on screen for ten minutes now, and a is forgotten");
        record.note(shown(3 * REMEMBERS, "c"));
        assert_eq!(times(&record), [1000, 3 * REMEMBERS]);
        assert!(record.between(999, 2000).is_none(), "what was there before isn't known any more");
    }

    #[test]
    fn it_never_grows_without_an_end() {
        let mut record = Record::default();
        (0..10_000).for_each(|at| record.note(shown(at, &at.to_string())));
        assert_eq!(record.all.len(), MOST);
    }

    #[test]
    fn a_clock_that_was_set_back_leaves_no_wrong_order() {
        let mut record = Record::default();
        [(100, "a"), (200, "b"), (150, "c")].into_iter().for_each(|(at, name)| record.note(shown(at, name)));
        assert_eq!(times(&record), [100, 150]);
    }

    #[test]
    fn between_begins_with_what_was_there_already() {
        let mut record = Record::default();
        [(10, "a"), (20, "b"), (30, "c")].into_iter().for_each(|(at, name)| record.note(shown(at, name)));
        let at = |from, until| record.between(from, until).map(|all| all.map(|shown| shown.at).collect::<Vec<_>>());
        assert_eq!(at(15, 25), Some(vec![10, 20]));
        assert_eq!(at(20, 20), Some(vec![20]));
        assert_eq!(at(99, 99), Some(vec![30]));
        assert_eq!(at(9, 25), None);
    }

    #[test]
    fn it_prints_nothing_of_what_was_shown() {
        let mut record = Record::default();
        record.note(shown(1, "secret"));
        assert_eq!(format!("{record:?}"), "Record(1)");
    }
}
