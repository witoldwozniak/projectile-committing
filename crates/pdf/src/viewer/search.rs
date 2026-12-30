//! What the search in a document found so far. The process with the engine searches, page by page from the one in view on.

use std::collections::{BTreeMap, HashMap};

use reader_core::Rect;

use crate::process::Process;
use crate::wire::Ask;

/// No page has more matches than this. A process that says so lies, and the numbers are added up.
pub const MOST: usize = 100_000_000;

/// The matches of some words.
#[derive(Default)]
struct Found {
    /// How many each page has, for those with any.
    pages: BTreeMap<usize, usize>,
    /// Where they are, on the pages that were asked for: from which match on, and the places of each.
    places: HashMap<usize, (usize, Vec<Vec<Rect>>)>,
    /// The pages whose places were asked for, and around which match.
    asked: HashMap<usize, usize>,
    done: bool,
}

#[derive(Default)]
pub struct Search {
    id: u64,
    words: String,
    shown: Found,
    /// Those of newer words, until there is one. The ones before stay on screen that long.
    next: Option<Found>,
    /// The match that is marked: its page, and which it is there.
    pub current: Option<(usize, usize)>,
    /// The marked match has to be looked up before the view can go to it.
    awaits: bool,
    /// So many pages couldn't be searched.
    pub without: usize,
}

/// What came of something that was said about the search.
#[derive(Default)]
pub struct Heard {
    /// The first match is there.
    pub first: bool,
    /// The page of the marked match and how far down it is, when that is known only now.
    pub place: Option<(usize, f32)>,
}

impl Search {
    pub fn words(&self) -> &str {
        &self.words
    }

    /// The matches on `page` whose places are here: which one each is, and where.
    pub fn hits_on(&self, page: usize) -> impl Iterator<Item = (usize, &[Rect])> {
        let hits = self.shown.places.get(&page).into_iter();
        hits.flat_map(|(first, hits)| hits.iter().enumerate().map(move |(at, hit)| (first + at, hit.as_slice())))
    }

    /// How many were found so far.
    pub fn total(&self) -> usize {
        self.shown.pages.values().sum()
    }

    /// Which of all matches is marked, from 0 on.
    pub fn position(&self) -> Option<usize> {
        let (page, nth) = self.current?;
        Some(self.shown.pages.range(..page).map(|(_, count)| count).sum::<usize>() + nth)
    }

    pub fn goes_on(&self) -> bool {
        !self.words.trim().is_empty() && (self.next.is_some() || !self.shown.done)
    }

    /// As if it weren't through, for a picture.
    pub fn seem_to_go_on(&mut self) {
        self.shown.done = false;
    }

    /// Whether it is still looking up where the marked match is.
    pub fn looks_up(&self) -> bool {
        self.awaits
    }

    /// Searches from the page `from` on. Without words it only ends the search before.
    pub fn start(&mut self, process: &Process, words: &str, from: usize) {
        self.words = words.to_owned();
        self.id += 1;
        if words.trim().is_empty() {
            process.ask(Ask::StopFinding);
            *self = Search { id: self.id, ..Search::default() };
            return;
        }
        self.next = Some(Found::default());
        process.ask(Ask::Find { id: self.id, words: self.words.clone(), from });
    }

    /// Looks up where the matches of `page` are, once.
    pub fn want(&mut self, process: &Process, page: usize) {
        if self.next.is_none() && self.shown.pages.contains_key(&page) && !self.shown.asked.contains_key(&page) {
            let around = self.current.filter(|(marked, _)| *marked == page).map_or(0, |(_, nth)| nth);
            self.shown.asked.insert(page, around);
            process.ask(Ask::Places { id: self.id, page, around });
        }
    }

    /// The newer words take over.
    fn take_over(&mut self) {
        if let Some(next) = self.next.take() {
            (self.shown, self.current, self.awaits, self.without) = (next, None, false, 0);
        }
    }

    /// `page` has `count` matches. What is said about words from before is old. `None`: it can't have so many.
    pub fn found(&mut self, id: u64, page: usize, count: usize) -> Option<Heard> {
        if !(1..=MOST).contains(&count) {
            return None;
        }
        if id != self.id {
            return Some(Heard::default());
        }
        self.take_over();
        let first = self.shown.pages.is_empty();
        self.shown.pages.insert(page, count);
        Some(Heard { first, place: None })
    }

    pub fn placed(&mut self, process: &Process, id: u64, page: usize, first: usize, places: Vec<Vec<Rect>>) -> Heard {
        if id != self.id || self.next.is_some() {
            return Heard::default();
        }
        let marked = self.current.filter(|(marked, _)| *marked == page).map(|(_, nth)| nth);
        let misses = marked.is_some_and(|nth| !(first..first + places.len()).contains(&nth));
        // Another match was marked since these were asked for. When they are the ones for it, there are no better ones.
        if misses && self.shown.asked.get(&page).copied() != marked {
            // These aren't kept, so that never two answers are on their way.
            self.shown.asked.remove(&page);
            self.want(process, page);
            return Heard::default();
        }
        self.shown.places.insert(page, (first, places));
        let place = self.awaits.then(|| self.top()).flatten();
        self.awaits &= place.is_none();
        Heard { first: false, place }
    }

    pub fn searched(&mut self, id: u64, without: usize) {
        if id == self.id {
            self.take_over();
            (self.shown.done, self.without) = (true, without);
        }
    }

    /// The page of the marked match and how far down it is, once that was looked up.
    fn top(&self) -> Option<(usize, f32)> {
        let (page, nth) = self.current?;
        let (first, places) = self.shown.places.get(&page)?;
        let rect = nth.checked_sub(*first).and_then(|at| places.get(at)?.first());
        Some((page, rect.map_or(0.0, |rect| rect.y0)))
    }

    /// Marks the next match or the one before, seen from `page`. Returns its page and how far down it is, if that is
    /// known. Otherwise [`Self::placed`] brings it.
    pub fn step(&mut self, process: &Process, page: usize, forward: bool) -> Option<(usize, Option<f32>)> {
        let pages = &self.shown.pages;
        let (&first, _) = pages.first_key_value()?;
        let (&last, &in_last) = pages.last_key_value()?;
        let after = |page: usize| pages.range(page..).next().map_or(first, |(page, _)| *page);
        let to = match self.current {
            None => (after(page), 0),
            Some((page, nth)) if forward && nth + 1 < pages[&page] => (page, nth + 1),
            Some((page, _)) if forward => (after(page + 1), 0),
            Some((page, 0)) => {
                let before = pages.range(..page).next_back();
                before.map_or((last, in_last - 1), |(page, count)| (*page, count - 1))
            }
            Some((page, nth)) => (page, nth - 1),
        };
        self.current = Some(to);
        // On a page with very many, only those around one of them are here.
        let there = |(first, places): &(usize, Vec<_>)| (*first..first + places.len()).contains(&to.1);
        if self.shown.places.get(&to.0).is_some_and(|places| !there(places)) {
            self.shown.places.remove(&to.0);
            self.shown.asked.remove(&to.0);
        }
        self.want(process, to.0);
        let top = self.top().map(|(_, top)| top);
        self.awaits = top.is_none();
        Some((to.0, top))
    }
}
