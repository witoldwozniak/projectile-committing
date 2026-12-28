//! The view on the pages: scroll, zoom, pinch and the scroll bars.

use std::time::Duration;

use look::motion;
use reader_core::{Document, Point, Selection, Size};
use rune::time::Instant;
use rune::{GesturePhase, Live, Spring, WheelEvent};

use super::layout::{GAP, Layout, MAX_ZOOM, MIN_ZOOM};
use super::nav::{Nav, Spot};

/// The spring a pull past the ends returns on (the view's offset binding).
pub const RETURN: Spring = motion::GLIDE;
/// Points of pull that show nothing, so stray motion doesn't start a stretch (WebKit's).
const SLACK: f32 = 10.0;
/// A coast that reaches an end overshoots by this many of its last deltas (before the rubber
/// band), held this long before it returns.
const BOUNCE: f32 = 6.0;
const BOUNCE_HOLD: Duration = Duration::from_millis(50);
/// A pause that ends a gesture from a device without phases (most trackpads off macOS).
const IDLE: Duration = Duration::from_millis(100);
/// Where a trackpad gesture is (`View::wheel`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gesture {
    #[default]
    Idle,
    /// The fingers are down: the axes the gesture moves (x, y), None until its first delta
    /// picks them, and for a device without phases when its last delta came.
    Fingers { axes: Option<[bool; 2]>, unphased: Option<Instant> },
    /// The coast after the fingers lifted, on their axes.
    Momentum { axes: Option<[bool; 2]> },
    /// A pull returning (`RETURN`) from the offset it was drawn at since `at`; what is left
    /// of the gesture's coast is dropped.
    Return { from: [f32; 2], at: Instant },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Width,
    Page,
    None,
}

/// The parts of the view that, when they change, need the view rebuilt (rather than only the
/// live camera values moved).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisKey {
    pub first: usize,
    pub last: usize,
    pub current: usize,
    pub cell: (i32, i32),
}

/// How far a pull of `over` points past an end shows: UIScrollView's curve, giving less the
/// further it's pulled and never past `size`, after `SLACK`.
fn band(over: f32, size: f32) -> f32 {
    let o = (over.abs() - SLACK).max(0.0);
    if o == 0.0 || size <= 0.0 { 0.0 } else { over.signum() * (1.0 - 1.0 / (o * 0.55 / size + 1.0)) * size }
}

/// The pull that shows as `b` (`band`'s inverse).
fn unband(b: f32, size: f32) -> f32 {
    if b.abs() < 0.1 || size <= 0.0 {
        return 0.0;
    }
    let s = b.abs().min(size * 0.99);
    b.signum() * (s * size / ((size - s) * 0.55) + SLACK)
}

/// What a jump leaves free above the place it goes to.
const ABOVE: f32 = 24.0;

/// The zoom at which `page` fills the view as `fit` says. One that is much wider than the others leaves them their fit.
pub fn fit_zoom_of(sizes: &[Size], page: usize, fit: Fit, viewport: [f32; 2]) -> Option<f32> {
    let size = sizes.get(page)?;
    if size.w <= 0.0 || viewport[0] <= 0.0 {
        return None;
    }
    let across = (viewport[0] - 2.0 * GAP) / size.w;
    let down = (viewport[1] - 2.0 * GAP) / size.h.max(1.0);
    let zoom = match fit {
        Fit::Width => across.min(down.max(4.0)),
        Fit::Page => across.min(down),
        Fit::None => return None,
    };
    Some(zoom.clamp(MIN_ZOOM, MAX_ZOOM))
}

/// Overlay scroll bar geometry constants. Hovered or held, the thumb grows a third and takes
/// `scrollbar_hot`: at 10 it read as a heavy capsule beside the slim resting one (#570). The
/// pointer finds it by `BAR_STRIP`, not by its width.
pub const BAR_W: f32 = 6.0;
pub const BAR_W_HOT: f32 = 8.0;
const BAR_INSET: f32 = 2.0;
pub const BAR_STRIP: f32 = 14.0;
pub const BAR_REVEAL: f32 = 20.0;
const BARS_HOLD: Duration = Duration::from_millis(800);

/// Where a scroll bar's thumb runs along its edge: the track's start and length, the thumb's
/// place on it and its length, and how far the view scrolls on that axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarTrack {
    pub start: f32,
    pub len: f32,
    pub at: f32,
    pub thumb: f32,
    pub max: f32,
}

impl BarTrack {
    /// The scroll that puts the thumb's top at `top` along the track, ends included: the pages
    /// follow the thumb 1:1 in proportion.
    pub fn scroll_at(&self, top: f32) -> f32 {
        let travel = self.len - self.thumb;
        if travel <= 0.0 {
            return 0.0;
        }
        ((top - self.start) / travel).clamp(0.0, 1.0) * self.max
    }
}

#[cfg(target_arch = "wasm32")]
struct Notch {
    start: Instant,
    from: [f32; 2],
    last: [f32; 2],
    to: [f32; 2],
}

/// What of the document the view shows: zoom, scroll, pinch and rubber band, selection, and the way back and forward.
pub struct Camera {
    pub layout: Layout,
    pub fit: Fit,
    /// The view's top-left in content points (at `layout.zoom`).
    pub scroll: [f32; 2],
    /// Content y the world element is placed from, so coordinates stay small in long files.
    pub origin_y: f32,
    /// Extra scale while a pinch is in progress (1 at rest), and when it last moved and where
    /// the fingers were.
    pub pinch: f32,
    pub pinch_at: Option<(Instant, [f32; 2])>,
    pub offset: Live<[f32; 2]>,
    pub scale: Live<f32>,
    /// How far a trackpad has pulled the view past the content's ends, in points before the
    /// rubber band's resistance: positive past the end, negative before the start. Only the
    /// live offset shows it; `scroll` stays inside the content.
    pub over: [f32; 2],
    pub gesture: Gesture,
    // Pixel wheel deltas can be smaller than one device pixel. Snap the
    // displayed position, carrying the fractional remainder into the next event.
    #[cfg(target_arch = "wasm32")]
    wheel_fraction: [f32; 2],
    #[cfg(target_arch = "wasm32")]
    notch: Option<Notch>,
    /// The overlay scroll bars' thumbs (vertical, horizontal) in the viewer's points, and how
    /// much they show.
    pub bars: [Live<[f32; 4]>; 2],
    pub bars_shown: Live<f32>,
    /// The pointer near a scroll bar's edge (it holds an overlay bar up), on a bar's strip (its
    /// axis: 0 across, 1 down), and a press holding a bar: its axis and how far down its thumb
    /// it caught it.
    pub bar_near: bool,
    pub bar_hover: Option<usize>,
    pub bar_press: Option<(usize, f32)>,
    pub selection: Option<Selection>,
    pub vis: VisKey,
    /// Back and Forward history and per-page link cache.
    pub nav: Nav,
}

impl Default for Camera {
    fn default() -> Self {
        Self::new()
    }
}

impl Camera {
    pub fn new() -> Self {
        Self {
            layout: Layout::default(),
            fit: Fit::Width,
            scroll: [0.0, 0.0],
            origin_y: 0.0,
            pinch: 1.0,
            pinch_at: None,
            offset: Live::new([0.0, 0.0]),
            scale: Live::new(1.0),
            over: [0.0, 0.0],
            gesture: Gesture::Idle,
            #[cfg(target_arch = "wasm32")]
            wheel_fraction: [0.; 2],
            #[cfg(target_arch = "wasm32")]
            notch: None,
            bars: [Live::new([0.0; 4]), Live::new([0.0; 4])],
            bars_shown: Live::new(0.0),
            bar_near: false,
            bar_hover: None,
            bar_press: None,
            selection: None,
            vis: VisKey::default(),
            nav: Nav::default(),
        }
    }

    pub fn zoom(&self) -> f32 {
        self.layout.zoom
    }

    /// Snapshot of the current position for Back/Forward navigation history.
    pub fn spot(&self) -> Option<Spot> {
        let l = &self.layout;
        if l.is_empty() {
            return None;
        }
        let page = l.page_at(self.scroll[1]);
        Some(Spot {
            page,
            at: [(self.scroll[0] - l.lefts[page]) / l.zoom, (self.scroll[1] - l.tops[page]) / l.zoom],
            zoom: l.zoom,
            fit: self.fit,
        })
    }

    /// Restore a saved [`Spot`] (Back/Forward navigation).
    pub fn restore_spot(&mut self, to: Spot, viewport: [f32; 2], scale: f32) {
        if self.layout.is_empty() {
            return;
        }
        let page = to.page.min(self.layout.len() - 1);
        let zoom = match to.fit {
            Fit::None => to.zoom,
            f => fit_zoom_of(&self.layout.sizes, page, f, viewport).unwrap_or(to.zoom),
        };
        self.fit = to.fit;
        if (zoom - self.layout.zoom).abs() > 1e-4 {
            self.layout = Layout::new(self.layout.sizes.clone(), zoom, viewport, scale);
        }
        let l = &self.layout;
        self.scroll = [l.lefts[page] + to.at[0] * l.zoom, l.tops[page] + to.at[1] * l.zoom];
        self.apply_scroll(viewport, scale);
    }

    /// The zoom a fit mode gives for a viewport.
    pub fn fit_zoom(&self, fit: Fit, viewport: [f32; 2]) -> Option<f32> {
        fit_zoom_of(&self.layout.sizes, self.current_page(viewport), fit, viewport)
    }

    /// Puts the pages' middle across in the view's.
    pub fn centre_across(&mut self, viewport: [f32; 2]) {
        self.scroll[0] = (self.layout.width - viewport[0]).max(0.0) * 0.5;
    }

    /// Clamp the scroll to the content and push it to the live offset, on whole device pixels.
    pub fn apply_scroll(&mut self, viewport: [f32; 2], scale: f32) {
        #[cfg(target_arch = "wasm32")]
        {
            self.wheel_fraction = [0.; 2];
        }
        let scale = scale.max(0.1);
        let maxx = (self.layout.width - viewport[0]).max(0.0);
        let maxy = (self.layout.height - viewport[1]).max(0.0);
        let snap = |v: f32| (v * scale).round() / scale;
        self.scroll = [snap(self.scroll[0].clamp(0.0, maxx)), snap(self.scroll[1].clamp(0.0, maxy))];
        if self.layout.width <= viewport[0] {
            self.scroll[0] = 0.0;
        }
        let to = self.shown_offset(viewport);
        if self.offset.get() != to {
            self.offset.snap(to);
        }
        self.scale.set(1.0);
        self.pinch = 1.0;
        self.place_bars(viewport);
    }

    /// The world's offset: the scroll, and any pull past the ends through the rubber band.
    fn shown_offset(&self, viewport: [f32; 2]) -> [f32; 2] {
        [
            -self.scroll[0] - band(self.over[0], viewport[0]),
            -(self.scroll[1] - self.origin_y) - band(self.over[1], viewport[1]),
        ]
    }

    /// Ease discrete wheel steps in the actual camera, so hit tests and
    /// rendered positions agree even when a press interrupts the movement.
    #[cfg(target_arch = "wasm32")]
    pub fn step_notch(&mut self, viewport: [f32; 2], scale: f32, tx: &mut rune::Tx) -> bool {
        let Some(mut n) = self.notch.take() else { return false };
        if n.last != self.scroll || self.pinch != 1. {
            return false;
        }
        let elapsed = n.start.elapsed().as_secs_f32();
        let curve = rune::WheelCurve::FAST_START_SPRING;
        for i in 0..2 {
            self.scroll[i] = if elapsed >= 0.24 { n.to[i] } else { curve.sample(n.from[i], 0., n.to[i], elapsed).0 };
        }
        self.apply_scroll(viewport, scale);
        let changed = n.last != self.scroll;
        if elapsed < 0.24 && (0..2).any(|i| (n.to[i] - self.scroll[i]).abs() * scale > 0.5) {
            n.last = self.scroll;
            self.notch = Some(n);
            tx.wake_after(Duration::ZERO);
        }
        changed
    }

    #[cfg(target_arch = "wasm32")]
    pub fn stop_notch(&mut self) {
        self.notch = None;
    }

    /// A trackpad's scroll by `d` content points.
    pub fn wheel(&mut self, e: &WheelEvent, d: [f32; 2], viewport: [f32; 2], scale: f32) {
        let now = Instant::now();
        #[cfg(target_arch = "wasm32")]
        if e.notch && !e.touch && !e.momentum {
            let mut to = self.scroll;
            if let Some(n) = self.notch.take().filter(|n| n.last == self.scroll) {
                for i in 0..2 {
                    if (n.to[i] - self.scroll[i]) * d[i] >= 0. {
                        to[i] = n.to[i];
                    }
                }
            }
            for (i, len) in [self.layout.width, self.layout.height].into_iter().enumerate() {
                to[i] = (to[i] + d[i]).clamp(0., (len - viewport[i]).max(0.));
            }
            // Begin on the input frame. Only the remaining distance eases.
            self.pan([(to[0] - self.scroll[0]) * 0.25, (to[1] - self.scroll[1]) * 0.25], false, viewport, scale);
            self.notch = Some(Notch { start: now, from: self.scroll, last: self.scroll, to });
            return;
        }
        #[cfg(target_arch = "wasm32")]
        if e.precise && !e.notch {
            self.stop_notch();
            // DOM pixel deltas already include the OS's acceleration and
            // momentum. Do not latch an axis or run another gesture curve.
            let wanted: [f32; 2] = std::array::from_fn(|i| self.scroll[i] + self.wheel_fraction[i] + d[i]);
            self.pan([wanted[0] - self.scroll[0], wanted[1] - self.scroll[1]], false, viewport, scale);
            for (i, len) in [self.layout.width, self.layout.height].into_iter().enumerate() {
                self.wheel_fraction[i] = wanted[i].clamp(0., (len - viewport[i]).max(0.)) - self.scroll[i];
            }
            return;
        }
        if e.momentum {
            match self.gesture {
                Gesture::Return { .. } => return,
                Gesture::Fingers { axes, .. } | Gesture::Momentum { axes } => self.gesture = Gesture::Momentum { axes },
                Gesture::Idle => self.gesture = Gesture::Momentum { axes: None },
            }
        } else if e.phase == GesturePhase::Began {
            self.catch(viewport, now);
            self.gesture = Gesture::Fingers { axes: None, unphased: None };
        } else if match self.gesture {
            Gesture::Fingers { unphased: Some(at), .. } => now - at > IDLE,
            Gesture::Fingers { unphased: None, .. } => false,
            _ => e.phase == GesturePhase::Moved,
        } {
            self.gesture = Gesture::Fingers { axes: None, unphased: Some(now) };
        }
        let (axes, fingers) = match &mut self.gesture {
            Gesture::Fingers { axes, unphased } => {
                let phased = unphased.is_none();
                if let Some(at) = unphased {
                    *at = now;
                }
                (axes, phased)
            }
            Gesture::Momentum { axes } => (axes, false),
            _ => return,
        };
        let max = [(self.layout.width - viewport[0]).max(0.0), (self.layout.height - viewport[1]).max(0.0)];
        if axes.is_none() && d != [0.0, 0.0] {
            let [ax, ay] = [d[0].abs(), d[1].abs()];
            *axes = Some(match [max[0] > 0.0, max[1] > 0.0] {
                [true, true] => [ax * 2.0 >= ay, ay * 2.0 >= ax],
                [false, false] => [ax > ay, ay >= ax],
                scrolls => scrolls,
            });
        }
        let axes = *axes;
        let [x, y] = axes.unwrap_or([true, true]);
        let d = [if x { d[0] } else { 0.0 }, if y { d[1] } else { 0.0 }];
        let mac = cfg!(target_os = "macos");
        let from = self.scroll;
        self.pan(d, mac && fingers, viewport, scale);
        if e.momentum
            && mac
            && let Some(a) =
                (0..2).find(|&a| max[a] > 0.0 && d[a] != 0.0 && from[a] + d[a] != (from[a] + d[a]).clamp(0.0, max[a]))
        {
            self.bounce(a, d[a], viewport, now);
        }
        if e.phase == GesturePhase::Ended && e.momentum && matches!(self.gesture, Gesture::Momentum { .. }) {
            self.gesture = Gesture::Idle;
        } else if e.phase == GesturePhase::Ended && fingers {
            if self.over != [0.0, 0.0] {
                let from = self.shown_offset(viewport);
                self.settle(viewport);
                self.gesture = Gesture::Return { from, at: now };
            } else {
                self.gesture = Gesture::Momentum { axes };
            }
        }
    }

    fn catch(&mut self, viewport: [f32; 2], now: Instant) {
        if let Gesture::Return { from, at } = self.gesture {
            let t = now.saturating_duration_since(at).as_secs_f32();
            self.over = [0.0, 0.0];
            let rest = self.shown_offset(viewport);
            for a in 0..2 {
                self.over[a] = unband(rest[a] - RETURN.sample(from[a], 0.0, rest[a], t).0, viewport[a]);
            }
        }
    }

    fn bounce(&mut self, a: usize, d: f32, viewport: [f32; 2], now: Instant) {
        let rest = self.shown_offset(viewport);
        let mut peak = rest;
        peak[a] -= band(d.signum() * (SLACK + d.abs() * BOUNCE), viewport[a]);
        self.offset.pulse(peak, rest, BOUNCE_HOLD);
        let top = RETURN.sample(rest[a], 0.0, peak[a], BOUNCE_HOLD.as_secs_f32()).0;
        let mut from = rest;
        from[a] = top;
        self.gesture = Gesture::Return { from, at: now + BOUNCE_HOLD };
    }

    /// Where a pinch by `f`, drawn at offset `off`, lands when it ends.
    pub fn pinched(
        &self,
        f: f32,
        off: [f32; 2],
        anchor: [f32; 2],
        viewport: [f32; 2],
        scale: f32,
    ) -> (Layout, [f32; 2], [f32; 2]) {
        let w = Point::new((anchor[0] - off[0]) / f, (anchor[1] - off[1]) / f + self.origin_y);
        let (page, pt) = self.layout.to_page(w);
        let layout =
            Layout::new(self.layout.sizes.clone(), (self.layout.zoom * f).clamp(MIN_ZOOM, MAX_ZOOM), viewport, scale);
        let nw = layout.to_view(page, pt);
        let max = [(layout.width - viewport[0]).max(0.0), (layout.height - viewport[1]).max(0.0)];
        let scroll = [(nw.x - anchor[0]).clamp(0.0, max[0]), (nw.y - anchor[1]).clamp(0.0, max[1])];
        (layout, scroll, [nw.x - scroll[0], nw.y - scroll[1]])
    }

    /// Scroll by `d` content points on both axes.
    pub fn pan(&mut self, d: [f32; 2], elastic: bool, viewport: [f32; 2], scale: f32) {
        let max = [(self.layout.width - viewport[0]).max(0.0), (self.layout.height - viewport[1]).max(0.0)];
        for a in 0..2 {
            let mut d = d[a];
            if self.over[a] != 0.0 && d != 0.0 && d.signum() != self.over[a].signum() {
                let back = d.abs().min(self.over[a].abs()) * d.signum();
                self.over[a] += back;
                d -= back;
            }
            let to = self.scroll[a] + d;
            self.scroll[a] = to.clamp(0.0, max[a]);
            if elastic && !(a == 0 && max[0] == 0.0) {
                self.over[a] += to - self.scroll[a];
            } else {
                self.over[a] = 0.0;
            }
        }
        self.apply_scroll(viewport, scale);
    }

    fn settle(&mut self, viewport: [f32; 2]) {
        if self.over != [0.0, 0.0] {
            self.over = [0.0, 0.0];
            self.offset.set(self.shown_offset(viewport));
        }
    }

    /// Where the scroll bar on axis `a` (0 across, 1 down) runs for the current scroll: its
    /// thumb as long as the view is of the content, at least 24 pt, on a track inset 2 pt from
    /// the edges and clear of the perpendicular bar's hot corner when both axes overflow; none
    /// on an axis the content fits.
    pub fn bar_track(&self, a: usize, viewport: [f32; 2]) -> Option<BarTrack> {
        let (content, other) =
            if a == 0 { (self.layout.width, self.layout.height) } else { (self.layout.height, self.layout.width) };
        let corner = if other > viewport[1 - a] { BAR_W_HOT + BAR_INSET } else { 0.0 };
        let (view, len) = (viewport[a], viewport[a] - 2.0 * BAR_INSET - corner);
        if self.layout.is_empty() || content <= view || len <= 0.0 {
            return None;
        }
        let thumb = (view / content * len).clamp(24.0_f32.min(len), len);
        let max = content - view;
        let at = (self.scroll[a] / max).clamp(0.0, 1.0) * (len - thumb);
        Some(BarTrack { start: BAR_INSET, len, at, thumb, max })
    }

    /// The scroll bar whose edge the view point `(x, y)` is within `reach` of: the vertical one's
    /// (`Some(1)`), along the right, before the horizontal one's (`Some(0)`), along the bottom.
    pub fn bar_at(&self, viewport: [f32; 2], x: f32, y: f32, reach: f32) -> Option<usize> {
        let [vw, vh] = viewport;
        if self.pinch != 1.0 || !(0.0..=vw).contains(&x) || !(0.0..=vh).contains(&y) {
            return None;
        }
        if x >= vw - reach && self.bar_track(1, viewport).is_some() {
            return Some(1);
        }
        (y >= vh - reach && self.bar_track(0, viewport).is_some()).then_some(0)
    }

    /// The thumbs for the current scroll (`bar_track`), wider while the pointer is on their
    /// strip or holds them.
    pub fn place_bars(&self, viewport: [f32; 2]) {
        let [vw, vh] = viewport;
        let w = |a: usize| {
            if self.bar_hover == Some(a) || self.bar_press.is_some_and(|(p, _)| p == a) { BAR_W_HOT } else { BAR_W }
        };
        let v =
            self.bar_track(1, viewport).map_or([0.0; 4], |t| [vw - w(1) - BAR_INSET, t.start + t.at, w(1), t.thumb]);
        let h =
            self.bar_track(0, viewport).map_or([0.0; 4], |t| [t.start + t.at, vh - w(0) - BAR_INSET, t.thumb, w(0)]);
        self.bars[0].set(v);
        self.bars[1].set(h);
    }

    /// An overlay scroll bar shows after a scroll, and fades after a moment as the system's do,
    /// unless the pointer is near its edge or holds it.
    pub fn show_bars(&self) {
        if !rune::system_scroll_bars().is_overlay(rune::system_scroller_overlay()) {
            // Keep `bars_shown` primed while hovered or held so toggling the system setting
            // from "always" to overlay mid-interaction never hides an active bar.
            if self.bar_near || self.bar_press.is_some() {
                self.bars_shown.set(1.0);
            }
            return;
        }
        if self.bar_near || self.bar_press.is_some() {
            self.bars_shown.set(1.0);
        } else {
            self.bars_shown.pulse(1.0, 0.0, BARS_HOLD);
        }
    }

    /// Drop any held or hovered scroll-bar state so a tab switch, focus loss or cancelled drag
    /// never leaves a bar stuck wide or capturing presses.
    pub fn clear_bar(&mut self, viewport: [f32; 2]) {
        if !self.bar_near && self.bar_hover.is_none() && self.bar_press.is_none() {
            return;
        }
        self.bar_near = false;
        self.bar_hover = None;
        self.bar_press = None;
        self.place_bars(viewport);
        self.show_bars();
    }

    /// Re-lay out at `zoom`, keeping the content point under `anchor` (view points) still.
    pub fn zoom_to(&mut self, zoom: f32, anchor: [f32; 2], viewport: [f32; 2], scale: f32) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if self.layout.is_empty() {
            return;
        }
        let w = Point::new(self.scroll[0] + anchor[0], self.scroll[1] + anchor[1]);
        let (page, pt) = self.layout.to_page(w);
        self.layout = Layout::new(self.layout.sizes.clone(), zoom, viewport, scale);
        let nw = self.layout.to_view(page, pt);
        self.scroll = [nw.x - anchor[0], nw.y - anchor[1]];
        self.apply_scroll(viewport, scale);
    }

    /// The page that most of the upper part of the view shows.
    pub fn current_page(&self, viewport: [f32; 2]) -> usize {
        let l = &self.layout;
        if l.is_empty() {
            return 0;
        }
        let height = l.page_rect(l.page_at(self.scroll[1])).height();
        l.page_at(self.scroll[1] + (viewport[1] * 0.3).min(height * 0.5))
    }

    pub fn go_to(&mut self, page: usize, top: Option<f32>, viewport: [f32; 2], scale: f32) {
        assert!(page < self.layout.len(), "page {page} of {}", self.layout.len());
        let l = &self.layout;
        self.scroll[1] = l.tops[page] + top.map_or(-GAP, |top| top * l.zoom - ABOVE);
        self.apply_scroll(viewport, scale);
    }

    /// Map a viewport-local point `(x, y)` to `(page_index, page_space_point)`.
    pub fn hit_page(&self, x: f32, y: f32) -> (usize, Point) {
        self.layout.to_page(Point::new(self.scroll[0] + x, self.scroll[1] + y))
    }

    /// The link at viewport-local `(x, y)` in `doc`, if any.
    pub fn link_at(&mut self, doc: &Document, x: f32, y: f32) -> Option<reader_core::PageLink> {
        if self.layout.is_empty() || self.pinch != 1.0 {
            return None;
        }
        let (page, pt) = self.layout.to_page(Point::new(self.scroll[0] + x, self.scroll[1] + y));
        self.nav.link_at_point(doc, page, [pt.x as f64, pt.y as f64])
    }
}
