//! The process that opens, reads and draws one document. Darkline's engine runs only here: a file from anywhere can make
//! it take forever, fill the memory or fail, and then the window ends this process and goes on.
//!
//! It is the app's own program, started by [`crate::process`]. It gets the document and what to do over its pipes, so it
//! needs no path, and it ends when the window does.

#[cfg(target_os = "linux")]
mod fonts;
mod limits;
mod work;

#[cfg(test)]
pub use limits::{linux, take as take_limits};

use std::collections::{BTreeSet, HashSet};
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use reader_core::{Document, Selection};

use crate::wire::{self, Ask, Job, MARKS, Pick, Say, Tile, Why};

/// The argument that makes the program this process.
pub const ARGUMENT: &str = "--read-a-pdf-for-the-window";
/// So many tiles are drawn at once, when there are as many processors.
const DRAWERS: usize = 4;
/// A copy that takes longer than this says how far it is, and again each time as much has passed.
const TELLS: Duration = Duration::from_millis(200);
/// What is copied is sent in pieces of this size.
const PIECE: usize = 1 << if cfg!(test) { 14 } else { 20 };

/// Whether this program was started to read a PDF for a window. Ask before anything else, and then only call
/// [`read_for_the_window`].
pub fn is_reader() -> bool {
    std::env::args_os().nth(1).is_some_and(|argument| argument == ARGUMENT)
}

/// Reads the PDF that the window sends, until the window ends.
pub fn read_for_the_window() -> ExitCode {
    let limited = limits::take();
    let mut from = io::stdin().lock();
    let out = Out(Arc::new(Mutex::new(io::stdout())));
    if out.start().is_err() {
        return ExitCode::FAILURE;
    }
    if let Err(problem) = limited {
        match problem {
            limits::Problem::Unprotected(why) => {
                eprintln!("The process for a PDF can't be shut in: {why}");
                out.say(&Say::Refused(Why::Unprotected), &[]);
            }
            limits::Problem::Failed(why) => eprintln!("The process for a PDF has no limits: {why}"),
        }
        // The document isn't touched.
        return ExitCode::FAILURE;
    }
    let (without, careful, bytes) = match wire::read(&mut from, None) {
        Ok(Some((Ask::Open { without, careful }, bytes))) => (without, careful, bytes),
        // It was closed before it was opened.
        Ok(None) => return ExitCode::SUCCESS,
        other => {
            eprintln!("The window said something else than what to open: {:?}", other.err());
            return ExitCode::FAILURE;
        }
    };
    let todo = Arc::new(Todo::default());
    let engine = Engine { out, todo: todo.clone(), without, turn: careful.then(Mutex::default) };
    // In a thread, so that this one hears when the window ends.
    start("open", move || engine.open(bytes));
    loop {
        match wire::read(&mut from, None) {
            Ok(Some((ask, _))) => todo.add(ask),
            Ok(None) => return ExitCode::SUCCESS,
            Err(problem) => {
                eprintln!("The window can't be understood: {problem}");
                return ExitCode::FAILURE;
            }
        }
    }
}

fn start(name: &str, work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(work).expect("the system starts a thread");
}

/// Where the window listens.
#[derive(Clone)]
struct Out(Arc<Mutex<io::Stdout>>);

impl Out {
    fn start(&self) -> io::Result<()> {
        let mut out = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        out.write_all(wire::HELLO)?;
        out.flush()
    }

    fn say(&self, say: &Say, bytes: &[u8]) {
        let mut out = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if wire::write(&mut *out, say, bytes).is_err() {
            // Nobody is there any more.
            std::process::exit(0);
        }
    }
}

/// What the window asked for and nobody began. A newer wish takes the place of the one before.
#[derive(Default)]
struct Todo {
    asked: Mutex<Asked>,
    news: Condvar,
}

#[derive(Default)]
struct Asked {
    tiles: Vec<Tile>,
    drawing: HashSet<Tile>,
    pages: Vec<usize>,
    /// These change something, so each counts.
    picks: std::collections::VecDeque<Ask>,
    /// What to copy, once it is known what is selected.
    copy: Option<(u64, Option<Selection>)>,
    /// The copy that is wanted, if one is.
    copying: Option<u64>,
    find: Option<(u64, String, usize)>,
    /// The search that is wanted, if one is.
    finding: Option<u64>,
    places: Vec<(u64, usize, usize)>,
}

impl Todo {
    fn add(&self, ask: Ask) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        match ask {
            Ask::Open { .. } => unreachable!("a process opens one document"),
            Ask::Tiles(tiles) => asked.tiles = tiles,
            Ask::Pages(pages) => asked.pages = pages,
            Ask::Select { .. } => asked.picks.push_back(ask),
            Ask::Copy { id } => {
                asked.copying = Some(id);
                asked.picks.push_back(ask);
            }
            Ask::StopCopying => (asked.copy, asked.copying) = (None, None),
            Ask::Find { id, words, from } => {
                (asked.find, asked.finding) = (Some((id, words, from)), Some(id));
                asked.places.clear();
            }
            Ask::Places { id, page, around } => asked.places.push((id, page, around)),
            Ask::StopFinding => {
                (asked.find, asked.finding) = (None, None);
                asked.places.clear();
            }
        }
        self.news.notify_all();
    }

    /// Waits until `take` finds something.
    fn next<T>(&self, mut take: impl FnMut(&mut Asked) -> Option<T>) -> T {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(next) = take(&mut asked) {
                return next;
            }
            asked = self.news.wait(asked).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn with<T>(&self, look: impl FnOnce(&mut Asked) -> T) -> T {
        look(&mut self.asked.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

struct Engine {
    out: Out,
    todo: Arc<Todo>,
    without: BTreeSet<usize>,
    /// Who has it may work, when only one job may run at a time.
    turn: Option<Mutex<()>>,
}

impl Engine {
    /// Does `job`, and tells the window when it begins and ends. `None`: the engine made an error in it, or its page
    /// isn't to be touched.
    fn job<T>(&self, job: Job, work: impl FnOnce() -> T) -> Option<T> {
        if job.page().is_some_and(|page| self.without.contains(&page)) {
            return None;
        }
        let _turn = self.turn.as_ref().map(|turn| turn.lock().unwrap_or_else(PoisonError::into_inner));
        self.out.say(&Say::Begins(job), &[]);
        let done = catch_unwind(AssertUnwindSafe(work));
        self.out.say(&if done.is_ok() { Say::Ends(job) } else { Say::Failed(job) }, &[]);
        done.ok()
    }

    fn open(self, bytes: Vec<u8>) {
        let Some(opened) = self.job(Job::Open, || work::open(bytes)) else { return };
        let (doc, sizes, cut) = match opened {
            Ok(opened) => opened,
            Err(why) => return self.out.say(&Say::Refused(why), &[]),
        };
        self.out.say(&Say::Opened { sizes, cut }, &[]);
        let engine = Arc::new(self);
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        for _ in 0..DRAWERS.min(processors) {
            let (engine, doc) = (engine.clone(), doc.clone());
            start("draw", move || engine.draw(&doc));
        }
        let (finder, book) = (engine.clone(), doc.clone());
        start("find", move || finder.find(&book));
        let (copier, book) = (engine.clone(), doc.clone());
        start("copy", move || copier.copy(&book));
        start("read", move || engine.read(&doc));
    }

    /// Draws one tile after the other.
    fn draw(&self, doc: &Document) -> ! {
        loop {
            let tile = self.todo.next(|asked| {
                let at = asked.tiles.iter().position(|tile| !asked.drawing.contains(tile))?;
                let tile = asked.tiles.remove(at);
                asked.drawing.insert(tile);
                Some(tile)
            });
            match self.job(Job::Tile(tile), || work::draw(doc, tile)) {
                Some(Some((say, bytes))) => self.out.say(&say, &bytes),
                Some(None) => self.out.say(&Say::Failed(Job::Tile(tile)), &[]),
                // That was said already.
                None => {}
            }
            self.todo.with(|asked| asked.drawing.remove(&tile));
        }
    }

    /// Reads links, and does what the person does with the text.
    fn read(&self, doc: &Document) -> ! {
        enum Next {
            Page(usize),
            Text(Ask),
        }
        let mut selection: Option<Selection> = None;
        loop {
            let next = self.todo.next(|asked| {
                let text = asked.picks.pop_front().map(Next::Text);
                text.or_else(|| (!asked.pages.is_empty()).then(|| Next::Page(asked.pages.remove(0))))
            });
            match next {
                Next::Page(page) => {
                    if let Some(say) = self.job(Job::Page(page), || work::page(doc, page)) {
                        self.out.say(&say, &[]);
                    }
                }
                Next::Text(Ask::Select { pick, seen }) => {
                    match pick {
                        Pick::Start { page, at, clicks } => {
                            selection = self.job(Job::Select(page), || work::select(doc, page, at, clicks)).flatten();
                        }
                        Pick::Extend { page, at } => {
                            if let Some(selection) = &mut selection {
                                self.job(Job::Select(page), || work::extend(doc, selection, page, at));
                            }
                        }
                        Pick::All => selection = Some(work::all(doc)),
                        Pick::Nothing => selection = None,
                        Pick::Same => {}
                    }
                    let places = selection.iter().flat_map(|selection| {
                        (seen.0..seen.1.min(doc.page_count())).filter_map(move |page| {
                            let places = self.job(Job::Select(page), || work::places(doc, selection, page))?;
                            Some((page, places))
                        })
                    });
                    let places = places.filter(|(_, places)| !places.is_empty()).collect();
                    let any = selection.is_some_and(|selection| !selection.is_empty());
                    self.out.say(&Say::Selected { any, places }, &[]);
                }
                Next::Text(Ask::Copy { id }) => {
                    // The thread that copies takes it from here, and this one goes on with what the person does.
                    self.todo.with(|asked| asked.copy = (asked.copying == Some(id)).then_some((id, selection)));
                    self.todo.news.notify_all();
                }
                Next::Text(other) => unreachable!("{other:?} isn't about the text"),
            }
        }
    }

    /// Copies one selection after the other.
    fn copy(&self, doc: &Document) -> ! {
        loop {
            let (id, selection) = self.todo.next(|asked| asked.copy.take());
            self.copy_one(doc, id, selection);
        }
    }

    /// Ends without a word when nobody wants it any more.
    fn copy_one(&self, doc: &Document, id: u64, selection: Option<Selection>) {
        let pages = selection.map_or(0..0, |selection| {
            let (first, last) = selection.range();
            first.page..(last.page + 1).min(doc.page_count())
        });
        let of = pages.len();
        let (mut all, mut without, mut told) = (String::new(), 0, Instant::now());
        for (done, page) in pages.enumerate() {
            if self.todo.with(|asked| asked.copying != Some(id)) {
                return;
            }
            if told.elapsed() > TELLS {
                self.out.say(&Say::Copying { id, done, of }, &[]);
                told = Instant::now();
            }
            let selection = selection.as_ref().expect("without one there are no pages");
            match self.job(Job::Copy(page), || work::words(doc, selection, page)) {
                Some(words) if words.is_empty() => {}
                Some(words) => {
                    if !all.is_empty() {
                        all.push('\n');
                    }
                    all.push_str(&words);
                }
                None => without += 1,
            }
            if all.len() > crate::limits::COPY {
                return self.out.say(&Say::TooMuch { id }, &[]);
            }
        }
        // The last one is empty, so that there is one also when nothing was read.
        for piece in all.as_bytes().chunks(PIECE) {
            self.out.say(&Say::Copied { id, last: false, without }, piece);
        }
        self.out.say(&Say::Copied { id, last: true, without }, &[]);
    }

    /// Searches, and looks up where matches are.
    fn find(&self, doc: &Document) -> ! {
        let mut query = None;
        loop {
            enum Next {
                Find(u64, String, usize),
                Places(u64, usize, usize),
            }
            let next = self.todo.next(|asked| {
                let find = asked.find.take().map(|(id, words, from)| Next::Find(id, words, from));
                find.or_else(|| asked.places.pop().map(|(id, page, around)| Next::Places(id, page, around)))
            });
            match next {
                Next::Find(id, words, from) => {
                    let now = work::query(&words);
                    query = now.clone().map(|now| (id, now));
                    let pages = doc.page_count();
                    let mut without = 0;
                    for page in (from.min(pages)..pages).chain(0..from.min(pages)) {
                        let Some(now) = &now else { break };
                        if self.todo.with(|asked| asked.finding != Some(id)) {
                            break;
                        }
                        match self.job(Job::Find(page), || work::find(doc, now, page)) {
                            Some(0) => {}
                            Some(count) => self.out.say(&Say::Found { id, page, count }, &[]),
                            None => without += 1,
                        }
                        // Those on screen are marked while it goes on.
                        while let Some((id, page, around)) = self.todo.with(|asked| asked.places.pop()) {
                            self.places(doc, &query, id, page, around);
                        }
                    }
                    self.out.say(&Say::Searched { id, without }, &[]);
                }
                Next::Places(id, page, around) => self.places(doc, &query, id, page, around),
            }
        }
    }

    fn places(&self, doc: &Document, query: &Option<(u64, reader_core::Query)>, id: u64, page: usize, around: usize) {
        let Some((_, query)) = query.as_ref().filter(|(now, _)| *now == id) else { return };
        let first = around.saturating_sub(MARKS / 2);
        let places = self.job(Job::Find(page), || work::marks(doc, query, page, first)).unwrap_or_default();
        self.out.say(&Say::Places { id, page, first, places }, &[]);
    }
}
