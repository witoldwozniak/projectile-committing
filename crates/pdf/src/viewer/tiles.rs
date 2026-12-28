//! Pages are drawn in square tiles, away from the window's thread. This decides which tiles a view needs, and puts those
//! that are done on the screen.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use reader_core::{Document, PageRenderer, Rect, RenderRequest, TILE, Tile, TileJob, TileKey, TileKind};
use rune::{Color, Pixels};

use super::camera::{Camera, VisKey};
use super::layout::Layout;

/// Preview scale for a page: about 640 pixels on its long side, whatever the zoom, so one
/// preview serves every zoom and a long scroll stays cheap.
pub fn preview_scale(w: f32, h: f32) -> f32 {
    (640.0 / w.max(h).max(1.0)).clamp(0.2, 1.5)
}

/// The tile column and row ranges of `page_rect` that intersect `view` at render scale `rs`.
fn tile_bounds(page_rect: Rect, view: Rect, zoom: f32, rs: f32) -> Option<(u32, u32, u32, u32)> {
    let r = page_rect.intersect(&view);
    if r.is_empty() {
        return None;
    }
    let k = rs / zoom; // pixels per view point
    let fw = (page_rect.width() * k).ceil();
    let fh = (page_rect.height() * k).ceil();
    let t = TILE as f32;
    let c0 = (((r.x0 - page_rect.x0) * k) / t).floor().max(0.0) as u32;
    let c1 = (((r.x1 - page_rect.x0) * k).min(fw) / t).ceil() as u32;
    let r0 = (((r.y0 - page_rect.y0) * k) / t).floor().max(0.0) as u32;
    let r1 = (((r.y1 - page_rect.y0) * k).min(fh) / t).ceil() as u32;
    Some((c0, c1, r0, r1))
}

/// The tiles of `page_rect` (view points) that intersect `view` at render scale `rs`.
fn tiles_in(doc: (u64, u64), page: usize, page_rect: Rect, view: Rect, zoom: f32, rs: f32, out: &mut Vec<TileKey>) {
    let (doc, layers) = doc;
    let Some((c0, c1, r0, r1)) = tile_bounds(page_rect, view, zoom, rs) else { return };
    if c0 >= c1 || r0 >= r1 {
        return;
    }
    out.reserve((r1 - r0) as usize * (c1 - c0) as usize);
    for row in r0..r1 {
        for col in c0..c1 {
            out.push(TileKey::tile(doc, page, rs, col, row).with_layers(layers));
        }
    }
}

/// The work a view needs, in priority order, and what it shows.
pub struct Plan {
    pub jobs: Vec<TileJob>,
    pub show: HashSet<TileKey>,
    /// Sharp tiles on screen.
    pub tiles: Vec<TileKey>,
    pub vis: Range<usize>,
}

/// What to draw for a view of `doc` laid out as `l` and scrolled to `scroll`.
fn plan_view(doc: &Document, l: &Layout, scroll: [f32; 2], viewport: [f32; 2], scale: f32) -> Plan {
    let (vw, vh) = (viewport[0], viewport[1]);
    let zoom = l.zoom;
    let rs = zoom * scale;
    let half_tile = TILE as f32 / scale * 0.5;
    let view = Rect::from_xywh(scroll[0], scroll[1], vw, vh);
    let shown_view = view.inflate(half_tile, half_tile);
    let vis = l.range(view.y0, view.y1);
    let near = l.range(view.y0 - vh, view.y1 + vh);
    let id = doc.id();
    let layers = doc.layer_generation();

    // Sharp tiles on screen, from the middle out. Enumerated first so jobs and show can be
    // sized once.
    let mut tiles = Vec::new();
    for i in vis.clone() {
        tiles_in((id, layers), i, l.page_rect(i), shown_view, zoom, rs, &mut tiles);
    }
    let centre = view.center();
    let px = TILE as f32 * scale.recip();
    let tile_centre = |k: &TileKey| {
        let (TileKind::Tile { col, row }, r) = (k.kind, l.page_rect(k.page as usize)) else { return 0.0 };
        let (x, y) = (r.x0 + (col as f32 + 0.5) * px, r.y0 + (row as f32 + 0.5) * px);
        (x - centre.x).powi(2) + (y - centre.y).powi(2)
    };
    tiles.sort_by(|a, b| tile_centre(a).total_cmp(&tile_centre(b)));
    let cap = vis.len() + tiles.len() + near.len();
    let mut jobs: Vec<TileJob> = Vec::with_capacity(cap);
    let mut show: HashSet<TileKey> = HashSet::with_capacity(cap);
    let job = |k: TileKey| TileJob { doc: doc.clone(), key: k };
    let preview = |i: usize| preview_key(l, id, i, layers);
    // 1. Previews of what's on screen: fast, and the fallback everything else draws over.
    for i in vis.clone() {
        let k = preview(i);
        jobs.push(job(k));
        show.insert(k);
    }
    // 2. Sharp tiles on screen, from the middle out.
    for k in &tiles {
        jobs.push(job(*k));
        show.insert(*k);
    }
    // 3. Previews a screen above and below, then sharp tiles half a screen ahead.
    for i in near.clone() {
        if !vis.contains(&i) {
            let k = preview(i);
            jobs.push(job(k));
            show.insert(k);
        }
    }
    let ahead_view = Rect::new(view.x0, view.y0 - vh * 0.5, view.x1, view.y1 + vh * 0.5);
    for i in l.range(ahead_view.y0, ahead_view.y1) {
        let Some((c0, c1, r0, r1)) = tile_bounds(l.page_rect(i), ahead_view, zoom, rs) else { continue };
        for row in r0..r1 {
            for col in c0..c1 {
                let k = TileKey::tile(id, i, rs, col, row).with_layers(layers);
                if !show.contains(&k) {
                    jobs.push(job(k));
                }
            }
        }
    }
    Plan { jobs, show, tiles, vis }
}

/// A page's preview: about 640 pixels long whatever the zoom.
pub fn preview_key(l: &Layout, id: u64, i: usize, layers: u64) -> TileKey {
    let sz = l.sizes[i];
    TileKey::preview(id, i, preview_scale(sz.w, sz.h)).with_layers(layers)
}

/// Whether tile or preview `k` of the page at `r` meets `view` (content points).
pub fn meets(k: &TileKey, r: Rect, view: &Rect, scale: f32) -> bool {
    match k.kind {
        TileKind::Tile { col, row } => {
            let px = TILE as f32 / scale.max(0.1);
            let x0 = r.x0 + col as f32 * px;
            let y0 = r.y0 + row as f32 * px;
            Rect::new(x0, y0, x0 + px, y0 + px).intersects(view)
        }
        TileKind::Preview => r.intersects(view),
    }
}

/// Decodes a solid tile's sRGB RGBA8 bytes (`Tile::solid`) into Rune's linear sRGB `Color`,
/// matching the sRGB-to-linear decode Rune performs when sampling adjacent `Pixels` tiles.
pub fn solid_color(solid: Option<[u8; 4]>) -> rune::Color {
    solid.map_or(rune::Color::WHITE, |[r, g, b, a]| rune::Color {
        r: rune::color::srgb_decode(r as f32 / 255.0),
        g: rune::color::srgb_decode(g as f32 / 255.0),
        b: rune::color::srgb_decode(b as f32 / 255.0),
        a: a as f32 / 255.0,
    })
}

/// A bitmap the view shows, and where it sits on its page (pixels at its own scale).
pub struct Shown {
    /// The pixels, or none for a tile of one colour (`solid`), drawn as a filled rectangle.
    pub px: Option<Pixels>,
    pub solid: Color,
    /// From another zoom's display list; replaced when the exact tile lands.
    pub provisional: bool,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// The tile taken out of the renderer's cache for these pixels (its `data` moved into
    /// `px`), to give them back when the view lets go; none for a copy.
    pub lent: Option<Arc<Tile>>,
}

/// A short PDF can fit in the browser's tile budget even at a high zoom.
/// Plan the viewport first, then keep the rest at exact scale: reversing
/// direction now moves only the live offset, not a row of 1 MiB textures.
pub fn resident(l: &Layout, scale: f32) -> bool {
    if !cfg!(target_arch = "wasm32") || l.is_empty() || l.len() > 2 {
        return false;
    }
    let rs = l.zoom * scale;
    let mut tiles = 0u64;
    for &size in l.sizes.iter() {
        let (w, h) = RenderRequest::full_pixels(size, rs);
        tiles += u64::from(w.div_ceil(TILE)) * u64::from(h.div_ceil(TILE));
    }
    tiles <= 72
}

/// [`plan_view`], and all the rest of a file that is [`resident`].
pub fn plan(doc: &Document, l: &Layout, scroll: [f32; 2], viewport: [f32; 2], scale: f32) -> Plan {
    let mut p = plan_view(doc, l, scroll, viewport, scale);
    if resident(l, scale) {
        let rs = l.zoom * scale;
        let generation = doc.layer_generation();
        // Read-ahead jobs already in the queue also stay on loan to the view.
        p.show.extend(p.jobs.iter().map(|job| job.key));
        for (i, &size) in l.sizes.iter().enumerate() {
            let (w, h) = RenderRequest::full_pixels(size, rs);
            for row in 0..h.div_ceil(TILE) {
                for col in 0..w.div_ceil(TILE) {
                    let key = TileKey::tile(doc.id(), i, rs, col, row).with_layers(generation);
                    if p.show.insert(key) {
                        p.jobs.push(TileJob { doc: doc.clone(), key });
                    }
                }
            }
        }
    }
    p
}

/// What, if it changes while scrolling, needs the view rebuilt: the visible pages, the
/// current page, and which half-tile cell the view's corner is in.
pub fn vis_key(v: &Camera, viewport: [f32; 2], scale: f32) -> VisKey {
    let l = &v.layout;
    let vis = l.range(v.scroll[1], v.scroll[1] + viewport[1]);
    let cell = TILE as f32 / scale.max(0.1) * 0.5;
    VisKey {
        first: vis.start,
        last: vis.end,
        current: v.current_page(viewport),
        cell: if resident(l, scale) {
            (0, 0)
        } else {
            ((v.scroll[0] / cell).floor() as i32, (v.scroll[1] / cell).floor() as i32)
        },
    }
}

/// Make pixels of what's landed among `show` and `wanted` now, at most `budget` of them (the
/// rest set `more`). True when something new shows.
pub fn show_landed(
    tiles: &mut HashMap<TileKey, Shown>,
    renderer: &PageRenderer,
    show: &HashSet<TileKey>,
    wanted: &dyn Fn(&TileKey) -> bool,
    budget: &mut usize,
    more: &mut bool,
) -> bool {
    let mut changed = false;
    for k in show {
        let shown = tiles.get(k);
        if shown.is_some_and(|sh| !sh.provisional) || !wanted(k) {
            continue;
        }
        let Some(t) = renderer.get(k) else { continue };
        if shown.is_some() && t.provisional() {
            continue;
        }
        if *budget == 0 {
            *more = true;
            continue;
        }
        *budget -= 1;
        let (t, moved) = if t.provisional() {
            (t, None)
        } else {
            drop(t);
            let Some(mut own) = renderer.take(k) else { continue };
            let data = std::mem::take(&mut own.bitmap.data);
            (Arc::new(own), Some(data))
        };
        let lent = moved.is_some().then(|| t.clone());
        let solid = solid_color(t.solid);
        if t.solid.is_some() {
            tiles.insert(
                *k,
                Shown {
                    px: None,
                    solid,
                    provisional: t.provisional(),
                    x: t.x,
                    y: t.y,
                    w: t.bitmap.width,
                    h: t.bitmap.height,
                    lent,
                },
            );
            changed = true;
            continue;
        }
        let px = Pixels::from_rgba(t.bitmap.width, t.bitmap.height, moved.unwrap_or_else(|| t.bitmap.data.clone()));
        tiles.insert(
            *k,
            Shown {
                px: Some(px),
                solid,
                provisional: t.provisional(),
                x: t.x,
                y: t.y,
                w: t.bitmap.width,
                h: t.bitmap.height,
                lent,
            },
        );
        changed = true;
    }
    changed
}
