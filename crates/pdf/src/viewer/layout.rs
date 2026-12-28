//! Where the pages stand, one under the other, at a zoom.

use std::ops::Range;
use std::sync::Arc;

use reader_core::{Point, Rect, Size};

/// Space between pages and around them, at any zoom.
pub const GAP: f32 = 12.0;
pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;

#[derive(Clone, Default)]
pub struct Layout {
    pub zoom: f32,
    pub sizes: Arc<Vec<Size>>,
    pub tops: Vec<f32>,
    pub lefts: Vec<f32>,
    bottoms: Vec<f32>,
    /// The size of everything that can be scrolled, in points of the window.
    pub width: f32,
    pub height: f32,
}

impl Layout {
    /// Pages in the middle of `viewport`, each edge on a pixel of the screen at `scale`. An axis scrolls only where the
    /// pages don't fit: the margins around them give way first.
    pub fn new(sizes: Arc<Vec<Size>>, zoom: f32, viewport: [f32; 2], scale: f32) -> Self {
        let snap = |v: f32| (v * scale).round() / scale;
        // Tiles are drawn at steps of 1/256 (`TileKey::quantize`). A zoom on the same steps draws them pixel for pixel.
        let zoom = reader_core::TileKey::quantize(zoom * scale) as f32 / 256.0 / scale;
        let widest = sizes.iter().map(|s| s.w).fold(0.0, f32::max) * zoom;
        let gaps = GAP * sizes.len().saturating_sub(1) as f32;
        let pages = sizes.iter().map(|s| s.h * zoom).sum::<f32>() + gaps;
        let margin = |pages: f32, view: f32| ((pages - view) * 0.5).clamp(0.0, GAP);
        let width = viewport[0].max(widest + 2.0 * margin(widest, viewport[0]));
        let height = viewport[1].max(pages + 2.0 * margin(pages, viewport[1]));
        let len = sizes.len();
        let (mut tops, mut lefts, mut bottoms) =
            (Vec::with_capacity(len), Vec::with_capacity(len), Vec::with_capacity(len));
        let mut y = (height - pages) * 0.5;
        for size in sizes.iter() {
            let top = snap(y);
            tops.push(top);
            lefts.push(snap((width - size.w * zoom) * 0.5));
            bottoms.push(top + size.h * zoom);
            // Not from `top`: what is rounded there would add up over a long document.
            y += size.h * zoom + GAP;
        }
        Self { zoom, sizes, tops, lefts, bottoms, width, height }
    }

    pub fn len(&self) -> usize {
        self.tops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tops.is_empty()
    }

    pub fn page_rect(&self, page: usize) -> Rect {
        let size = self.sizes[page];
        Rect::from_xywh(self.lefts[page], self.tops[page], size.w * self.zoom, size.h * self.zoom)
    }

    /// The pages that meet the band from `y0` to `y1`.
    pub fn range(&self, y0: f32, y1: f32) -> Range<usize> {
        let first = self.bottoms.partition_point(|bottom| *bottom <= y0);
        let last = self.tops.partition_point(|top| *top < y1);
        first..last.max(first)
    }

    /// The page at the height `y`, and in a gap the nearer one.
    pub fn page_at(&self, y: f32) -> usize {
        let page = self.tops.partition_point(|top| *top <= y).saturating_sub(1);
        let in_next = page + 1 < self.len() && y > (self.bottoms[page] + self.tops[page + 1]) * 0.5;
        if in_next { page + 1 } else { page }
    }

    /// A place in the content as a page and a point on it.
    pub fn to_page(&self, at: Point) -> (usize, Point) {
        let page = self.page_at(at.y);
        (page, Point::new((at.x - self.lefts[page]) / self.zoom, (at.y - self.tops[page]) / self.zoom))
    }

    pub fn to_view(&self, page: usize, at: Point) -> Point {
        Point::new(self.lefts[page] + at.x * self.zoom, self.tops[page] + at.y * self.zoom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pages of several sizes, windows and zooms, without a crate for it.
    fn layouts() -> impl Iterator<Item = Layout> {
        let sizes =
            |count: usize| Arc::new((0..count).map(|at| Size::new(200.0 + (at * 97 % 500) as f32, 842.0)).collect());
        let zooms = [MIN_ZOOM, 0.4, 1.0, 3.3, MAX_ZOOM];
        zooms
            .into_iter()
            .flat_map(move |zoom| [1, 2, 40].map(|count| Layout::new(sizes(count), zoom, [640.0, 480.0], 1.25)))
    }

    #[test]
    fn pages_follow_each_other_inside_the_content() {
        for layout in layouts() {
            for page in 0..layout.len() {
                let rect = layout.page_rect(page);
                assert!(rect.x0 >= 0.0 && rect.x1 <= layout.width + 1.0 && rect.y1 <= layout.height + 1.0);
                assert!(page == 0 || rect.y0 >= layout.page_rect(page - 1).y1 + GAP - 1.0);
            }
        }
    }

    #[test]
    fn a_point_on_a_page_comes_back_from_the_view() {
        for layout in layouts() {
            for page in 0..layout.len() {
                let there = layout.to_view(page, Point::new(50.0, 400.0));
                let (back, at) = layout.to_page(there);
                assert_eq!(back, page);
                assert!((at.x - 50.0).abs() < 0.2 && (at.y - 400.0).abs() < 0.2, "{at:?}");
                assert!(layout.range(there.y, there.y + 1.0).contains(&page));
            }
        }
    }
}
