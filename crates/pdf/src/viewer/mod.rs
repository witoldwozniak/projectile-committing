//! The pages of a document: scrolled, zoomed, searched and selected. From Darkline's viewer (`crates/rune-view` and
//! `crates/view-core` of <https://github.com/anomalyco/darkline> at `da0b75fa`, MIT or Apache 2.0), without its grid,
//! spreads, page colors and drawing on the graphics card.

mod background;
mod camera;
mod layout;
mod nav;
mod pages;
mod search;
mod tiles;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use hayro_syntax::object::Stream;
use look::{Look, motion};
use reader_core::{
    Document, Granularity, LinkTarget, NamedAction, PageLink, PageRenderer, Rect, Selection, Size, TextPage, TextPos,
    TileKey, TileKind,
};
use rune::{
    Cursor, Drag, El, GesturePhase, Key, KeyEvent, MagnifyEvent, Phase, PointerButton, PointerEvent, Tx, Waker,
    WheelEvent, col, el,
};

use background::Lane;
pub use background::spawn;
pub use camera::Fit;
use camera::{BAR_REVEAL, BAR_STRIP, Camera, fit_zoom_of};
use layout::{Layout, MAX_ZOOM, MIN_ZOOM};
use nav::History;
pub use nav::Spot;
use search::Search;
use tiles::{Plan, Shown, plan, show_landed, vis_key};

/// How many bytes of drawn pages one document keeps.
const BUDGET: usize = 64 << 20;
const ZOOM_STEPS: [f32; 15] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 16.0];
/// How far an arrow key scrolls.
const STEP: f32 = 48.0;
/// A pinch that rested this long has ended.
const PINCH_REST: Duration = Duration::from_millis(60);

/// What the pointer finds on a page. A page can take long to read, so another thread does it, and until then there is
/// nothing to select or follow on it.
struct Read {
    /// None when the text can't be read. The links work all the same.
    words: Option<Arc<TextPage>>,
    links: Vec<PageLink>,
    /// Some of it is larger than what the engine unpacks, so it isn't drawn.
    too_large: bool,
}

impl Read {
    fn new(doc: &Document, page: usize) -> Read {
        Read { words: doc.text_page(page).ok(), links: doc.links(page), too_large: too_large(doc, page) }
    }
}

/// Whether the content of `page` can't be unpacked, or one of its pictures says that it has more points than fit. The
/// engine leaves both out without a word.
fn too_large(doc: &Document, page: usize) -> bool {
    let limit = hayro_syntax::max_decoded_len();
    let pdf = doc.engine_pdf().expect("it was opened with this engine");
    let Some(page) = pdf.pages().get(page) else { return true };
    let content = match page.page_stream() {
        Some(content) => content.len() >= limit,
        None => page.raw().contains_key(b"Contents"),
    };
    let pictures = &page.resources().x_objects;
    content
        || pictures.keys().filter_map(|name| pictures.get::<Stream<'_>>(&*name)).any(|picture| {
            let side = |name: &[u8]| picture.dict().get::<u32>(name).unwrap_or(0) as usize;
            side(b"Width").saturating_mul(side(b"Height")) >= limit
        })
}

pub struct Viewer {
    doc: Document,
    sizes: Arc<Vec<Size>>,
    read: HashMap<usize, Read>,
    /// The pages that are being read.
    reading: HashSet<usize>,
    reader: Lane<usize>,
    have_read: Receiver<(usize, Read)>,
    view: Camera,
    search: Search,
    renderer: Arc<PageRenderer>,
    tiles: HashMap<TileKey, Shown>,
    waker: Waker,
    landed: Arc<AtomicBool>,
    /// The size it is drawn in, once that is known.
    size: Option<[f32; 2]>,
    /// Pixels of the screen for one point.
    scale: f32,
    /// Where to begin once the size is known.
    start: Option<Spot>,
    /// Where the pointer was last while it drags the pages.
    panning: Option<[f32; 2]>,
    /// The link under the pointer.
    over_link: Option<LinkTarget>,
    history: History,
    copied: Option<Receiver<String>>,
}

impl Viewer {
    /// Shows `doc`, which has pages of these `sizes`, from `start` on or from its beginning.
    pub fn new(doc: Document, sizes: Vec<Size>, start: Option<Spot>, waker: Waker) -> Self {
        assert!(!sizes.is_empty(), "a document without pages isn't shown");
        let renderer = Arc::new(background::page_renderer(BUDGET));
        let landed = Arc::new(AtomicBool::new(false));
        renderer.set_notify({
            let (landed, waker) = (landed.clone(), waker.clone());
            move || {
                landed.store(true, Ordering::Release);
                waker();
            }
        });
        let (send, have_read) = channel();
        let reader = Lane::new("pdf-read", {
            let (doc, waker) = (doc.clone(), waker.clone());
            move |page| {
                let heard = send.send((page, Read::new(&doc, page))).is_ok();
                waker();
                heard
            }
        });
        Self {
            doc,
            sizes: Arc::new(sizes),
            read: HashMap::new(),
            reading: HashSet::new(),
            reader,
            have_read,
            view: Camera::new(),
            search: Search::default(),
            renderer,
            tiles: HashMap::new(),
            waker,
            landed,
            size: None,
            scale: 1.0,
            start,
            panning: None,
            over_link: None,
            history: History::default(),
            copied: None,
        }
    }

    /// Runs before each frame. Returns whether something changed that is drawn.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(words) = self.copied.as_ref().and_then(|copied| copied.try_recv().ok()) {
            tx.copy(words);
            self.copied = None;
        }
        for (page, read) in self.have_read.try_iter() {
            // One that was scrolled away in the meantime is read again when it comes back.
            if self.reading.remove(&page) {
                changed |= read.too_large;
                self.read.insert(page, read);
            }
        }
        changed |= self.hear_search();
        if let Some((at, _)) = self.view.pinch_at {
            let left = PINCH_REST.saturating_sub(at.elapsed());
            if left.is_zero() {
                self.commit_pinch();
                changed = true;
            } else {
                tx.wake_after(left);
            }
        }
        if self.landed.swap(false, Ordering::AcqRel) {
            changed |= self.sync();
        }
        changed
    }

    /// Takes in what the search found, and goes to its first match. Returns whether something changed.
    fn hear_search(&mut self) -> bool {
        let seen = self.view.vis.first..=self.view.vis.last;
        let heard = self.search.drain(seen, self.pages());
        if heard.first {
            self.step_match(true);
        }
        if let (Some((page, top)), Some(size)) = (heard.place, self.size) {
            self.view.go_to(page, Some(top), size, self.scale);
            self.sync();
        }
        heard.news
    }

    /// Waits until the pages on screen are drawn, for pictures and tests.
    pub fn wait(&mut self, longest: Duration) -> bool {
        let done = self.renderer.wait_idle(longest);
        while self.sync() {}
        done
    }

    /// Waits until the search is done, for pictures and tests.
    pub fn wait_search(&mut self) {
        let started = rune::time::Instant::now();
        while self.searching() || self.search.looks_up() {
            assert!(started.elapsed() < Duration::from_secs(60), "the search ends in time");
            std::thread::sleep(Duration::from_millis(2));
            self.hear_search();
        }
    }

    // What it shows

    pub fn pages(&self) -> usize {
        self.sizes.len()
    }

    /// The size it is drawn in and the scale of the screen, once they are known.
    pub fn room(&self) -> Option<([f32; 2], f32)> {
        self.size.map(|size| (size, self.scale))
    }

    /// The page in view, from 0 on.
    pub fn page(&self) -> usize {
        self.size.map_or(0, |size| self.view.current_page(size))
    }

    pub fn zoom(&self) -> f32 {
        self.view.zoom()
    }

    pub fn fit(&self) -> Fit {
        self.view.fit
    }

    /// Where the view is, for a newer version of the same file.
    pub fn spot(&self) -> Option<Spot> {
        self.view.spot().or(self.start)
    }

    /// The match that is marked, from 0 on, and how many there are so far.
    pub fn matches(&self) -> (Option<usize>, usize) {
        (self.search.position(), self.search.total())
    }

    pub fn searching(&self) -> bool {
        self.search.next.is_some() || !(self.search.done || self.search.query.trim().is_empty())
    }

    pub fn search_problem(&self) -> Option<&str> {
        self.search.problem.as_deref()
    }

    // What the person does

    /// The place it is drawn in changed. Returns whether it has to be drawn anew.
    pub fn resize(&mut self, size: [f32; 2], scale: f32) -> bool {
        if size[0] < 1.0 || size[1] < 1.0 || (self.size == Some(size) && self.scale == scale) {
            return false;
        }
        let first = self.size.is_none();
        let page = self.page();
        let spot = self.spot();
        (self.size, self.scale) = (Some(size), scale);
        let sizes = self.sizes.clone();
        if first {
            let zoom = fit_zoom_of(&sizes, 0, self.view.fit, size).unwrap_or(1.0);
            self.view.layout = Layout::new(sizes, zoom, size, scale);
            self.view.centre_across(size);
            self.view.apply_scroll(size, scale);
            if let Some(start) = self.start.take() {
                self.view.restore_spot(start, size, scale);
            }
        } else {
            let zoom = fit_zoom_of(&sizes, page, self.view.fit, size).unwrap_or(self.view.zoom());
            self.view.layout = Layout::new(sizes, zoom, size, scale);
            let spot = spot.expect("it has a place since its first size");
            // The page keeps its place from the top. Across, a fit decides.
            self.view.restore_spot(spot, size, scale);
            if self.view.fit != Fit::None {
                self.view.centre_across(size);
                self.view.apply_scroll(size, scale);
            }
        }
        self.sync();
        true
    }

    pub fn go_to(&mut self, page: usize) {
        self.jump(page, None);
    }

    fn jump(&mut self, page: usize, top: Option<f32>) {
        let (Some(size), Some(here)) = (self.size, self.view.spot()) else { return };
        // A document can point past its own end.
        self.view.go_to(page.min(self.pages() - 1), top, size, self.scale);
        let now = self.view.spot().expect("it is laid out");
        if !here.near(&now) {
            self.history.push(here);
        }
        self.sync();
    }

    fn set_zoom(&mut self, zoom: f32) {
        let Some(size) = self.size else { return };
        self.view.fit = Fit::None;
        self.view.zoom_to(zoom, [size[0] * 0.5, size[1] * 0.5], size, self.scale);
        self.sync();
    }

    pub fn zoom_in(&mut self) {
        let next = ZOOM_STEPS.into_iter().find(|step| *step > self.zoom() * 1.01);
        next.into_iter().for_each(|zoom| self.set_zoom(zoom));
    }

    pub fn zoom_out(&mut self) {
        let next = ZOOM_STEPS.into_iter().rev().find(|step| *step < self.zoom() * 0.99);
        next.into_iter().for_each(|zoom| self.set_zoom(zoom));
    }

    pub fn set_fit(&mut self, fit: Fit) {
        self.view.fit = fit;
        let Some(size) = self.size else { return };
        let page = self.page();
        if let Some(zoom) = self.view.fit_zoom(fit, size) {
            self.view.zoom_to(zoom, [size[0] * 0.5, 0.0], size, self.scale);
            self.view.centre_across(size);
            match fit {
                Fit::Page => self.view.go_to(page, None, size, self.scale),
                _ => self.view.apply_scroll(size, self.scale),
            }
        }
        self.sync();
    }

    /// Searches from the page in view on. Nothing in `words` ends the search.
    pub fn search(&mut self, words: &str) {
        self.search.start(&self.doc, words.to_owned(), self.page(), self.waker.clone());
    }

    /// Goes to the next match, or the one before.
    pub fn step_match(&mut self, forward: bool) {
        let (Some(size), Some(here)) = (self.size, self.view.spot()) else { return };
        let page = self.page();
        let Some((page, top)) = self.search.step(page, forward) else { return };
        self.view.go_to(page, top, size, self.scale);
        let now = self.view.spot().expect("it is laid out");
        if !here.near(&now) {
            self.history.searched(here, now);
        }
        self.sync();
    }

    fn scroll_by(&mut self, dx: f32, dy: f32) -> bool {
        let Some(size) = self.size else { return false };
        self.view.pan([dx, dy], false, size, self.scale);
        self.after_pan()
    }

    /// Shows the end of the page in view and the beginning of the next, for a picture.
    pub fn scroll_to_gap(&mut self) {
        let height = self.view.layout.page_rect(self.page()).height();
        self.scroll_by(0.0, height * 0.6);
    }

    fn after_pan(&mut self) -> bool {
        let Some(size) = self.size else { return false };
        self.view.show_bars();
        let changed = vis_key(&self.view, size, self.scale) != self.view.vis;
        if changed {
            self.sync();
        }
        changed
    }

    fn pinch(&mut self, delta: f32, at: [f32; 2]) {
        let Some(size) = self.size else { return };
        let zoom = self.view.zoom();
        let before = self.view.pinch;
        let now = (before * (1.0 + delta)).clamp(MIN_ZOOM / zoom, MAX_ZOOM / zoom);
        let offset = self.view.offset.get();
        let under = [(at[0] - offset[0]) / before, (at[1] - offset[1]) / before];
        self.view.pinch = now;
        let free = [at[0] - now * under[0], at[1] - now * under[1]];
        let (_, _, lands) = self.view.pinched(now, free, at, size, self.scale);
        self.view.offset.snap([free[0] + lands[0] - at[0], free[1] + lands[1] - at[1]]);
        self.view.scale.set(now);
        self.view.pinch_at = Some((rune::time::Instant::now(), at));
    }

    fn commit_pinch(&mut self) {
        let (Some(size), Some((_, at))) = (self.size, self.view.pinch_at.take()) else { return };
        if (self.view.pinch - 1.0).abs() < 1e-4 {
            return;
        }
        let (layout, scroll, _) = self.view.pinched(self.view.pinch, self.view.offset.get(), at, size, self.scale);
        (self.view.layout, self.view.scroll, self.view.fit) = (layout, scroll, Fit::None);
        self.view.apply_scroll(size, self.scale);
        self.sync();
    }

    fn step_history(&mut self, back: bool) -> bool {
        let (Some(size), Some(here)) = (self.size, self.view.spot()) else { return false };
        let history = &mut self.history;
        let Some(to) = (if back { history.back(here) } else { history.forward(here) }) else { return false };
        self.view.restore_spot(to, size, self.scale);
        self.sync();
        true
    }

    fn select_all(&mut self) {
        let end = TextPos::new(self.pages() - 1, usize::MAX);
        self.view.selection = Some(Selection {
            anchor_start: TextPos::new(0, 0),
            anchor_end: end,
            focus: end,
            granularity: Granularity::Char,
        });
    }

    /// Copies what is selected. Reading it can take a while when it is a whole book.
    fn copy(&mut self) -> bool {
        let Some(selection) = self.view.selection.filter(|selection| !selection.is_empty()) else { return false };
        let (send, copied) = channel();
        self.copied = Some(copied);
        let (doc, waker) = (self.doc.clone(), self.waker.clone());
        spawn("pdf-copy", move || {
            if let Ok(words) = doc.selection_text(&selection) {
                // The document may be closed by now.
                send.send(words).ok();
                waker();
            }
        });
        true
    }

    /// Asks for the pages that the view needs, and shows those that are drawn. Returns whether something changed.
    fn sync(&mut self) -> bool {
        let Some(size) = self.size else { return false };
        let (id, layers, scale) = (self.doc.id(), self.doc.layer_generation(), self.scale);
        let layout = &self.view.layout;
        let Plan { mut jobs, show, tiles, vis } = plan(&self.doc, layout, self.view.scroll, size, scale);
        jobs.retain(|job| !self.tiles.get(&job.key).is_some_and(|shown| shown.lent.is_some()));
        self.renderer.want(jobs);

        let seen = Rect::from_xywh(self.view.scroll[0], self.view.scroll[1], size[0], size[1]);
        let on_screen = |key: &TileKey| tiles::meets(key, layout.page_rect(key.page as usize), &seen, scale);
        let not_there = |key: &&TileKey| !self.tiles.contains_key(key);
        let missing: HashSet<u32> =
            tiles.iter().filter(|key| on_screen(key)).filter(not_there).map(|key| key.page).collect();
        let wanted = |key: &TileKey| match key.kind {
            TileKind::Preview => on_screen(key) && missing.contains(&key.page),
            TileKind::Tile { .. } => on_screen(key),
        };
        let (mut budget, mut more) = (16, false);
        let mut changed = show_landed(&mut self.tiles, &self.renderer, &show, &wanted, &mut budget, &mut more);
        if more {
            self.landed.store(true, Ordering::Release);
            (self.waker)();
        }

        let now = TileKey::quantize(layout.zoom * scale);
        let there = |key: &TileKey| self.tiles.contains_key(key);
        let incomplete: HashSet<u32> = tiles.iter().filter(|key| !there(key)).map(|key| key.page).collect();
        // Tiles of the zoom before stay until the new ones are all there.
        let gone: Vec<(TileKey, Shown)> = self
            .tiles
            .extract_if(|key, _| {
                let before = matches!(key.kind, TileKind::Tile { .. })
                    && key.scale_q != now
                    && vis.contains(&(key.page as usize))
                    && incomplete.contains(&key.page);
                !(show.contains(key) || before)
            })
            .collect();
        changed |= !gone.is_empty();
        for (key, shown) in gone {
            let kept = key.kind == TileKind::Preview || key.scale_q == now;
            if let Some(lent) = shown.lent.filter(|_| kept && !shown.provisional) {
                let data = shown.px.map_or_else(Vec::new, |pixels| pixels.replace(0, 0, Vec::new()));
                self.renderer.put(key, &lent, data);
            }
        }
        debug_assert!(self.tiles.keys().all(|key| key.doc == id && key.layers == layers));

        for page in vis.clone() {
            self.search.want(page);
            if !self.read.contains_key(&page) && self.reading.insert(page) {
                self.reader.send(page);
            }
        }
        self.read.retain(|page, _| vis.contains(page));
        self.reading.retain(|page| vis.contains(page));
        let key = vis_key(&self.view, size, scale);
        let top = self.view.layout.tops[vis.start.min(self.pages() - 1)];
        if (self.view.pinch == 1.0 && key != self.view.vis) || self.view.origin_y != top {
            self.view.vis = key;
            self.view.origin_y = top;
            self.view.apply_scroll(size, scale);
            changed = true;
        }
        changed
    }

    // Pointer and keys

    fn on_wheel(&mut self, e: &WheelEvent, tx: &mut Tx) {
        let Some(size) = self.size else { return };
        if e.mods.cmd {
            self.pinch(-e.dy / 200.0, [e.x, e.y]);
            tx.wake_after(PINCH_REST);
            return tx.live_only();
        }
        let (dx, dy) = if e.mods.shift && e.dx == 0.0 { (e.dy, 0.0) } else { (e.dx, e.dy) };
        let moved = if e.precise && !e.notch && !e.touch {
            self.view.wheel(e, [-dx, -dy], size, self.scale);
            self.after_pan()
        } else {
            self.scroll_by(-dx, -dy)
        };
        if !moved {
            tx.live_only();
        }
    }

    fn on_magnify(&mut self, e: &MagnifyEvent, tx: &mut Tx) {
        self.pinch(e.delta, [e.x, e.y]);
        if e.phase == GesturePhase::Ended && !e.wheel {
            self.commit_pinch();
        } else {
            tx.wake_after(PINCH_REST);
            tx.live_only();
        }
    }

    /// Returns whether the pointer is on a scroll bar.
    fn on_bar_hover(&mut self, p: &PointerEvent, size: [f32; 2], tx: &mut Tx) -> bool {
        if self.view.bar_press.is_some() {
            if p.pressing {
                tx.live_only();
                return true;
            }
            self.view.bar_press = None;
        }
        let near = !p.pressing && self.view.bar_at(size, p.x, p.y, BAR_REVEAL).is_some();
        let hover = if p.pressing { None } else { self.view.bar_at(size, p.x, p.y, BAR_STRIP) };
        if near != self.view.bar_near {
            self.view.bar_near = near;
            self.view.show_bars();
        }
        if hover == self.view.bar_hover {
            if hover.is_some() {
                tx.live_only();
            }
            return hover.is_some();
        }
        self.view.bar_hover = hover;
        self.view.place_bars(size);
        if hover.is_some() {
            self.over_link = None;
        }
        true
    }

    fn on_leave(&mut self, tx: &mut Tx) {
        let Some(size) = self.size else { return };
        self.over_link = None;
        if self.view.bar_press.is_some() || !self.view.bar_near && self.view.bar_hover.is_none() {
            return;
        }
        let hot = self.view.bar_hover.take().is_some();
        self.view.bar_near = false;
        self.view.place_bars(size);
        self.view.show_bars();
        if !hot {
            tx.live_only();
        }
    }

    /// Returns whether the drag belongs to a scroll bar.
    fn on_bar_drag(&mut self, d: &Drag, size: [f32; 2], tx: &mut Tx) -> bool {
        if d.phase == Phase::Down {
            if tx.button() != PointerButton::Primary {
                return false;
            }
            let Some(axis) = self.view.bar_at(size, d.x, d.y, BAR_STRIP) else { return false };
            let track = self.view.bar_track(axis, size).expect("a bar is there only with its track");
            let along = [d.x, d.y][axis] - track.start;
            let on_thumb = (track.at..=track.at + track.thumb).contains(&along);
            let grab = if on_thumb { along - track.at } else { track.thumb * 0.5 };
            (self.view.bar_press, self.view.bar_hover, self.view.bar_near) = (Some((axis, grab)), Some(axis), true);
            self.view.place_bars(size);
            self.view.show_bars();
        }
        let Some((axis, grab)) = self.view.bar_press else { return false };
        if d.phase == Phase::Up && d.cancelled {
            self.view.clear_bar(size);
            return true;
        }
        let mut moved = false;
        if let Some(track) = self.view.bar_track(axis, size) {
            let mut by = [0.0; 2];
            by[axis] = track.scroll_at([d.x, d.y][axis] - grab) - self.view.scroll[axis];
            moved = by[axis] != 0.0 && self.scroll_by(by[0], by[1]);
        }
        match d.phase {
            Phase::Up => {
                self.view.bar_press = None;
                self.view.bar_hover = self.view.bar_at(size, d.x, d.y, BAR_STRIP);
                self.view.bar_near = self.view.bar_at(size, d.x, d.y, BAR_REVEAL).is_some();
                self.view.place_bars(size);
                self.view.show_bars();
            }
            Phase::Move if !moved => tx.live_only(),
            _ => {}
        }
        true
    }

    /// Dragging with the middle button moves the pages. Returns whether the drag is one of those.
    fn on_pan_drag(&mut self, d: &Drag, tx: &mut Tx) -> bool {
        if d.phase == Phase::Down {
            self.panning = (tx.button() == PointerButton::Middle).then_some([d.x, d.y]);
            return self.panning.is_some();
        }
        let Some(from) = self.panning else { return false };
        let moved = self.scroll_by(from[0] - d.x, from[1] - d.y);
        self.panning = (d.phase != Phase::Up).then_some([d.x, d.y]);
        if self.panning.is_some() && !moved {
            tx.live_only();
        }
        true
    }

    fn link_at(&self, x: f32, y: f32) -> Option<LinkTarget> {
        if self.view.pinch != 1.0 {
            return None;
        }
        let (page, at) = self.view.hit_page(x, y);
        let on = |link: &&PageLink| {
            let [x0, y0, x1, y1] = link.rect;
            (x0..=x1).contains(&at.x) && (y0..=y1).contains(&at.y)
        };
        self.read.get(&page)?.links.iter().find(on).map(|link| link.target.clone())
    }

    fn on_move(&mut self, p: &PointerEvent, tx: &mut Tx) {
        let Some(size) = self.size else { return };
        if self.on_bar_hover(p, size, tx) {
            return;
        }
        if p.pressing || self.panning.is_some() {
            return tx.live_only();
        }
        let over = self.link_at(p.x, p.y);
        if over == self.over_link {
            tx.live_only();
        }
        self.over_link = over;
    }

    /// Selects, or follows a link. Returns one that leads out of the document.
    fn on_drag(&mut self, d: &Drag, tx: &mut Tx) -> Option<LinkTarget> {
        let size = self.size?;
        if self.on_bar_drag(d, size, tx)
            || self.on_pan_drag(d, tx)
            || tx.button() != PointerButton::Primary
            || self.view.pinch != 1.0
        {
            return None;
        }
        let (page, at) = self.view.hit_page(d.x, d.y);
        let words = self.read.get(&page).and_then(|read| read.words.clone());
        match d.phase {
            Phase::Down => {
                let granularity = match d.clicks {
                    0 | 1 => Granularity::Char,
                    2 => Granularity::Word,
                    _ => Granularity::Line,
                };
                self.view.selection = words.and_then(|words| {
                    let one = granularity == Granularity::Char;
                    let from = if one { Some(words.caret_at(at)) } else { words.char_near(at) };
                    from.map(|from| Selection::start(&words, from, granularity))
                });
            }
            Phase::Move => {
                if let (Some(selection), Some(words)) = (&mut self.view.selection, words) {
                    selection.extend(&words, words.caret_at(at));
                }
            }
            Phase::Up => {
                self.view.selection.take_if(|selection| selection.is_empty());
                if self.view.selection.is_none() && d.clicks <= 1 && !d.cancelled {
                    let link = self.link_at(d.x, d.y)?;
                    return self.follow(link);
                }
            }
        }
        None
    }

    /// Goes where a link inside the document leads. Returns it when it leads elsewhere.
    fn follow(&mut self, target: LinkTarget) -> Option<LinkTarget> {
        match target {
            LinkTarget::Page { page, top } => self.jump(page, top),
            LinkTarget::Named(NamedAction::NextPage) => self.go_to(self.page() + 1),
            LinkTarget::Named(NamedAction::PrevPage) => self.go_to(self.page().saturating_sub(1)),
            LinkTarget::Named(NamedAction::FirstPage) => self.go_to(0),
            LinkTarget::Named(NamedAction::LastPage) => self.go_to(self.pages() - 1),
            LinkTarget::Named(NamedAction::GoBack) => {
                self.step_history(true);
            }
            LinkTarget::Named(NamedAction::GoForward) => {
                self.step_history(false);
            }
            other => return Some(other),
        }
        None
    }

    /// A key while the pages have the focus. Returns whether it did something.
    fn on_key(&mut self, e: &KeyEvent) -> bool {
        let Some(size) = self.size else { return false };
        let screen = (size[1] * 0.9).max(STEP);
        if e.mods.cmd && !e.mods.alt {
            let letter = match &e.key {
                Key::Text(words) if words.chars().count() == 1 => words.chars().next(),
                Key::Command(letter) => Some(*letter),
                _ => None,
            };
            match letter.map(|letter| letter.to_ascii_lowercase()) {
                Some('+' | '=') => self.zoom_in(),
                Some('-' | '_') => self.zoom_out(),
                Some('0') => self.set_fit(Fit::Width),
                Some('a') => self.select_all(),
                Some('c') => return self.copy(),
                Some('g') if self.matches().1 > 0 => self.step_match(!e.mods.shift),
                Some('[') => return self.step_history(true),
                Some(']') => return self.step_history(false),
                _ => return false,
            }
            return true;
        }
        if e.mods.cmd || e.mods.ctrl || e.mods.alt {
            return false;
        }
        match &e.key {
            Key::Down => self.scroll_by(0.0, STEP),
            Key::Up => self.scroll_by(0.0, -STEP),
            Key::Right => self.scroll_by(STEP, 0.0),
            Key::Left => self.scroll_by(-STEP, 0.0),
            Key::PageDown => self.scroll_by(0.0, screen),
            Key::PageUp => self.scroll_by(0.0, -screen),
            Key::Text(words) if words == " " => self.scroll_by(0.0, if e.mods.shift { -screen } else { screen }),
            Key::Home => {
                self.go_to(0);
                true
            }
            Key::End => {
                self.go_to(self.pages() - 1);
                true
            }
            Key::Escape => return self.view.selection.take().is_some(),
            _ => return false,
        };
        true
    }
}

/// Draws the pages. `get` finds the viewer in the window's state, unless it was closed in the meantime, and `leave`
/// gets the links that lead out of the document.
pub fn view<S: 'static>(
    look: &Look,
    viewer: &Viewer,
    key: &str,
    get: impl Fn(&mut S) -> Option<&mut Viewer> + Clone + 'static,
    leave: impl Fn(&mut S, LinkTarget, &mut Tx) + 'static,
) -> El {
    let view = &viewer.view;
    let cursor = if view.bar_press.is_some() || view.bar_hover.is_some() {
        Cursor::Default
    } else if viewer.panning.is_some() {
        Cursor::Grabbing
    } else if viewer.over_link.is_some() {
        Cursor::Pointer
    } else {
        Cursor::Text
    };
    let world = el()
        .key(format!("world-{}", viewer.doc.id()))
        .absolute(0.0, 0.0)
        .origin(0.0, 0.0)
        .size(view.layout.width, (view.layout.height - view.origin_y).max(1.0))
        .live_offset(view.offset.smooth(motion::GLIDE))
        .live_scale(&view.scale);
    let seen = viewer.size.map_or(0..0, |size| {
        let top = view.scroll[1];
        view.layout.range(top - 1.0, top + size[1] / view.pinch.min(1.0) + 1.0)
    });
    let world = world.children(seen.map(|page| pages::page(look, viewer, &viewer.doc, page)));
    let focus = key.to_owned();
    let (size, wheel, magnify, drag, moved, left, pressed) =
        (get.clone(), get.clone(), get.clone(), get.clone(), get.clone(), get.clone(), get);
    let pages = el()
        .key(key.to_owned())
        .role("document")
        .label("Pages")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .clip_soft(0.0)
        .focusable(true)
        .fill(look.sunken)
        .cursor(cursor)
        .dir(rune::Direction::Ltr)
        .on_layout_tx(move |s: &mut S, [_, _, w, h]: [f32; 4], tx: &mut Tx| {
            let scale = tx.scale();
            if !size(s).is_some_and(|viewer| viewer.resize([w, h], scale)) {
                tx.live_only();
            }
        })
        .on_wheel(move |s: &mut S, e: WheelEvent, tx: &mut Tx| {
            wheel(s).into_iter().for_each(|viewer| viewer.on_wheel(&e, tx));
            true
        })
        .on_magnify(move |s: &mut S, e: MagnifyEvent, tx: &mut Tx| {
            magnify(s).into_iter().for_each(|viewer| viewer.on_magnify(&e, tx));
            true
        })
        .pointer_buttons([PointerButton::Primary, PointerButton::Middle])
        .on_drag(move |s: &mut S, d: &mut Drag, tx: &mut Tx| {
            if d.phase == Phase::Down {
                tx.focus(&*focus, false);
            }
            if let Some(target) = drag(s).and_then(|viewer| viewer.on_drag(d, tx)) {
                leave(s, target, tx);
            }
        })
        .on_pointer_move_local(move |s: &mut S, p: PointerEvent, tx: &mut Tx| {
            moved(s).into_iter().for_each(|viewer| viewer.on_move(&p, tx));
        })
        .on_hover_change(move |s: &mut S, inside: bool, tx: &mut Tx| match left(s) {
            Some(viewer) if !inside => viewer.on_leave(tx),
            _ => tx.live_only(),
        })
        .on_key(move |s: &mut S, e: &KeyEvent, _: &mut Tx| pressed(s).is_some_and(|viewer| viewer.on_key(e)))
        .child(world);
    col().key(format!("{key}-frame")).grow(1.0).w_full().min_h(0.0).child(pages).child(pages::bars(look, view))
}

#[cfg(test)]
impl Viewer {
    pub fn selected(&self) -> Option<String> {
        self.doc.selection_text(&self.view.selection?).ok()
    }

    /// Where the top left corner of `page` is, from the top left of the pages' place.
    pub fn corner(&self, page: usize) -> (f32, f32) {
        let rect = self.view.layout.page_rect(page);
        (rect.x0 - self.view.scroll[0], rect.y0 - self.view.scroll[1])
    }

    /// How many tiles are on screen that aren't one plain color.
    pub fn drawn(&self) -> usize {
        self.tiles.values().filter(|shown| shown.px.is_some()).count()
    }

    /// Whether the text and links of the pages on screen are there.
    pub fn is_read(&self) -> bool {
        self.reading.is_empty() && !self.read.is_empty()
    }
}
