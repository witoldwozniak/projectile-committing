//! The frame of a page such as Settings or Home: its parts stand side by side in a wide window, so that the words of a line
//! and its switch stay close together, and below each other in a narrow one.
//!
//! The parts go down the first column and then down the next, as in a newspaper, and Tab follows them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use rune::{El, ScrollSpec, Tx, col, row};

use crate::{Look, space};

/// A page narrower than the first has one column, and narrower than the second two.
const COLUMNS: [f32; 2] = [980.0, 1500.0];
/// The widest that a column gets beside others, and alone.
const WIDEST: f32 = 640.0;
const ALONE: f32 = 760.0;
/// The room between two columns.
const BETWEEN: f32 = 40.0;
/// Parts change their columns only when the tallest gets this much lower by it: what one reads shouldn't jump away because
/// a line came or went.
const WORTH: f32 = 1.25;

/// A part of a page. It stays whole.
pub struct Part {
    /// Nothing else on the page has it.
    pub key: String,
    /// About how high it is, until it was drawn once.
    pub about: f32,
    pub content: El,
}

/// What is known of the pages that were drawn. The window keeps it, and hands it out through `Host::pages`.
#[derive(Default)]
pub struct Pages {
    /// How wide a page is in this window, when the window said it.
    room: Cell<Option<f32>>,
    pages: RefCell<HashMap<&'static str, Page>>,
}

#[derive(Default)]
struct Page {
    /// Where it was drawn: from the left, from above, its width and its height.
    at: Option<[f32; 4]>,
    /// Its width together with what stands beside it.
    wide: Option<f32>,
    parts: HashMap<String, [f32; 4]>,
    /// How many parts stand in each column, and which parts there were.
    columns: Vec<usize>,
    keys: Vec<String>,
    /// The column that the pointer is in. Nothing moves away from under it: no part changes its column then, and when
    /// something above grows, it is this column that keeps its place.
    pointed: Option<usize>,
    /// The part that was read when the number of columns changed, and how far below the upper edge it stood.
    reads: Option<(String, f32)>,
    /// The part that was read when it changed last. Whoever makes the window narrow and wide again finds it in its place.
    kept: Option<String>,
}

impl Pages {
    /// The window says with each frame how wide a page is.
    pub fn room(&self, width: f32) {
        self.room.set(Some(width));
    }

    /// How wide the page `page` is. Before it was drawn once nobody knows, unless the window said it.
    pub fn width(&self, page: &'static str) -> f32 {
        let drawn = || self.pages.borrow().get(page).and_then(|page| page.wide);
        self.room.get().or_else(drawn).unwrap_or(0.0)
    }

    /// How many parts stand in each of `count` columns.
    fn columns(&self, page: &'static str, count: usize, parts: &[(&str, f32)]) -> Vec<usize> {
        let mut pages = self.pages.borrow_mut();
        let page = pages.entry(page).or_default();
        let high: Vec<f32> =
            parts.iter().map(|(key, about)| page.parts.get(*key).map_or(*about, |[.., high]| *high)).collect();
        let best = split(&high, count);
        let same = page.columns.len() == best.len() && page.keys.iter().eq(parts.iter().map(|(key, _)| key));
        if !same || page.pointed.is_none() && tallest(&high, &page.columns) > tallest(&high, &best) * WORTH {
            if !page.columns.is_empty() && page.columns.len() != best.len() {
                page.reads = page.top();
                page.kept = page.reads.as_ref().map(|(key, _)| key.clone());
            }
            page.keys = parts.iter().map(|(key, _)| (*key).to_owned()).collect();
            page.columns = best;
        }
        page.columns.clone()
    }

    /// Notes where a part was drawn. Returns whether the columns may be others now.
    fn drawn(&self, page: &'static str, part: &str, at: [f32; 4], tx: &mut Tx) -> bool {
        let mut pages = self.pages.borrow_mut();
        let page = pages.entry(page).or_default();
        let before = page.parts.insert(part.to_owned(), at);
        if let Some((key, below)) = page.reads.take_if(|(key, _)| key == part) {
            tx.scroll_key_to(key, below);
        }
        before.is_none_or(|[.., high]| (high - at[3]).abs() > 1.0)
    }
}

impl Page {
    /// The part that is read on a page that is scrolled, and how far below its upper edge it begins: the first in sight in
    /// the column that the pointer is in, or the one that was read before, or the first in sight.
    fn top(&self) -> Option<(String, f32)> {
        let [_, above, _, high] = self.at?;
        let first = self.parts.get(self.keys.first()?)?;
        if first[1] >= above {
            return None;
        }
        let shows = |key: &&String| {
            self.parts.get(*key).is_some_and(|[_, y, _, h]| y + h > above + space::XL && *y < above + high)
        };
        let pointed = self.pointed.and_then(|at| {
            let before = self.columns.iter().take(at).sum();
            self.keys.iter().skip(before).take(*self.columns.get(at)?).find(shows)
        });
        let key = pointed.or_else(|| self.kept.as_ref().filter(shows)).or_else(|| self.keys.iter().find(shows))?;
        Some((key.clone(), self.parts[key][1] - above))
    }
}

/// How many columns a page has that is `width` wide.
pub fn columns(width: f32) -> usize {
    1 + COLUMNS.iter().filter(|least| width >= **least).count()
}

fn tallest(high: &[f32], columns: &[usize]) -> f32 {
    let mut parts = high.iter();
    columns.iter().map(|count| parts.by_ref().take(*count).sum()).fold(0.0, f32::max)
}

/// Puts parts that are this `high` into `count` columns, in their order, so that the tallest column is as low as it can be.
/// With fewer parts than columns, each has its own.
fn split(high: &[f32], count: usize) -> Vec<usize> {
    let count = count.min(high.len()).max(1);
    // `best[k][n]`: the first `n` parts in `k + 1` columns: how high the tallest is, and how many are in the last.
    let sum = |from: usize, to: usize| high[from..to].iter().sum::<f32>();
    let mut best: Vec<Vec<(f32, usize)>> = vec![(0..=high.len()).map(|n| (sum(0, n), n)).collect()];
    for k in 1..count {
        let row = (0..=high.len()).map(|n| {
            // Of two that are as good, the one with more in the columns before.
            let ways = (k.min(n)..=n).rev().map(|from| (best[k - 1][from].0.max(sum(from, n)), n - from));
            ways.filter(|(_, last)| *last > 0 || n <= k).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((f32::MAX, 0))
        });
        let row = row.collect();
        best.push(row);
    }
    let (mut columns, mut left) = (vec![0; count], high.len());
    for k in (0..count).rev() {
        columns[k] = if k == 0 { left } else { best[k][left].1 };
        left -= columns[k];
    }
    columns
}

/// The page `page`, which scrolls. `above` stands over all columns, and `beside` at their left and doesn't scroll; it says
/// how wide it is. A page that has it only in a wide window gives an empty one in a narrow window, so that it stays the same
/// element and keeps how far it was scrolled. `of` hands out what the window keeps.
pub fn page<S: 'static>(
    look: &Look,
    pages: &Pages,
    of: fn(&S) -> &Pages,
    key: &'static str,
    above: Option<El>,
    beside: Option<(El, f32)>,
    parts: Vec<Part>,
) -> El {
    let width = pages.width(key) - beside.as_ref().map_or(0.0, |(_, width)| *width);
    let known: Vec<(&str, f32)> = parts.iter().map(|part| (&*part.key, part.about)).collect();
    let counts = pages.columns(key, columns(width), &known);
    let widest = if counts.len() == 1 { ALONE } else { WIDEST };
    let mut parts = parts.into_iter().map(|part| {
        let name = part.key.clone();
        part.content.w_full().key(part.key).on_layout_tx(move |s: &mut S, at, tx: &mut Tx| {
            if !of(s).drawn(key, &name, at, tx) {
                tx.live_only();
            }
        })
    });
    let pointed = pages.pages.borrow().get(key).and_then(|page| page.pointed).unwrap_or(0);
    let columns = counts.iter().enumerate().map(|(at, count)| {
        let column = col().key(format!("column-{at}")).grow(1.0).flex_basis(0.0).min_w(0.0).max_w(widest);
        let column = column.on_hover_change(move |s: &mut S, over, _| {
            let mut pages = of(s).pages.borrow_mut();
            let page = pages.entry(key).or_default();
            // The next column can have it before this one hears that it left.
            if over || page.pointed == Some(at) {
                page.pointed = over.then_some(at);
            }
        });
        let column = if at == pointed { column } else { column.no_scroll_anchor() };
        column.gap(space::XL).children(parts.by_ref().take(*count))
    });
    let columns: Vec<El> = columns.collect();
    let content = row().w_full().items_start().gap(BETWEEN).children(columns);
    let content = col().w_full().padding(space::XL).gap(space::XL).children(above).child(content);
    let alone = beside.is_none();
    let page = col()
        .key(key.to_owned())
        .role("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(look.chat)
        .scroll(ScrollSpec::default())
        .scroll_margin(space::XL)
        .on_layout_tx(move |s: &mut S, at: [f32; 4], tx: &mut Tx| {
            let mut pages = of(s).pages.borrow_mut();
            let page = pages.entry(key).or_default();
            page.at = Some(at);
            if alone && page.wide.replace(at[2]) != Some(at[2]) {
                return;
            }
            tx.live_only();
        })
        .child(content);
    let Some((beside, _)) = beside else { return page.w_full() };
    row().w_full().h_full().child(beside).child(page).on_layout_tx(move |s: &mut S, at: [f32; 4], tx: &mut Tx| {
        let mut pages = of(s).pages.borrow_mut();
        if pages.entry(key).or_default().wide.replace(at[2]) == Some(at[2]) {
            tx.live_only();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every way to put `parts` into `count` columns that have at least one each.
    fn ways(parts: usize, count: usize) -> Vec<Vec<usize>> {
        if count == 1 {
            return vec![vec![parts]];
        }
        let first = 1..=parts - (count - 1);
        first
            .flat_map(|first| ways(parts - first, count - 1).into_iter().map(move |rest| [vec![first], rest].concat()))
            .collect()
    }

    #[test]
    fn no_other_way_makes_the_tallest_column_lower() {
        let mut seed = 7_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            seed >> 33
        };
        for _ in 0..500 {
            let high: Vec<f32> = (0..1 + next() % 9).map(|_| (20 + next() % 600) as f32).collect();
            for count in 1..=3 {
                let columns = split(&high, count);
                assert_eq!(columns.iter().sum::<usize>(), high.len(), "each part has a place: {high:?}");
                assert_eq!(columns.len(), count.min(high.len()));
                assert!(columns.iter().all(|parts| *parts > 0), "{high:?} in {columns:?}");
                let best =
                    ways(high.len(), columns.len()).iter().map(|way| tallest(&high, way)).fold(f32::MAX, f32::min);
                assert!((tallest(&high, &columns) - best).abs() < 0.5, "{high:?} in {columns:?}, {best}");
            }
        }
        assert_eq!(split(&[], 3), [0]);
    }

    #[test]
    fn a_part_that_grows_a_little_moves_nothing() {
        let pages = Pages::default();
        let of = |high: [f32; 4]| {
            let parts: Vec<(&str, f32)> = ["a", "b", "c", "d"].into_iter().zip(high).collect();
            pages.columns("page", 2, &parts)
        };
        assert_eq!(of([100.0, 100.0, 100.0, 100.0]), [2, 2]);
        assert_eq!(of([140.0, 100.0, 50.0, 100.0]), [2, 2], "one and three would be a little better");
        assert_eq!(of([300.0, 300.0, 50.0, 50.0]), [1, 3]);
        // Somebody is about to press something.
        pages.pages.borrow_mut().get_mut("page").unwrap().pointed = Some(1);
        assert_eq!(of([100.0, 100.0, 100.0, 300.0]), [1, 3]);
    }
}
