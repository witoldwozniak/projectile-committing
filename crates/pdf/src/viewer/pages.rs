//! Draws a page: its paper, its tiles, what the search found and what is selected.

use std::cell::Cell;

use look::{Look, corner, motion, space, text};
use reader_core::Rect;
use rune::{El, Spring, Tx, col, el};

use super::Viewer;
use super::camera::{BAR_W, BAR_W_HOT, Camera};
use super::tiles::{self, Colors, Shown, preview};
use crate::address;
use crate::process::End;
use crate::wire::{Missing, Tile};

/// So many matches, places of the selection and links are drawn at once, on all pages together. Each is an element, and a
/// frame has to be done in time. No ordinary text has that many on screen.
pub const MOST: usize = 2_000;

fn place(e: El, r: Rect) -> El {
    e.absolute(r.x0, r.y0).size(r.width(), r.height())
}

/// `rect` of a page, in points of the window.
fn scaled(rect: &Rect, zoom: f32) -> Rect {
    Rect::new(rect.x0 * zoom, rect.y0 * zoom, rect.x1 * zoom, rect.y1 * zoom)
}

fn show(e: El, shown: &Shown) -> El {
    match &shown.colors {
        Colors::All(pixels) => e.pixels(pixels),
        Colors::One(color) => e.fill(*color),
    }
}

/// What is said about a page that ended its process.
fn why(end: End) -> &'static str {
    match end {
        End::Slow => "This page takes too long.",
        End::Memory => "This page needs too much memory.",
        End::Failed | End::NotStarted => "This page can't be drawn.",
    }
}

pub fn page<S: 'static>(
    look: &Look,
    viewer: &Viewer,
    key: &str,
    at: usize,
    marks: &Cell<usize>,
    again: &(impl Fn(&mut S, usize) + Clone + 'static),
) -> El {
    let (view, zoom) = (&viewer.view, viewer.view.zoom());
    let rect = view.layout.page_rect(at);
    let whole = || el().absolute(0.0, 0.0).size(rect.width(), rect.height());
    let mut e = el()
        .key(format!("page-{at}"))
        .role("img")
        .label(format!("Page {}", at + 1))
        .absolute(rect.x0, rect.y0 - view.origin_y)
        .size(rect.width(), rect.height())
        // Paper is white in both sets of colors.
        .fill(look.on_fill)
        .motion(Spring::NONE);
    // The preview is there first, and the sharp tiles come over it.
    if let Some(shown) = viewer.tiles.get(&preview(&view.layout, at)) {
        e = e.child(show(whole(), shown));
    }
    let now = Tile::quantize(zoom * viewer.scale);
    let of_page = |tile: &Tile| tile.page == at && tile.part.is_some();
    let mut parts: Vec<_> = viewer.tiles.iter().filter(|(tile, _)| of_page(tile)).collect();
    // Those of the zoom before stay under the new ones until all of them are there.
    parts.sort_by_key(|(tile, _)| (tile.scale == now, tile.part));
    e = e.children(parts.into_iter().map(|(tile, shown)| {
        let key = format!("t{}-{:?}", tile.scale, tile.part);
        show(place(el().key(key), tiles::place(*tile, shown.size, zoom)), shown)
    }));
    // What is out of sight isn't drawn, and of the rest only as much as there is time for.
    let size = viewer.size.unwrap_or_default();
    let sight = Rect::from_xywh(view.scroll[0] - rect.x0, view.scroll[1] - rect.y0, size[0], size[1]);
    let sight = sight.inflate(size[0] * 0.5, size[1] * 0.5);
    let drawn = |place: &Rect| {
        let left = marks.get();
        let drawn = left > 0 && place.inflate(1.0, 1.0).intersects(&sight);
        marks.set(left - usize::from(drawn));
        drawn
    };
    // The marked one comes first, so that it is always there.
    let marked = viewer.search.current.filter(|(page, _)| *page == at).map(|(_, nth)| nth);
    let hits = || viewer.search.hits_on(at);
    let first = hits().filter(|(nth, _)| Some(*nth) == marked);
    for (nth, hit) in first.chain(hits().filter(|(nth, _)| Some(*nth) != marked)) {
        let color = if Some(nth) == marked { look.news.alpha(0.45) } else { look.waits.alpha(0.4) };
        let mark = |rect: Rect| place(el(), rect.inflate(1.0, 1.0)).fill(color).radius(2.0);
        e = e.children(hit.iter().map(|rect| scaled(rect, zoom)).filter(drawn).map(mark));
        if marks.get() == 0 {
            break;
        }
    }
    if let Some(places) = viewer.selection.get(&at) {
        let mark = |rect: Rect| place(el(), rect).fill(look.accent.alpha(0.35));
        e = e.children(places.iter().map(|rect| scaled(rect, zoom)).filter(drawn).map(mark));
    }
    let read = viewer.read.get(&at);
    // For a screen reader. The pages themselves take the clicks.
    e = e.children(read.into_iter().flat_map(|read| &read.links).enumerate().filter_map(|(n, link)| {
        let [x0, y0, x1, y1] = link.place;
        let there = Some(scaled(&Rect::new(x0, y0, x1, y1), zoom)).filter(drawn)?;
        Some(place(el(), there).key(format!("link-{n}")).role("link").label(address::says(link)))
    }));
    let note = |words: &str| {
        let words = rune::text(words.to_owned()).font(text::SMALL).color(look.text);
        col()
            .absolute(space::S, space::S)
            .padding(space::S)
            .gap(space::S)
            .radius(corner::ROW)
            .fill(look.raised)
            .child(words)
    };
    if let Some(end) = viewer.trouble.get(&at) {
        let again = again.clone();
        let button = look::button(look, &format!("pdf-again-{at}-{key}"), "Try again").fill(look.selected);
        let button = button.on_press(move |s: &mut S, _: &mut Tx| again(s, at));
        e = e.child(note(why(*end)).key("trouble").child(button));
    } else if read.is_some_and(|read| read.missing == Some(Missing::Damaged)) {
        e = e.child(note("The file is damaged, so something is missing on this page.").key("damaged"));
    } else if read.is_some_and(|read| read.missing.is_some())
        || viewer.tiles.iter().any(|(tile, shown)| tile.page == at && shown.cut)
    {
        e = e.child(note("This page is too much to draw, so something is missing here.").key("cut"));
    }
    e
}

/// The scroll bars over the pages.
pub fn bars(look: &Look, view: &Camera) -> El {
    let always = !rune::system_scroll_bars().is_overlay(rune::system_scroller_overlay());
    let thumb = |key: &'static str, bar: usize, axis: usize| {
        let hot = view.bar_hover == Some(axis) || view.bar_press.is_some_and(|(pressed, _)| pressed == axis);
        let (width, fill) = if hot { (BAR_W_HOT, look.muted) } else { (BAR_W, look.muted.alpha(0.6)) };
        let e = el().key(key).absolute(0.0, 0.0).live_rect(&view.bars[bar]).radius(width * 0.5).fill(fill);
        // Seen on white paper and on the ground around it.
        let e = e.border(1.0, look.chat.alpha(0.5));
        if always { e } else { e.live_opacity(view.bars_shown.smooth(motion::TOUCH)) }
    };
    let all = el().key("bars").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    all.child(thumb("bar-y", 0, 1)).child(thumb("bar-x", 1, 0))
}
