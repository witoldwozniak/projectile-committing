//! Draws a page: its paper, its tiles, what the search found and what is selected.

use look::{Look, corner, motion, space, text};
use reader_core::{Document, Rect, TileKey, TileKind};
use rune::{El, Spring, el};

use super::Viewer;
use super::camera::{BAR_W, BAR_W_HOT, Camera};
use super::tiles::{Shown, preview_key};

fn place(e: El, r: Rect) -> El {
    e.absolute(r.x0, r.y0).size(r.width(), r.height())
}

/// `rect` of a page, in points of the window.
fn scaled(rect: &Rect, zoom: f32) -> Rect {
    Rect::new(rect.x0 * zoom, rect.y0 * zoom, rect.x1 * zoom, rect.y1 * zoom)
}

fn show(e: El, shown: &Shown) -> El {
    match &shown.px {
        Some(pixels) => e.pixels(pixels),
        None => e.fill(shown.solid),
    }
}

fn tile(key: &TileKey, shown: &Shown, zoom: f32) -> El {
    let TileKind::Tile { col, row } = key.kind else { unreachable!("previews are drawn by `page`") };
    let k = zoom / key.scale();
    let e = el()
        .key(format!("t{}-{col}-{row}", key.scale_q))
        .absolute(shown.x as f32 * k, shown.y as f32 * k)
        .size(shown.w as f32 * k, shown.h as f32 * k);
    show(e, shown)
}

pub fn page(look: &Look, viewer: &Viewer, doc: &Document, at: usize) -> El {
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
    let preview = preview_key(&view.layout, doc.id(), at, doc.layer_generation());
    if let Some(shown) = viewer.tiles.get(&preview) {
        e = e.child(show(whole(), shown));
    } else if viewer.renderer.failed(&preview) {
        let words = rune::text("This page can't be drawn.").font(text::BODY).color(look.sunken);
        e = e.child(whole().key("failed").center().child(words));
    }
    let now = TileKey::quantize(zoom * viewer.scale);
    let of_page = |key: &TileKey| key.page as usize == at && matches!(key.kind, TileKind::Tile { .. });
    let mut tiles: Vec<_> = viewer.tiles.iter().filter(|(key, _)| of_page(key)).collect();
    // Those of the zoom before stay under the new ones until all of them are there.
    tiles.sort_by_key(|(key, _)| match key.kind {
        TileKind::Tile { col, row } => (key.scale_q == now, row, col),
        TileKind::Preview => unreachable!("left out above"),
    });
    e = e.children(tiles.into_iter().map(|(key, shown)| tile(key, shown, zoom)));
    for (n, hit) in viewer.search.hits_on(at).iter().enumerate() {
        let current = viewer.search.current == Some((at, n));
        let color = if current { look.news.alpha(0.45) } else { look.waits.alpha(0.4) };
        let mark = |rect: &Rect| place(el(), scaled(rect, zoom).inflate(1.0, 1.0)).fill(color).radius(2.0);
        e = e.children(hit.rects.iter().map(mark));
    }
    if let Some(selection) = &view.selection
        && let Some(words) = viewer.read.get(&at).and_then(|read| read.words.as_ref())
        && let Some(range) = selection.page_range(at, words.chars.len())
    {
        let mark = |rect: Rect| place(el(), scaled(&rect, zoom)).fill(look.accent.alpha(0.35));
        e = e.children(words.range_rects(range).into_iter().map(mark));
    }
    let stopped = viewer.tiles.iter().any(|(key, shown)| key.page as usize == at && shown.cut);
    if stopped || viewer.read.get(&at).is_some_and(|read| read.too_large) {
        let words = rune::text("This page is too much to draw, so something is missing here.").font(text::SMALL);
        let words =
            el().key("cut").absolute(space::S, space::S).px(space::S).py(space::XS).child(words.color(look.text));
        e = e.child(words.radius(corner::ROW).fill(look.raised));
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
