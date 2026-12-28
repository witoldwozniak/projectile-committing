//! Search in a document: the matches are found away from the window's thread, page by page from the one in view on.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use reader_core::{CancelToken, Document, FindEvent, FindRequest, Query, SearchHit, SearchOptions};
use rune::Waker;
use rune::time::Instant;

use super::background::{Lane, spawn};

/// How long the matches of the words before stay when the new ones have none yet.
const HOLD: Duration = Duration::from_millis(150);

enum Found {
    /// A page and how many matches it has.
    Page(usize, usize),
    /// Where the matches of a page are.
    Places(usize, Vec<SearchHit>),
    Done(reader_core::Result<()>),
}

#[derive(Default)]
pub struct Search {
    pub query: String,
    /// Why it stopped early.
    pub problem: Option<String>,
    /// How many matches each page has, for those with any.
    pages: BTreeMap<usize, usize>,
    /// The match that is marked: its page, and which it is there.
    pub current: Option<(usize, usize)>,
    /// Where the matches are, on the pages that were asked for.
    places: HashMap<usize, Vec<SearchHit>>,
    asked: HashSet<usize>,
    running: Option<Running>,
    found: Option<Receiver<Found>>,
    resolve: Option<Lane<usize>>,
    pub done: bool,
    /// The marked match has to be looked up before the view can go to it.
    awaits: bool,
    /// The search for newer words, which takes this one's place with its first match.
    pub next: Option<(Box<Search>, Instant)>,
}

/// What came of a search since the last frame.
#[derive(Default)]
pub struct Heard {
    pub news: bool,
    /// The first match is there.
    pub first: bool,
    /// The page of the marked match and how far down it is, when that is known only now.
    pub place: Option<(usize, f32)>,
}

/// Ends the work of a search when nobody needs it any more.
struct Running(CancelToken);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Search {
    pub fn hits_on(&self, page: usize) -> &[SearchHit] {
        self.places.get(&page).map_or(&[], Vec::as_slice)
    }

    /// How many were found so far.
    pub fn total(&self) -> usize {
        self.pages.values().sum()
    }

    /// Which of all matches is marked, from 0 on.
    pub fn position(&self) -> Option<usize> {
        let (page, nth) = self.current?;
        Some(self.pages.range(..page).map(|(_, count)| count).sum::<usize>() + nth)
    }

    /// Looks up where the matches of `page` are, once.
    pub fn want(&mut self, page: usize) {
        if self.pages.contains_key(&page)
            && self.asked.insert(page)
            && let Some(lane) = &self.resolve
        {
            lane.send(page);
        }
    }

    /// Searches `doc` from the page `from` on. Without words it only ends the search before.
    pub fn start(&mut self, doc: &Document, words: String, from: usize, waker: Waker) {
        // Those of the words before stay on screen until there is something new. Nothing looks for more of them.
        self.next = None;
        (self.running, self.found, self.resolve) = (None, None, None);
        if words.trim().is_empty() {
            *self = Search::default();
            return;
        }
        let query = match Query::new(&words, SearchOptions::default()) {
            Ok(query) => query,
            Err(problem) => {
                *self = Search { query: words, problem: Some(problem.message), done: true, ..Search::default() };
                return;
            }
        };
        let (send, found) = channel();
        let cancel = CancelToken::new();
        let resolve = {
            let (doc, query, send, cancel, waker) =
                (doc.clone(), query.clone(), send.clone(), cancel.clone(), waker.clone());
            Lane::new("pdf-places", move |page: usize| {
                // A page that can't be read has no marks. The search itself says what is wrong with it.
                let places = places(&doc, &query, page).unwrap_or_default();
                let heard = !cancel.is_cancelled() && send.send(Found::Places(page, places)).is_ok();
                waker();
                heard
            })
        };
        let next = Search {
            query: words,
            running: Some(Running(cancel.clone())),
            found: Some(found),
            resolve: Some(resolve),
            ..Search::default()
        };
        self.next = Some((Box::new(next), Instant::now()));
        let doc = doc.clone();
        spawn("pdf-search", move || {
            let request = FindRequest { start: from, ..FindRequest::new(query) };
            let ended = doc.find(&request, &cancel, |event| match event {
                FindEvent::Page(page) => {
                    let heard = send.send(Found::Page(page.page, page.count)).is_ok();
                    waker();
                    heard
                }
                FindEvent::Progress(_) => true,
            });
            // Nobody listens any more when the words changed.
            send.send(Found::Done(ended.map(drop))).ok();
            waker();
        });
    }

    /// Whether it is still looking up where the marked match is.
    pub fn looks_up(&self) -> bool {
        self.awaits
    }

    /// Takes in what was found. `seen` are the pages on screen.
    pub fn drain(&mut self, seen: RangeInclusive<usize>, pages: usize) -> Heard {
        let search = self.next.as_ref().map_or(&*self, |(next, _)| next);
        let Some(found) = &search.found else { return Heard::default() };
        let found: Vec<Found> = found.try_iter().collect();
        if found.is_empty() {
            return Heard::default();
        }
        if let Some((next, started)) = self.next.take() {
            let nothing_yet = !found.iter().any(|found| matches!(found, Found::Page(..) | Found::Done(_)));
            if nothing_yet && started.elapsed() < HOLD {
                self.next = Some((next, started));
                return Heard::default();
            }
            *self = *next;
        }
        let mut first = false;
        for found in found {
            match found {
                Found::Page(page, count) => {
                    assert!(page < pages, "a match on page {page} of {pages}");
                    first |= self.pages.is_empty();
                    self.pages.insert(page, count);
                    if seen.contains(&page) {
                        self.want(page);
                    }
                }
                Found::Places(page, places) => {
                    self.places.insert(page, places);
                }
                Found::Done(ended) => {
                    self.done = true;
                    self.problem = ended.err().map(|problem| problem.message);
                }
            }
        }
        let place = self.awaits.then(|| self.top()).flatten();
        self.awaits &= place.is_none();
        Heard { news: true, first: first && self.current.is_none(), place }
    }

    /// The page of the marked match and how far down it is, once that was looked up.
    fn top(&self) -> Option<(usize, f32)> {
        let (page, nth) = self.current?;
        Some((page, self.places.get(&page)?.get(nth).and_then(|hit| hit.rects.first()).map_or(0.0, |rect| rect.y0)))
    }

    /// Marks the next match or the one before, seen from `page`. Returns its page and how far down it is, if that is
    /// known. Otherwise [`Self::drain`] brings it.
    pub fn step(&mut self, page: usize, forward: bool) -> Option<(usize, Option<f32>)> {
        let (&first, _) = self.pages.first_key_value()?;
        let (&last, &in_last) = self.pages.last_key_value()?;
        let after = |page: usize| self.pages.range(page..).next().map_or(first, |(page, _)| *page);
        let to = match self.current {
            None => (after(page), 0),
            Some((page, nth)) if forward => {
                if nth + 1 < self.pages[&page] {
                    (page, nth + 1)
                } else {
                    (after(page + 1), 0)
                }
            }
            Some((page, 0)) => {
                let before = self.pages.range(..page).next_back();
                before.map_or((last, in_last - 1), |(page, count)| (*page, count - 1))
            }
            Some((page, nth)) => (page, nth - 1),
        };
        self.current = Some(to);
        self.want(to.0);
        let top = self.top().map(|(_, top)| top);
        self.awaits = top.is_none();
        Some((to.0, top))
    }
}

fn places(doc: &Document, query: &Query, page: usize) -> reader_core::Result<Vec<SearchHit>> {
    let (_, matches) = doc.find_on_page(page, query, usize::MAX)?;
    doc.resolve_matches(page, &matches)
}
