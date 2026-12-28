//! Pages are drawn in square tiles by the process with the engine. This decides which ones a view needs.

use std::collections::HashSet;
use std::ops::Range;

use reader_core::Rect;
use rune::{Color, Pixels};

use super::camera::{Camera, VisKey};
use super::layout::Layout;
use crate::wire::{TILE, Tile};

/// The longest side of a page's preview, in pixels.
const PREVIEW: f32 = 640.0;

/// The preview of a page: small, whatever the zoom and however large the page is.
pub fn preview(layout: &Layout, page: usize) -> Tile {
    let size = layout.sizes[page];
    let scale = (PREVIEW / size.w.max(size.h).max(1.0)).min(1.5);
    Tile { page, scale: Tile::quantize(scale), part: None }
}

/// How large `tile` is at most, in pixels.
pub fn largest(layout: &Layout, tile: Tile) -> (u32, u32) {
    let size = layout.sizes[tile.page];
    let whole = [size.w, size.h].map(|side| (side * tile.scale()).ceil().max(1.0) as u32);
    let [w, h] = match tile.part {
        Some((column, row)) => {
            [whole[0].saturating_sub(column * TILE).min(TILE), whole[1].saturating_sub(row * TILE).min(TILE)]
        }
        None => whole,
    };
    (w, h)
}

/// Where `tile` stands on its page, in points of the window at `zoom`, when it is `size` pixels large.
pub fn place(tile: Tile, (w, h): (u32, u32), zoom: f32) -> Rect {
    let k = zoom / tile.scale();
    let (column, row) = tile.part.unwrap_or_default();
    Rect::from_xywh((column * TILE) as f32 * k, (row * TILE) as f32 * k, w as f32 * k, h as f32 * k)
}

/// The tiles of the page at `page_rect` that meet `view`.
fn parts(page: usize, page_rect: Rect, view: Rect, zoom: f32, scale: u32) -> Vec<Tile> {
    let seen = page_rect.intersect(&view);
    if seen.is_empty() {
        return Vec::new();
    }
    let k = scale as f32 / 256.0 / zoom;
    let side = TILE as f32;
    let whole = [(page_rect.width() * k).ceil(), (page_rect.height() * k).ceil()];
    let range = |from: f32, to: f32, whole: f32| {
        ((from * k / side).floor().max(0.0) as u32)..((to * k).min(whole) / side).ceil() as u32
    };
    let columns = range(seen.x0 - page_rect.x0, seen.x1 - page_rect.x0, whole[0]);
    let rows = range(seen.y0 - page_rect.y0, seen.y1 - page_rect.y0, whole[1]);
    rows.flat_map(|row| columns.clone().map(move |column| Tile { page, scale, part: Some((column, row)) })).collect()
}

/// What a view needs.
pub struct Plan {
    /// The most urgent first.
    pub tiles: Vec<Tile>,
    /// The sharp ones on screen.
    pub sharp: HashSet<Tile>,
    pub seen: Range<usize>,
}

/// What to draw for a view of `layout` that is scrolled to `scroll`: what is on screen, and a little around it. All of it
/// is kept, so nothing is drawn twice while the view rests.
pub fn plan(layout: &Layout, scroll: [f32; 2], size: [f32; 2], scale: f32) -> Plan {
    let zoom = layout.zoom;
    let pixels = Tile::quantize(zoom * scale);
    let view = Rect::from_xywh(scroll[0], scroll[1], size[0], size[1]);
    let seen = layout.range(view.y0, view.y1);
    let in_view = |view: Rect| {
        let pages = layout.range(view.y0, view.y1);
        pages.flat_map(move |page| parts(page, layout.page_rect(page), view, zoom, pixels))
    };
    // From the middle out.
    let half = TILE as f32 / scale * 0.5;
    let mut sharp: Vec<Tile> = in_view(view.inflate(half, half)).collect();
    let middle = view.center();
    let away = |tile: &Tile| {
        let (page, at) = (layout.page_rect(tile.page), place(*tile, (TILE, TILE), zoom).center());
        (page.x0 + at.x - middle.x).powi(2) + (page.y0 + at.y - middle.y).powi(2)
    };
    sharp.sort_by(|a, b| away(a).total_cmp(&away(b)));

    let near = layout.range(view.y0 - size[1], view.y1 + size[1]);
    let ahead = Rect::new(view.x0, view.y0 - size[1] * 0.5, view.x1, view.y1 + size[1] * 0.5);
    // Previews are quick, and everything else is drawn over them.
    let all = seen.clone().map(|page| preview(layout, page)).chain(sharp.iter().copied());
    let all = all.chain(near.map(|page| preview(layout, page))).chain(in_view(ahead));
    let mut once = HashSet::new();
    Plan { tiles: all.filter(|tile| once.insert(*tile)).collect(), sharp: sharp.into_iter().collect(), seen }
}

/// A tile on the screen.
pub struct Shown {
    pub size: (u32, u32),
    pub colors: Colors,
    /// Drawing it was stopped, because it took too much.
    pub cut: bool,
}

pub enum Colors {
    One(Color),
    All(Pixels),
}

impl Colors {
    pub fn one([r, g, b, a]: [u8; 4]) -> Colors {
        // Rune keeps colors in linear light, and takes the bytes of a picture apart in the same way.
        let [r, g, b] = [r, g, b].map(|value| rune::color::srgb_decode(f32::from(value) / 255.0));
        Colors::One(Color { r, g, b, a: f32::from(a) / 255.0 })
    }
}

/// What needs the view drawn anew when it changes while scrolling: the pages on screen, the one in view, and which half
/// of a tile its corner is in.
pub fn vis_key(view: &Camera, size: [f32; 2], scale: f32) -> VisKey {
    let seen = view.layout.range(view.scroll[1], view.scroll[1] + size[1]);
    let cell = TILE as f32 / scale.max(0.1) * 0.5;
    VisKey {
        first: seen.start,
        last: seen.end,
        current: view.current_page(size),
        cell: ((view.scroll[0] / cell).floor() as i32, (view.scroll[1] / cell).floor() as i32),
    }
}
