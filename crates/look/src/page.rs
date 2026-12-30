//! The frame of a page such as Settings or Home: its parts stand side by side in a wide window, so that the words of a line
//! and its switch stay close together, and below each other in a narrow one.
//!
//! The parts go down the first column and then down the next, as in a newspaper, and Tab follows them. A page that shows one
//! thing at a time has one column however wide the window is ([`column`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use rune::{El, ScrollSpec, Tx, col, row};

use crate::{Look, space};

/// A page narrower than the first has one column, and narrower than the second two.
const COLUMNS: [f32; 2] = [980.0, 1600.0];
/// The widest that a column gets beside others, and alone.
const WIDEST: f32 = 640.0;
const ALONE: f32 = 760.0;
/// The room between two columns.
const BETWEEN: f32 = 40.0;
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
    /// Its parts have their columns until it closes. That is so once each was drawn, and its height is known.
    is_settled: bool,
    /// What the user looks for on it.
    query: String,
    /// The column that the pointer is in. When something above grows, it is this one that keeps its place.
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

    /// The page shows only what fits `query` now. That is another page to whoever wrote it, which begins at the left.
    pub fn looks_for(&self, page: &'static str, query: &str) {
        let mut pages = self.pages.borrow_mut();
        let page = pages.entry(page).or_default();
        if page.query != query {
            (page.query, page.is_settled) = (query.to_owned(), false);
        }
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
        if page.columns.len() != count {
            if !page.columns.is_empty() {
                page.reads = page.top();
                page.kept = page.reads.as_ref().map(|(key, _)| key.clone()).or(page.kept.take());
            }
            page.is_settled = false;
        }
        let stands = page.stands(parts).filter(|_| page.is_settled);
        // In another order there is no way around it.
        let columns = stands.and_then(|stands| split(&high, &stands, count));
        page.columns = columns.or_else(|| split(&high, &vec![None; high.len()], count)).expect("nothing is in the way");
        page.keys = parts.iter().map(|(key, _)| (*key).to_owned()).collect();
        page.is_settled |= parts.iter().all(|(key, _)| page.parts.contains_key(*key));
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
    /// The column of each of `parts` that was there before.
    fn stands(&self, parts: &[(&str, f32)]) -> Option<Vec<Option<usize>>> {
        let columns = self.columns.iter().enumerate().flat_map(|(at, count)| std::iter::repeat_n(at, *count));
        let before: HashMap<&str, usize> = self.keys.iter().map(String::as_str).zip(columns).collect();
        let stands: Vec<Option<usize>> = parts.iter().map(|(key, _)| before.get(key).copied()).collect();
        stands.iter().any(Option::is_some).then_some(stands)
    }

    /// The part that is read on a page that is scrolled, and how far below its upper edge it begins: the first in sight in
    /// the column that the pointer is in, or the one that was read before, or the first in sight.
    fn top(&self) -> Option<(String, f32)> {
        let [_, above, _, high] = self.at?;
        let first = self.parts.get(self.keys.first()?)?;
        // In a wide window all of them may be in sight, and then only the one that was read before counts.
        let is_at_top = first[1] >= above;
        let shows = |key: &&String| {
            self.parts.get(*key).is_some_and(|[_, y, _, h]| y + h > above + space::XL && *y < above + high)
        };
        let pointed = self.pointed.and_then(|at| {
            let before = self.columns.iter().take(at).sum();
            self.keys.iter().skip(before).take(*self.columns.get(at)?).find(shows)
        });
        let kept = self.kept.as_ref().filter(shows);
        let key = if is_at_top { kept } else { pointed.or(kept).or_else(|| self.keys.iter().find(shows)) }?;
        Some((key.clone(), self.parts[key][1] - above))
    }
}

/// How many columns a page has that is `width` wide.
pub fn columns(width: f32) -> usize {
    1 + COLUMNS.iter().filter(|least| width >= **least).count()
}

/// Puts parts that are this `high` into `count` columns, in their order, so that the tallest column is as low as it can be.
/// Those that stand in a column already stay there, and then a column may stay empty. `None` when that goes against the
/// order. With fewer parts than columns, the last ones are empty.
fn split(high: &[f32], stands: &[Option<usize>], count: usize) -> Option<Vec<usize>> {
    let is_new = stands.iter().all(Option::is_none);
    let fits = |column: usize, from: usize, to: usize| {
        stands[from..to].iter().all(|stands| stands.is_none_or(|stands| stands == column))
    };
    let sum = |from: usize, to: usize| high[from..to].iter().sum::<f32>();
    // `best[k][n]`: the first `n` parts in `k + 1` columns: how high the tallest is, and how many are in the last.
    let mut best: Vec<Vec<Option<(f32, usize)>>> =
        vec![(0..=high.len()).map(|n| fits(0, 0, n).then(|| (sum(0, n), n))).collect()];
    for k in 1..count {
        let row = (0..=high.len()).map(|n| {
            // Of two that are as good, the one with more in the columns before.
            let ways = (0..=n).rev().filter(|from| fits(k, *from, n));
            let ways = ways.filter_map(|from| Some((best[k - 1][from]?.0.max(sum(from, n)), n - from)));
            ways.filter(|(_, last)| !is_new || *last > 0 || n <= k).min_by(|a, b| a.0.total_cmp(&b.0))
        });
        let row = row.collect();
        best.push(row);
    }
    let (mut columns, mut left) = (vec![0; count], high.len());
    for k in (0..count).rev() {
        columns[k] = best[k][left]?.1;
        left -= columns[k];
    }
    Some(columns)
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
    framed(look, pages, of, key, (above, beside), parts, usize::MAX)
}

/// The same with one column however wide the window is, for a page that shows one thing at a time, such as the settings.
pub fn column<S: 'static>(
    look: &Look,
    pages: &Pages,
    of: fn(&S) -> &Pages,
    key: &'static str,
    above: Option<El>,
    beside: Option<(El, f32)>,
    parts: Vec<Part>,
) -> El {
    framed(look, pages, of, key, (above, beside), parts, 1)
}

/// `most`: the most columns that it gets.
fn framed<S: 'static>(
    look: &Look,
    pages: &Pages,
    of: fn(&S) -> &Pages,
    key: &'static str,
    (above, beside): (Option<El>, Option<(El, f32)>),
    parts: Vec<Part>,
    most: usize,
) -> El {
    let width = pages.width(key) - beside.as_ref().map_or(0.0, |(_, width)| *width);
    let known: Vec<(&str, f32)> = parts.iter().map(|part| (&*part.key, part.about)).collect();
    let counts = pages.columns(key, columns(width).min(most), &known);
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
        .scroll_anchor()
        .scroll_margin(space::XL)
        .on_unmount(move |s: &mut S, _| {
            of(s).pages.borrow_mut().entry(key).or_default().is_settled = false;
        })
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

    fn tallest(high: &[f32], columns: &[usize]) -> f32 {
        let mut parts = high.iter();
        columns.iter().map(|count| parts.by_ref().take(*count).sum()).fold(0.0, f32::max)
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
                let columns = split(&high, &vec![None; high.len()], count).unwrap();
                assert_eq!((columns.len(), columns.iter().sum::<usize>()), (count, high.len()), "each has a place");
                let used = count.min(high.len());
                assert!(columns[..used].iter().all(|parts| *parts > 0), "{high:?} in {columns:?}");
                let best = ways(high.len(), used).iter().map(|way| tallest(&high, way)).fold(f32::MAX, f32::min);
                assert!((tallest(&high, &columns) - best).abs() < 0.5, "{high:?} in {columns:?}, {best}");
            }
        }
        assert_eq!(split(&[], &[], 3), Some(vec![0; 3]));
    }

    /// Draws a page with `parts` in two columns, twice, so that all heights are known, and says what stands where.
    fn divided(pages: &Pages, parts: &[(&str, f32)]) -> Vec<usize> {
        let before = pages.columns("page", 2, parts);
        for (key, high) in parts {
            pages.drawn("page", key, [0.0, 0.0, 9.0, *high], &mut Tx::default());
        }
        let columns = pages.columns("page", 2, parts);
        assert_eq!(columns.len(), before.len());
        columns
    }

    #[test]
    fn what_stands_stays_in_its_column_while_the_page_is_open() {
        let pages = Pages::default();
        let (a, b, c, d) = (("a", 100.0), ("b", 100.0), ("c", 100.0), ("d", 100.0));
        assert_eq!(divided(&pages, &[a, b, c, d]), [2, 2]);
        assert_eq!(divided(&pages, &[("a", 900.0), b, c, d]), [2, 2], "whatever grows");
        assert_eq!(divided(&pages, &[("new", 900.0), a, b, c, d]), [3, 2], "it can only stand above the others");
        assert_eq!(divided(&pages, &[a, b, ("new", 50.0), c, d]), [3, 2]);
        assert_eq!(divided(&pages, &[a, b, c, d]), [2, 2]);
        assert_eq!(divided(&pages, &[("a", 900.0), b, c, d]), [2, 2]);
        assert_eq!(divided(&pages, &[("a", 900.0), b, ("other", 50.0), c, d]), [2, 3], "where there is room");
        assert_eq!(divided(&pages, &[c, d]), [0, 2], "nothing moves over");
        assert_eq!(divided(&pages, &[d, c]), [0, 2]);
        // It opens again.
        pages.pages.borrow_mut().get_mut("page").unwrap().is_settled = false;
        assert_eq!(divided(&pages, &[c, d]), [1, 1]);
        assert_eq!(divided(&pages, &[d, c]), [1, 1], "the other order can't be helped");
        // Who looks for something sees what fits from the left on.
        assert_eq!(divided(&pages, &[c]), [0, 1]);
        pages.looks_for("page", "c");
        assert_eq!(divided(&pages, &[c]), [1, 0]);
    }

    /// Guesses are off, so before each part was drawn nothing is certain.
    #[test]
    fn a_page_is_divided_by_what_it_turns_out_to_be() {
        let pages = Pages::default();
        let guessed = [("a", 100.0), ("b", 100.0), ("c", 100.0), ("d", 100.0)];
        assert_eq!(pages.columns("page", 2, &guessed), [2, 2]);
        for (key, high) in [("a", 900.0), ("b", 100.0), ("c", 100.0), ("d", 100.0)] {
            assert!(pages.drawn("page", key, [0.0, 0.0, 9.0, high], &mut Tx::default()));
        }
        assert_eq!(pages.columns("page", 2, &guessed), [1, 3]);
    }

    /// A page of four parts, whose heights are the state.
    struct Window {
        pages: Pages,
        high: [f32; 4],
    }

    fn drawn() -> rune::Runtime<Window> {
        let view = |s: &Window, cx: &mut rune::Cx<Window>| {
            s.pages.room(cx.window_size().0);
            let parts = s.high.iter().enumerate().map(|(at, high)| {
                let content = col().h(*high).child(rune::el().key(format!("in-{at}")).size(20.0, 20.0));
                Part { key: format!("part-{at}"), about: *high, content }
            });
            let parts = parts.collect();
            col().w_full().h_full().child(page(
                &Look::dark(),
                &s.pages,
                |s: &Window| &s.pages,
                "page",
                None,
                None,
                parts,
            ))
        };
        let spec = rune::AppSpec::new("test", (1200.0, 400.0), || unreachable!("the state is made below"), view);
        let state = Window { pages: Pages::default(), high: [600.0; 4] };
        let mut drawn = spec.with_state(state).headless_runtime((1200.0, 400.0), rune::Env::new(true, 1.0));
        settle(&mut drawn);
        drawn
    }

    fn settle(drawn: &mut rune::Runtime<Window>) {
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    }

    #[test]
    fn what_the_pointer_is_on_stays_there_when_something_above_grows() {
        for (pointed, grows) in [(1, 0), (3, 0), (3, 2), (1, 2)] {
            let mut drawn = drawn();
            drawn.update(|_, tx| tx.scroll_key_to("part-1", 0.0));
            settle(&mut drawn);
            let x = drawn.find(&format!("in-{pointed}")).expect("it is drawn").0;
            drawn.pointer_move(x, 100.0);
            settle(&mut drawn);
            let place = |drawn: &rune::Runtime<Window>| drawn.find(&format!("in-{pointed}")).expect("it is drawn");
            let before = place(&drawn);
            drawn.update(|s, _| s.high[grows] += 90.0);
            settle(&mut drawn);
            let now = place(&drawn);
            assert!((now.1 - before.1).abs() < 1.0 && now.0 == before.0, "{pointed}, {grows}: {before:?}, {now:?}");
        }
    }

    #[test]
    fn the_part_that_is_read_stays_in_sight_with_other_columns() {
        for reads in [1, 2] {
            let mut drawn = drawn();
            drawn.set_viewport((800.0, 400.0), 1.0);
            settle(&mut drawn);
            drawn.update(move |_, tx| tx.scroll_key_to(format!("part-{reads}"), 30.0));
            settle(&mut drawn);
            for wide in [1200.0, 800.0, 1700.0, 800.0] {
                drawn.set_viewport((wide, 400.0), 1.0);
                settle(&mut drawn);
                let ([_, y, _, high], _) = drawn.presented(&format!("part-{reads}")).expect("it is drawn");
                assert!(y < 300.0 && y + high > 100.0, "{reads}, {wide}: {y}");
            }
        }
    }
}
