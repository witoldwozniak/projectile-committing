//! The pages of a document: scrolled, zoomed, searched and selected. From Darkline's viewer (`crates/rune-view` and
//! `crates/view-core` of <https://github.com/anomalyco/darkline> at `da0b75fa`, MIT or Apache 2.0), without its grid,
//! spreads and page colors. The engine isn't here but in a process of its own, and this only believes what fits.

mod camera;
mod layout;
mod nav;
mod pages;
mod search;
mod tiles;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use look::{Look, motion};
use reader_core::{Rect, Size};
use rune::{
    Cursor, Drag, El, GesturePhase, Key, KeyEvent, MagnifyEvent, Phase, Pixels, PointerButton, PointerEvent, Tx, Waker,
    WheelEvent, col, el,
};

pub use camera::Fit;
use camera::{BAR_REVEAL, BAR_STRIP, Camera, fit_zoom_of};
use layout::{Layout, MAX_ZOOM, MIN_ZOOM};
use nav::History;
pub use nav::Spot;
use search::Search;
use tiles::{Colors, Plan, Shown, plan, vis_key};

use crate::limits;
use crate::process::{End, Heard, Process};
use crate::wire::{Ask, Job, Link, Missing, Pick, Say, Tile, To};

const ZOOM_STEPS: [f32; 15] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 16.0];
/// How far an arrow key scrolls.
const STEP: f32 = 48.0;
/// A pinch that rested this long has ended.
const PINCH_REST: Duration = Duration::from_millis(60);
/// So much is taken in between two frames. The rest waits for the next.
const AT_ONCE: usize = 24;

/// What was read of a page on screen.
struct Read {
    links: Vec<Link>,
    missing: Option<Missing>,
}

/// What is being copied.
struct Copying {
    id: u64,
    /// How many of its pages are read and how many there are, once it takes a while.
    done: Option<(usize, usize)>,
    /// Something else was selected since.
    old: bool,
    /// What came of it.
    words: Vec<u8>,
    /// Once it takes a while, whether something else was copied since, in any program.
    clipboard: Option<Clipboard>,
}

/// Sees when something is copied, for as long as it is there.
struct Clipboard {
    changed: Arc<AtomicBool>,
    _watch: rune::clipboard::ClipboardSubscription,
}

impl Clipboard {
    fn watch() -> Self {
        let changed = Arc::new(AtomicBool::new(false));
        let sees = changed.clone();
        let watch = rune::clipboard::on_changed(move || sees.store(true, Ordering::Relaxed));
        Self { changed, _watch: watch }
    }
}

/// What the person is told about a copy that ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    /// It is on the clipboard, but for so many pages that couldn't be read.
    Without(usize),
    /// The clipboard changed meanwhile. Mostly somebody copied something else, and that isn't replaced without a word. It also
    /// changes when the program ends that filled it. So many pages wait, and so many of them
    /// couldn't be read.
    Waits { pages: usize, without: usize },
    /// It is more text than is copied at once.
    TooMuch,
    /// The process ended while it copied.
    Lost,
}

pub struct Viewer {
    process: Process,
    /// To start another process when this one ends.
    bytes: Arc<[u8]>,
    waker: Waker,
    /// The pages that ended a process, or that the engine can't do. Nothing on them is asked for.
    trouble: BTreeMap<usize, End>,
    /// The process does one job at a time, to find out which page ends it.
    careful: bool,
    /// A process ended in that way and no page was to blame, and none has done since what was asked of it.
    lost: bool,
    /// This process did something that was asked of it.
    useful: bool,
    sizes: Arc<Vec<Size>>,
    read: HashMap<usize, Read>,
    /// The pages that are being read.
    reading: BTreeSet<usize>,
    /// For each page that was read, whether it is a picture without text.
    pictures: HashMap<usize, bool>,
    selected: bool,
    /// Where the selection is on the pages on screen.
    selection: HashMap<usize, Vec<Rect>>,
    view: Camera,
    search: Search,
    tiles: HashMap<Tile, Shown>,
    /// What was asked for and isn't here.
    drawing: HashSet<Tile>,
    /// Somebody sees it. Otherwise nothing is asked for.
    seen: bool,
    /// The size it is drawn in, once that is known.
    size: Option<[f32; 2]>,
    /// Pixels of the screen for one point.
    scale: f32,
    /// Where to begin once the size is known.
    start: Option<Spot>,
    /// Where the pointer was last while it drags the pages.
    panning: Option<[f32; 2]>,
    /// The link under the pointer.
    over_link: Option<Link>,
    history: History,
    copying: Option<Copying>,
    /// The number of the last copy.
    copies: u64,
    /// What the person copies, once the process has said it.
    copied: Option<String>,
    copy_ended: Option<Copied>,
    /// The text that waits, with [`Copied::Waits`].
    waits: Option<String>,
    /// How many changes of the selection the process hasn't answered.
    picking: usize,
}

fn rects(places: Vec<[f32; 4]>) -> Vec<Rect> {
    places.into_iter().map(|[x0, y0, x1, y1]| Rect::new(x0, y0, x1, y1)).collect()
}

impl Viewer {
    /// Shows the document that `process` has opened from `bytes`, with pages of these `sizes`, from `start` on or from
    /// its beginning.
    pub fn new(process: Process, bytes: Arc<[u8]>, sizes: Vec<Size>, start: Option<Spot>, waker: Waker) -> Self {
        assert!(!sizes.is_empty(), "a document without pages isn't shown");
        Self {
            process,
            bytes,
            waker,
            trouble: BTreeMap::new(),
            careful: false,
            lost: false,
            useful: false,
            sizes: Arc::new(sizes),
            read: HashMap::new(),
            reading: BTreeSet::new(),
            pictures: HashMap::new(),
            selected: false,
            selection: HashMap::new(),
            view: Camera::new(),
            search: Search::default(),
            tiles: HashMap::new(),
            drawing: HashSet::new(),
            seen: true,
            size: None,
            scale: 1.0,
            start,
            panning: None,
            over_link: None,
            history: History::default(),
            copying: None,
            copies: 0,
            copied: None,
            copy_ended: None,
            waits: None,
            picking: 0,
        }
    }

    /// Runs before each frame. Returns whether something changed that is drawn, or why the document can't be shown any
    /// more.
    pub fn poll(&mut self, tx: &mut Tx) -> Result<bool, End> {
        let mut changed = self.hear()?;
        if let Some(words) = self.copied.take() {
            tx.copy(words);
        }
        if let Some((at, _)) = self.view.pinch_at {
            let left = PINCH_REST.saturating_sub(at.elapsed());
            if left.is_zero() {
                self.commit_pinch();
                changed = true;
            } else {
                tx.wake_after(left);
            }
        }
        Ok(changed)
    }

    /// Takes in what the process said. Returns whether something changed.
    fn hear(&mut self) -> Result<bool, End> {
        for count in 0..AT_ONCE {
            let Some(heard) = self.process.hear() else {
                // All is there again, so what ended the ones before has passed.
                self.lost &= !self.useful || self.busy();
                return Ok(count > 0);
            };
            match heard {
                Heard::Ended(end, jobs) => self.start_again(end, &jobs)?,
                Heard::Say(say, bytes) => {
                    if self.take(say, bytes).is_none() {
                        eprintln!("The process for a PDF said something that doesn't fit the document.");
                        self.start_again(End::Failed, &[])?;
                    }
                }
            }
        }
        (self.waker)();
        Ok(true)
    }

    /// Starts another process after one ended while it did `jobs`, without the page that is to blame.
    fn start_again(&mut self, end: End, jobs: &[Job]) -> Result<(), End> {
        let pages: BTreeSet<usize> = jobs.iter().filter_map(|job| job.page()).collect();
        // Several jobs at once need the memory of all of them, also when they are about one page.
        let is_to_blame = pages.len() == 1 && (self.careful || end != End::Memory);
        if end == End::NotStarted || jobs.contains(&Job::Open) {
            // Opening it ends the process now, or there is none.
            return Err(end);
        } else if is_to_blame {
            self.trouble.extend(pages.iter().map(|page| (*page, end)));
            (self.careful, self.lost) = (false, false);
        } else if !self.careful {
            self.careful = true;
        } else if self.lost {
            // It isn't about opening, which is what the other words are about.
            return Err(End::Failed);
        } else {
            self.lost = true;
        }
        self.renew();
        Ok(())
    }

    /// A process of its own again for the pages without trouble. What is on screen stays.
    fn renew(&mut self) {
        let without = self.trouble.keys().copied().collect();
        self.process = Process::start(self.bytes.clone(), without, self.careful, self.waker.clone());
        self.useful = false;
        self.drawing.clear();
        self.reading.clear();
        // The selection was in the process.
        (self.selected, self.selection, self.picking) = (false, HashMap::new(), 0);
        if self.copying.take().is_some() {
            self.tell_of_copy(Some(Copied::Lost));
        }
        if self.search.goes_on() {
            let words = self.search.words().to_owned();
            self.search(&words);
        }
        self.sync();
    }

    /// Tries a page with trouble once more, and nothing beside it.
    pub fn try_again(&mut self, page: usize) {
        self.careful = true;
        self.trouble.remove(&page);
        self.tiles.retain(|tile, _| tile.page != page);
        self.renew();
    }

    /// Takes in one thing that the process said. `None`: it doesn't fit the document.
    fn take(&mut self, say: Say, bytes: Vec<u8>) -> Option<()> {
        let pages = self.pages();
        let page_there = |page: usize| (page < pages).then_some(());
        match say {
            // Of a process that was started again.
            Say::Opened { sizes, .. } => return (sizes.len() == pages).then_some(()),
            Say::Refused(_) | Say::Begins(_) | Say::Ends(_) => return None,
            Say::Failed(job) => {
                let page = job.page()?;
                page_there(page)?;
                self.trouble.insert(page, End::Failed);
                self.sync();
            }
            Say::Tile { tile, size, color, cut } => {
                page_there(tile.page)?;
                // One that isn't wanted any more is on its way sometimes.
                if !self.drawing.remove(&tile) {
                    return Some(());
                }
                let (w, h) = tiles::largest(&self.view.layout, tile);
                let fits = (1..=w).contains(&size.0) && (1..=h).contains(&size.1);
                let colors = match color {
                    Some(color) if fits && bytes.is_empty() => Colors::one(color),
                    None if fits && bytes.len() == size.0 as usize * size.1 as usize * 4 => {
                        Colors::All(Pixels::from_rgba(size.0, size.1, bytes))
                    }
                    _ => return None,
                };
                self.tiles.insert(tile, Shown { size, colors, cut });
                self.useful = true;
                self.let_go();
            }
            Say::Page { page, links, picture, missing } => {
                page_there(page)?;
                self.pictures.insert(page, picture);
                // One that was scrolled away in the meantime is read again when it comes back.
                if self.reading.remove(&page) {
                    self.read.insert(page, Read { links, missing });
                    self.useful = true;
                }
            }
            Say::Selected { any, places } => {
                self.picking = self.picking.saturating_sub(1);
                self.selected = any;
                self.selection = places.into_iter().map(|(page, places)| (page, rects(places))).collect();
            }
            Say::Copying { id, done, of } => {
                (done <= of && of <= pages).then_some(())?;
                if let Some(copying) = self.copying.as_mut().filter(|copying| copying.id == id) {
                    copying.done = Some((done, of));
                    copying.clipboard.get_or_insert_with(Clipboard::watch);
                }
            }
            // One that was stopped may still be on its way.
            Say::Copied { id, .. } | Say::TooMuch { id } if self.copying.as_ref().is_none_or(|now| now.id != id) => {}
            Say::Copied { last, without, .. } => {
                let copying = self.copying.as_mut().expect("it is the one that is awaited");
                // Without this it could go on for ever.
                (last || !bytes.is_empty()).then_some(())?;
                copying.words.extend(bytes);
                (copying.words.len() <= limits::COPY && without <= pages).then_some(())?;
                if last {
                    let Copying { words, clipboard, done, .. } = self.copying.take().expect("it is still there");
                    let words = Some(String::from_utf8(words).ok()?).filter(|words| !words.is_empty());
                    let changed = clipboard.is_some_and(|clipboard| clipboard.changed.load(Ordering::Relaxed));
                    if let Some((_, pages)) = done.filter(|_| changed && words.is_some()) {
                        (self.waits, self.copy_ended) = (words, Some(Copied::Waits { pages, without }));
                    } else {
                        self.copied = words;
                        self.copy_ended = (without > 0).then_some(Copied::Without(without));
                    }
                }
            }
            Say::TooMuch { .. } => {
                self.copying = None;
                self.tell_of_copy(Some(Copied::TooMuch));
            }
            Say::Found { id, page, count } => {
                page_there(page)?;
                let heard = self.search.found(id, page, count)?;
                self.go_to_match(heard);
                self.want_places();
            }
            Say::Places { id, page, first, places } => {
                page_there(page)?;
                (first < search::MOST).then_some(())?;
                let heard = self.search.placed(&self.process, id, page, first, places.into_iter().map(rects).collect());
                self.go_to_match(heard);
            }
            Say::Searched { id, without } => self.search.searched(id, without),
        }
        Some(())
    }

    fn go_to_match(&mut self, heard: search::Heard) {
        if heard.first {
            self.step_match(true);
        }
        if let (Some((page, top)), Some(size)) = (heard.place, self.size) {
            self.view.go_to(page, Some(top), size, self.scale);
            self.sync();
        }
    }

    fn want_places(&mut self) {
        for page in self.view.vis.first..self.view.vis.last {
            self.search.want(&self.process, page);
        }
    }

    /// Nobody sees it any more, or somebody does again. What was drawn stays, and nothing new is.
    pub fn show(&mut self, seen: bool) {
        self.seen = seen;
        if seen {
            if self.search.goes_on() {
                let words = self.search.words().to_owned();
                self.search(&words);
            }
            self.sync();
            return;
        }
        self.drawing.clear();
        self.reading.clear();
        self.process.ask(Ask::Tiles(Vec::new()));
        self.process.ask(Ask::Pages(Vec::new()));
        if self.search.goes_on() {
            self.process.ask(Ask::StopFinding);
        }
    }

    /// Waits until everything that was asked for is there, for pictures and tests. Returns whether it came in time.
    pub fn wait(&mut self, longest: Duration) -> bool {
        let started = std::time::Instant::now();
        while self.busy() {
            if started.elapsed() > longest || self.hear().is_err() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }

    /// As if this page had ended its process, for a picture.
    pub fn give_up(&mut self, page: usize, end: End) {
        self.trouble.insert(page, end);
        self.tiles.retain(|tile, _| tile.page != page);
        self.sync();
    }

    /// As if it copied and were so far, for a picture.
    pub fn seem_to_copy(&mut self, done: usize, of: usize) {
        self.copying = Some(Copying { id: 0, done: Some((done, of)), old: false, words: Vec::new(), clipboard: None });
    }

    /// As if the search weren't through, for a picture.
    pub fn seem_to_search(&mut self) {
        self.search.seem_to_go_on();
    }

    /// As if the pointer were over this link, for a picture.
    pub fn point_at(&mut self, link: Link) {
        self.over_link = Some(link);
    }

    pub fn links_of(&self, page: usize) -> &[Link] {
        self.read.get(&page).map_or(&[], |read| read.links.as_slice())
    }

    fn busy(&self) -> bool {
        !self.drawing.is_empty() || !self.reading.is_empty() || self.search.goes_on() || self.search.looks_up()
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
        self.search.goes_on()
    }

    /// How many pages the search couldn't look into.
    pub fn unsearched(&self) -> usize {
        self.search.without
    }

    /// Whether every page that was seen so far is a picture without text.
    pub fn is_scan(&self) -> bool {
        !self.pictures.is_empty() && self.pictures.values().all(|picture| *picture)
    }

    pub fn over_link(&self) -> Option<&Link> {
        self.over_link.as_ref()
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
        let page = self.page();
        self.search.start(&self.process, words, page);
    }

    /// Goes to the next match, or the one before.
    pub fn step_match(&mut self, forward: bool) {
        let (Some(size), Some(here)) = (self.size, self.view.spot()) else { return };
        let page = self.page();
        let Some((page, top)) = self.search.step(&self.process, page, forward) else { return };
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

    fn pick(&mut self, pick: Pick) {
        if pick != Pick::Same {
            self.copying.iter_mut().for_each(|copying| copying.old = true);
        }
        self.picking += 1;
        let seen = (self.view.vis.first, self.view.vis.last);
        self.process.ask(Ask::Select { pick, seen });
    }

    /// Copies what is selected. Asked again for the same, the copy that goes on stays.
    fn copy(&mut self) {
        if self.copying.as_ref().is_some_and(|copying| !copying.old) {
            return;
        }
        self.copies += 1;
        self.process.ask(Ask::Copy { id: self.copies });
        self.copying = Some(Copying { id: self.copies, done: None, old: false, words: Vec::new(), clipboard: None });
        self.tell_of_copy(None);
    }

    /// Stops copying. What is on the clipboard stays there.
    pub fn stop_copying(&mut self) {
        if self.copying.take().is_some() {
            self.process.ask(Ask::StopCopying);
        }
    }

    pub fn is_copying(&self) -> bool {
        self.copying.is_some()
    }

    /// Whether a text is on its way to the clipboard, or waits for the person. It would be lost without this view.
    pub fn holds_copy(&self) -> bool {
        self.is_copying() || self.waits.is_some()
    }

    /// The text that waited goes to the clipboard after all.
    pub fn take_waiting(&mut self) -> Option<String> {
        let words = self.waits.take();
        self.copy_ended = None;
        words
    }

    /// How many pages of a copy that takes a while are read, and how many there are.
    pub fn copying(&self) -> Option<(usize, usize)> {
        self.copying.as_ref()?.done
    }

    pub fn copy_ended(&self) -> Option<Copied> {
        self.copy_ended
    }

    /// The person is told about a copy that ended like this, or has read about the one before.
    pub fn tell_of_copy(&mut self, ended: Option<Copied>) {
        (self.copy_ended, self.waits) = (ended, None);
    }

    /// Asks for what the view needs, and lets go of the rest. Returns whether the view has to be drawn anew.
    fn sync(&mut self) -> bool {
        let Some(size) = self.size else { return false };
        let key = vis_key(&self.view, size, self.scale);
        let moved = key.first != self.view.vis.first || key.last != self.view.vis.last;
        let top = self.view.layout.tops[key.first.min(self.pages() - 1)];
        let changed = (self.view.pinch == 1.0 && key != self.view.vis) || self.view.origin_y != top;
        if changed {
            (self.view.vis, self.view.origin_y) = (key, top);
            self.view.apply_scroll(size, self.scale);
        }
        if !self.seen {
            return changed;
        }
        let Plan { tiles, seen, .. } = plan(&self.view.layout, self.view.scroll, size, self.scale);
        let ordinary = |page: &usize| !self.trouble.contains_key(page);
        let missing: Vec<Tile> =
            tiles.into_iter().filter(|tile| ordinary(&tile.page) && !self.tiles.contains_key(tile)).collect();
        let wanted: HashSet<Tile> = missing.iter().copied().collect();
        if wanted != self.drawing {
            self.drawing = wanted;
            self.process.ask(Ask::Tiles(missing));
        }
        self.read.retain(|page, _| seen.contains(page));
        let unread: BTreeSet<usize> = seen.filter(|page| ordinary(page) && !self.read.contains_key(page)).collect();
        if unread != self.reading {
            self.process.ask(Ask::Pages(unread.iter().copied().collect()));
            self.reading = unread;
        }
        if moved && self.selected {
            self.pick(Pick::Same);
        }
        self.want_places();
        self.let_go();
        changed
    }

    /// Lets go of tiles that the view doesn't need. Those of the zoom before stay until the sharp ones are all there.
    fn let_go(&mut self) {
        let Some(size) = self.size else { return };
        let Plan { tiles, sharp, seen } = plan(&self.view.layout, self.view.scroll, size, self.scale);
        let needed: HashSet<Tile> = tiles.into_iter().collect();
        let blurred: HashSet<usize> =
            sharp.iter().filter(|tile| !self.tiles.contains_key(tile)).map(|tile| tile.page).collect();
        let now = Tile::quantize(self.view.zoom() * self.scale);
        self.tiles.retain(|tile, _| {
            let before = tile.part.is_some() && tile.scale != now;
            needed.contains(tile) || (before && seen.contains(&tile.page) && blurred.contains(&tile.page))
        });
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

    fn link_at(&self, x: f32, y: f32) -> Option<&Link> {
        if self.view.pinch != 1.0 {
            return None;
        }
        let (page, at) = self.view.hit_page(x, y);
        let on = |link: &&Link| {
            let [x0, y0, x1, y1] = link.place;
            (x0..=x1).contains(&at.x) && (y0..=y1).contains(&at.y)
        };
        self.read.get(&page)?.links.iter().find(on)
    }

    fn on_move(&mut self, p: &PointerEvent, tx: &mut Tx) {
        let Some(size) = self.size else { return };
        if self.on_bar_hover(p, size, tx) {
            return;
        }
        if p.pressing || self.panning.is_some() {
            return tx.live_only();
        }
        let over = self.link_at(p.x, p.y).cloned();
        if over == self.over_link {
            tx.live_only();
        }
        self.over_link = over;
    }

    /// Selects, or follows a link. Returns one that leads out of the document.
    fn on_drag(&mut self, d: &Drag, tx: &mut Tx) -> Option<Link> {
        let size = self.size?;
        if self.on_bar_drag(d, size, tx)
            || self.on_pan_drag(d, tx)
            || tx.button() != PointerButton::Primary
            || self.view.pinch != 1.0
        {
            return None;
        }
        let (page, at) = self.view.hit_page(d.x, d.y);
        let at = [at.x, at.y];
        match d.phase {
            Phase::Down => self.pick(Pick::Start { page, at, clicks: d.clicks }),
            Phase::Move => self.pick(Pick::Extend { page, at }),
            Phase::Up => {
                // The process may not have said yet what is selected, but a drag is no click.
                let still = d.dx.abs().max(d.dy.abs()) < 4.0;
                if still && d.clicks <= 1 && !d.cancelled {
                    self.pick(Pick::Nothing);
                    let link = self.link_at(d.x, d.y)?.clone();
                    return self.follow(link);
                }
            }
        }
        None
    }

    /// Goes where a link inside the document leads. Returns it when it leads elsewhere.
    fn follow(&mut self, link: Link) -> Option<Link> {
        match link.to {
            To::Page { page, top } => self.jump(page, top),
            To::Next => self.go_to(self.page() + 1),
            To::Before => self.go_to(self.page().saturating_sub(1)),
            To::First => self.go_to(0),
            To::Last => self.go_to(self.pages() - 1),
            To::Back => {
                self.step_history(true);
            }
            To::Forward => {
                self.step_history(false);
            }
            To::Address(_) | To::Other(_) => return Some(link),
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
                Some('a') => self.pick(Pick::All),
                // What was selected just now may not be marked yet.
                Some('c') if self.selected || self.picking > 0 => self.copy(),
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
            Key::Escape if self.is_copying() => {
                self.stop_copying();
                true
            }
            Key::Escape if self.selected => {
                self.pick(Pick::Nothing);
                true
            }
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
    leave: impl Fn(&mut S, Link, &mut Tx) + 'static,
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
        .key("world")
        .absolute(0.0, 0.0)
        .origin(0.0, 0.0)
        .size(view.layout.width, (view.layout.height - view.origin_y).max(1.0))
        .live_offset(view.offset.smooth(motion::GLIDE))
        .live_scale(&view.scale);
    let seen = viewer.size.map_or(0..0, |size| {
        let top = view.scroll[1];
        view.layout.range(top - 1.0, top + size[1] / view.pinch.min(1.0) + 1.0)
    });
    let again = {
        let get = get.clone();
        move |s: &mut S, page: usize| get(s).into_iter().for_each(|viewer| viewer.try_again(page))
    };
    let marks = std::cell::Cell::new(pages::MOST);
    let world = world.children(seen.map(|page| pages::page::<S>(look, viewer, key, page, &marks, &again)));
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
            if let Some(link) = drag(s).and_then(|viewer| viewer.on_drag(d, tx)) {
                leave(s, link, tx);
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
    /// As if somebody copied something else.
    pub fn copies_elsewhere(&self) {
        let clipboard = self.copying.as_ref().and_then(|copying| copying.clipboard.as_ref());
        clipboard.expect("it is watched").changed.store(true, Ordering::Relaxed);
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// Whether the process has answered each change of the selection.
    pub fn picks_settled(&self) -> bool {
        self.picking == 0
    }

    /// Where the top left corner of `page` is, from the top left of the pages' place.
    pub fn corner(&self, page: usize) -> (f32, f32) {
        let rect = self.view.layout.page_rect(page);
        (rect.x0 - self.view.scroll[0], rect.y0 - self.view.scroll[1])
    }

    /// How many tiles are there that aren't one plain color.
    pub fn drawn(&self) -> usize {
        self.tiles.values().filter(|shown| matches!(shown.colors, Colors::All(_))).count()
    }

    pub fn is_busy(&self) -> bool {
        self.busy()
    }

    pub fn trouble(&self) -> &BTreeMap<usize, End> {
        &self.trouble
    }

    /// How many bytes of colors it keeps, how many pages it has read, and how often it asked for something.
    pub fn keeps(&self) -> (usize, usize, usize) {
        let bytes = self.tiles.values().map(|shown| match shown.colors {
            Colors::All(_) => shown.size.0 as usize * shown.size.1 as usize * 4,
            Colors::One(_) => 0,
        });
        (bytes.sum(), self.read.len(), self.process.asked.get())
    }

    pub fn process(&self) -> u32 {
        self.process.id.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// As if the process said that the page has these links. One that was taken over can say how many it likes.
    pub fn lie(&mut self, page: usize, links: Vec<Link>) {
        self.read.insert(page, Read { links, missing: None });
    }

    pub fn is_careful(&self) -> bool {
        self.careful
    }

    /// Whether the place of the marked match is known.
    pub fn is_marked(&self) -> bool {
        self.search.current.is_some_and(|(page, marked)| self.search.hits_on(page).any(|(nth, _)| nth == marked))
    }

    /// How many matches, places of the selection and links it knows, on all pages.
    pub fn knows(&self) -> [usize; 3] {
        let pages = 0..self.pages();
        [
            pages.map(|page| self.search.hits_on(page).count()).sum(),
            self.selection.values().map(Vec::len).sum(),
            self.read.values().map(|read| read.links.len()).sum(),
        ]
    }
}

/// What a process says that was taken over.
#[cfg(test)]
mod tests {
    use super::*;

    /// One whose processes say nothing, so that only the test speaks. They belong to the thread of the test.
    fn viewer() -> Viewer {
        crate::process::tests::OTHER.set(Some("mute".into()));
        let bytes: Arc<[u8]> = Arc::from(&b"%PDF"[..]);
        let waker: Waker = Arc::new(|| {});
        let process = Process::start(bytes.clone(), BTreeSet::new(), false, waker.clone());
        let mut viewer = Viewer::new(process, bytes, vec![Size::new(595.0, 842.0); 3], None, waker);
        viewer.resize([600.0, 800.0], 1.0);
        viewer
    }

    fn drawn(tile: Tile, size: (u32, u32)) -> (Say, Vec<u8>) {
        (Say::Tile { tile, size, color: None, cut: false }, vec![0; size.0 as usize * size.1 as usize * 4])
    }

    #[test]
    fn a_tile_has_the_size_it_was_asked_in() {
        let tile = |viewer: &Viewer| *viewer.drawing.iter().find(|tile| tile.part == Some((0, 0))).unwrap();
        let mut good = viewer();
        let wanted = tile(&good);
        let (w, h) = tiles::largest(&good.view.layout, wanted);
        let (say, bytes) = drawn(wanted, (w, h));
        assert!(good.take(say, bytes).is_some());
        assert!(good.tiles.contains_key(&wanted));
        let another = Say::Tile { tile: wanted, size: (w, h), color: Some([0; 4]), cut: false };
        assert!(good.take(another, Vec::new()).is_some());
        assert!(matches!(good.tiles[&wanted].colors, Colors::All(_)), "it was asked for once");
        for size in [(w + 1, h), (w, h + 1), (4000, 4000), (0, h)] {
            let mut viewer = viewer();
            let (say, bytes) = drawn(wanted, size);
            assert!(viewer.take(say, bytes).is_none(), "{size:?}");
            assert!(viewer.tiles.is_empty());
        }
        let (say, bytes) = drawn(wanted, (w, h));
        assert!(viewer().take(say, bytes[4..].to_vec()).is_none(), "with a pixel missing");
    }

    #[test]
    fn a_tile_that_nobody_asked_for_is_not_kept() {
        let mut viewer = viewer();
        for nth in 0..1000 {
            let tile = Tile { page: 2, scale: 100 + nth, part: Some((0, 0)) };
            let (say, bytes) = drawn(tile, (8, 8));
            assert!(viewer.take(say, bytes).is_some(), "one can be on its way when the view moves on");
        }
        assert!(viewer.tiles.is_empty());
        let nowhere = drawn(Tile { page: 3, scale: 256, part: None }, (8, 8));
        assert!(viewer.take(nowhere.0, nowhere.1).is_none(), "there is no such page");
    }

    #[test]
    fn counts_that_can_not_be_are_refused() {
        let mut viewer = viewer();
        viewer.search("a");
        let mut found = |page, count| viewer.take(Say::Found { id: 1, page, count }, Vec::new());
        assert!(found(0, 7).is_some());
        assert!(found(1, usize::MAX).is_none());
        assert!(found(1, 0).is_none());
        assert!(found(2, 5).is_some());
        let far = Say::Places { id: 1, page: 0, first: usize::MAX, places: vec![Vec::new()] };
        assert!(viewer.take(far, Vec::new()).is_none());
        assert_eq!(viewer.matches(), (Some(0), 12));
    }

    #[test]
    fn processes_that_ended_long_ago_do_not_count() {
        let mut viewer = viewer();
        let useful = |viewer: &mut Viewer| {
            for tile in viewer.drawing.clone() {
                let say = Say::Tile { tile, size: (1, 1), color: Some([255; 4]), cut: false };
                viewer.take(say, Vec::new()).unwrap();
            }
            for page in viewer.reading.clone() {
                viewer.take(Say::Page { page, links: Vec::new(), picture: false, missing: None }, Vec::new()).unwrap();
            }
            viewer.hear().unwrap();
        };
        for time in 0..9 {
            assert_eq!(viewer.start_again(End::Slow, &[]), Ok(()), "time {time}");
            // It is asked for again, as after a jump.
            viewer.tiles.clear();
            viewer.read.clear();
            viewer.sync();
            useful(&mut viewer);
        }
        // Those that end at once do count, so this comes to an end.
        assert_eq!(viewer.start_again(End::Slow, &[]), Ok(()));
        viewer.hear().ok();
        assert_eq!(viewer.start_again(End::Slow, &[]), Err(End::Failed));
    }

    /// On a page with very many matches only those around one of them are here.
    #[test]
    fn a_match_is_marked_also_when_the_places_of_others_come_first() {
        let mut viewer = viewer();
        let places = |first: usize| {
            let places = vec![vec![[1.0, 1.0, 9.0, 9.0]]; 1000];
            (Say::Places { id: 1, page: 0, first, places }, Vec::new())
        };
        viewer.search("a");
        viewer.take(Say::Found { id: 1, page: 0, count: 5000 }, Vec::new()).unwrap();
        // The user goes back to the last one before the places around the first are here.
        viewer.step_match(false);
        assert_eq!(viewer.matches(), (Some(4999), 5000));
        let asked = viewer.process.asked.get();
        let (say, bytes) = places(0);
        viewer.take(say, bytes).unwrap();
        assert!(!viewer.is_marked() && viewer.search.looks_up(), "it still looks for the marked one");
        // Neither do more steps in the meantime ask twice.
        viewer.step_match(false);
        viewer.step_match(true);
        assert_eq!(viewer.process.asked.get(), asked + 1, "and asks for it");
        let (say, bytes) = places(4500);
        viewer.take(say, bytes).unwrap();
        assert!(viewer.is_marked() && !viewer.search.looks_up());

        // One that never says where the marked match is isn't asked forever.
        viewer.step_match(true);
        let asked = viewer.process.asked.get();
        for _ in 0..5 {
            let (say, bytes) = places(2000);
            viewer.take(say, bytes).unwrap();
        }
        assert_eq!(viewer.process.asked.get(), asked);
        assert!(!viewer.search.looks_up());
    }

    #[test]
    fn a_copy_is_only_what_was_asked_for_last_and_has_to_fit() {
        let mut viewer = viewer();
        let copied = |id, last, without| Say::Copied { id, last, without };
        viewer.copy();
        viewer.take(copied(1, false, 0), b"old".to_vec()).unwrap();
        viewer.stop_copying();
        viewer.take(copied(1, true, 0), Vec::new()).unwrap();
        assert_eq!(viewer.copied, None, "it was stopped");
        viewer.copy();
        viewer.take(Say::Copying { id: 1, done: 1, of: 2 }, Vec::new()).unwrap();
        assert_eq!(viewer.copying(), None, "that is the one before");
        viewer.take(Say::Copying { id: 2, done: 1, of: 2 }, Vec::new()).unwrap();
        assert_eq!(viewer.copying(), Some((1, 2)));
        // A letter can be cut in two between the pieces.
        viewer.take(copied(2, false, 0), vec![0xc5]).unwrap();
        viewer.take(copied(2, true, 1), vec![0x82]).unwrap();
        assert_eq!((viewer.copied.take().as_deref(), viewer.copy_ended()), (Some("ł"), Some(Copied::Without(1))));
        let lies: [(Say, Vec<u8>); 6] = [
            (copied(3, false, 0), Vec::new()),
            (Say::Copying { id: 3, done: 3, of: 2 }, Vec::new()),
            (Say::Copying { id: 3, done: 1, of: 4 }, Vec::new()),
            (copied(3, true, 4), Vec::new()),
            (copied(3, true, 0), vec![0xff]),
            (copied(3, false, 0), vec![b'a'; limits::COPY + 1]),
        ];
        for (say, bytes) in lies {
            let what = format!("{say:?}");
            viewer.copies = 2;
            viewer.copying = None;
            viewer.copy();
            assert!(viewer.take(say, bytes).is_none(), "{what}");
        }
    }
}
