//! Opens a PDF and draws it with its bar and its search.

pub mod elsewhere;
pub(crate) mod samples;
mod scenes;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use look::{Look, corner, motion, size, space, text};
use reader_core::Size;
use rune::{El, KeyEvent, TextEdit, Tx, Waker, el, row};
use rune_kit::{FindBar, FindBarAppearance};
use rune_theme_opencode::icons;

use crate::open::pages_of;
use crate::process::{End, Heard, Process};
use crate::viewer::{self, Copied, Fit, Spot, Viewer};
use crate::wire::{Link, Say, To, Why};
use crate::{PdfHost, address, broken, frame, name, note};
pub use elsewhere::Copies;
use elsewhere::Keeper;
pub use scenes::scenes;

enum Content {
    /// Its content isn't here yet.
    Waiting,
    /// The process is reading it.
    Opening(Process),
    Open(Box<Viewer>),
    /// Why it can't be shown.
    Broken(String),
    /// The process can't be shut in on this system, so no document is read.
    Unprotected,
    /// Its process ended. Another one may do better.
    Ended(End),
}

/// A link that the person was asked about.
struct Doubt {
    address: String,
    question: String,
    /// It was clicked with Ctrl.
    other: bool,
}

/// A PDF on the display.
pub struct Pdf {
    session: String,
    path: String,
    waker: Waker,
    content: Content,
    /// The newest version of the file, for the process that reads it.
    bytes: Option<Arc<[u8]>>,
    /// A newer version, while the one before is still on screen.
    newer: Option<Process>,
    /// The end of the file is missing, and the person hasn't closed what says so.
    cut: bool,
    /// Where the view was, for the next version of the file.
    spot: Option<Spot>,
    /// The size and scale it was drawn in.
    room: Option<([f32; 2], f32)>,
    finding: bool,
    words: TextEdit,
    doubt: Option<Doubt>,
    /// Something changed outside of [`Self::poll`].
    news: bool,
    /// Since when nobody sees it.
    unseen: Option<Instant>,
    /// Another program is opening it.
    elsewhere: Option<Receiver<String>>,
    /// Why that failed.
    not_opened: Option<String>,
    /// Who keeps what other programs read.
    copies: Keeper,
}

impl Pdf {
    /// The file `path` of the project that `session` works in. [`Self::read`] brings its content.
    pub fn new(session: &str, path: &str, copies: Keeper, waker: Waker) -> Pdf {
        Pdf {
            session: session.to_owned(),
            path: path.to_owned(),
            waker,
            content: Content::Waiting,
            bytes: None,
            newer: None,
            cut: false,
            spot: None,
            room: None,
            finding: false,
            words: TextEdit::default(),
            doubt: None,
            news: false,
            unseen: None,
            elsewhere: None,
            not_opened: None,
            copies,
        }
    }

    /// The content of the file, or why it isn't there. A newer version takes the place of the one on screen as soon as
    /// it is open, at the same page.
    pub fn read(&mut self, content: Result<Vec<u8>, String>) {
        self.newer = None;
        match content {
            Ok(bytes) => {
                self.bytes = Some(bytes.into());
                self.open();
            }
            Err(problem) => {
                self.bytes = None;
                self.put(Content::Broken(problem));
            }
        }
        self.news = true;
        (self.waker)();
    }

    /// Starts a process for the newest version.
    fn open(&mut self) {
        let Some(bytes) = self.bytes.clone() else { return };
        let process = Process::start(bytes, BTreeSet::new(), false, self.waker.clone());
        if matches!(self.content, Content::Open(_)) {
            self.newer = Some(process);
        } else {
            self.put(Content::Opening(process));
        }
    }

    /// Where the view is, and where it was before the file was broken.
    pub fn spot(&self) -> Option<Spot> {
        match &self.content {
            Content::Open(viewer) => viewer.spot(),
            _ => self.spot,
        }
    }

    /// Opens at this place, like one that was closed there.
    pub fn begin_at(&mut self, spot: Option<Spot>) {
        self.spot = spot;
    }

    fn put(&mut self, content: Content) {
        self.spot = self.spot();
        if let Content::Open(viewer) = &self.content {
            self.room = viewer.room();
        }
        self.doubt = None;
        self.content = content;
    }

    /// Runs before each frame. Returns whether something changed that is drawn.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let news = self.hear() | self.hear_elsewhere() | std::mem::take(&mut self.news);
        let Content::Open(viewer) = &mut self.content else { return news };
        match viewer.poll(tx) {
            Ok(changed) => changed || news,
            Err(end) => {
                self.put(Content::Ended(end));
                true
            }
        }
    }

    /// Takes in what became of opening it in another program. Returns whether something changed.
    fn hear_elsewhere(&mut self) -> bool {
        let Some(told) = &self.elsewhere else { return false };
        match told.try_recv() {
            Ok(problem) => self.not_opened = Some(problem),
            Err(TryRecvError::Disconnected) => self.elsewhere = None,
            Err(TryRecvError::Empty) => return false,
        }
        true
    }

    /// Takes in what the process says that opens the file. Returns whether something changed.
    fn hear(&mut self) -> bool {
        let opening = match (&mut self.newer, &mut self.content) {
            (Some(process), _) | (None, Content::Opening(process)) => process,
            _ => return false,
        };
        let Some(heard) = opening.hear() else { return false };
        let content = match heard {
            Heard::Say(Say::Opened { sizes, cut }, _) if is_document(&sizes) => {
                let newer = self.newer.take();
                let process = match newer {
                    Some(process) => process,
                    None => match std::mem::replace(&mut self.content, Content::Waiting) {
                        Content::Opening(process) => process,
                        _ => unreachable!("one of the two is opening"),
                    },
                };
                self.show(process, sizes);
                self.cut = cut;
                return true;
            }
            Heard::Say(Say::Refused(Why::Unprotected), _) => Content::Unprotected,
            Heard::Say(Say::Refused(why), _) => Content::Broken(refused(why).to_owned()),
            // An error in the engine, or something that doesn't fit.
            Heard::Say(..) => Content::Ended(End::Failed),
            Heard::Ended(end, _) => Content::Ended(end),
        };
        self.newer = None;
        self.put(content);
        true
    }

    /// As if it had this many pages, on which nothing is to be seen. The tests of another program can't start the process.
    #[cfg(feature = "testing")]
    pub fn stand_in(&mut self, pages: usize) {
        self.bytes = Some(Arc::default());
        self.show(Process::silent(), vec![[595.0, 842.0]; pages]);
    }

    fn show(&mut self, process: Process, sizes: Vec<[f32; 2]>) {
        let copied = self.viewer_mut().is_some_and(|viewer| viewer.holds_copy());
        self.put(Content::Waiting);
        let sizes = sizes.into_iter().map(|[w, h]| Size::new(w, h)).collect();
        let bytes = self.bytes.clone().expect("it was opened from them");
        let mut viewer = Box::new(Viewer::new(process, bytes, sizes, self.spot, self.waker.clone()));
        if copied {
            viewer.tell_of_copy(Some(Copied::Lost));
        }
        if self.unseen.is_some() {
            viewer.show(false);
        }
        // Rune says how much room there is only when that changes.
        if let Some((size, scale)) = self.room {
            viewer.resize(size, scale);
        }
        if self.finding {
            viewer.search(&self.words.text);
        }
        self.content = Content::Open(viewer);
    }

    /// How long nobody has seen it, if nobody does and it does nothing for the person.
    pub fn unseen(&self) -> Option<Duration> {
        if matches!(&self.content, Content::Open(viewer) if viewer.holds_copy()) {
            return None;
        }
        self.unseen.map(|since| since.elapsed())
    }

    /// Whether somebody sees it. Nothing is done for one that nobody sees.
    fn is_seen(&mut self, seen: bool) {
        self.unseen = (!seen).then(Instant::now);
        self.viewer_mut().into_iter().for_each(|viewer| viewer.show(seen));
    }

    /// Waits until the file is open and all that a view of this size needs is there, for pictures and tests.
    fn settle(&mut self, size: (f32, f32), scale: f32) {
        const LONGEST: Duration = Duration::from_secs(60);
        let started = Instant::now();
        while self.newer.is_some() || matches!(self.content, Content::Opening(_)) {
            assert!(started.elapsed() < LONGEST, "the file opens in time");
            if !self.hear() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        if let Content::Open(viewer) = &mut self.content {
            viewer.resize([size.0, size.1], scale);
            assert!(viewer.wait(LONGEST), "everything is there in time");
        }
    }

    fn viewer_mut(&mut self) -> Option<&mut Viewer> {
        match &mut self.content {
            Content::Open(viewer) => Some(viewer),
            _ => None,
        }
    }

    /// Opens the search. The words of the one before are still there.
    fn find(&mut self) {
        self.finding = true;
        let words = self.words.text.clone();
        self.viewer_mut().into_iter().for_each(|viewer| viewer.search(&words));
    }

    fn end_find(&mut self) {
        self.finding = false;
        self.viewer_mut().into_iter().for_each(|viewer| viewer.search(""));
    }
}

/// Whether pages of these sizes can be laid out. The process checks that too, but it may lie.
fn is_document(sizes: &[[f32; 2]]) -> bool {
    !sizes.is_empty() && sizes.iter().flatten().all(|side| side.is_finite() && (0.0..1e7).contains(side))
}

/// What the person is told about a file that isn't opened.
fn refused(why: Why) -> &'static str {
    match why {
        Why::NoPdf => "It isn't a PDF, or it is damaged.",
        Why::Cut => {
            "It is damaged: its end is missing, and there is no whole page in the rest. Try to get the file again."
        }
        Why::Locked => "It is locked, and there is no way to enter a password here yet. Another program may open it.",
        Why::Key => "Its encryption is damaged, or of a kind that can't be read here.",
        Why::Unprotected => unreachable!("it has a page of its own"),
        Why::TooWide => "One of its pages is wider or taller than a kilometer.",
    }
}

/// What the person is told when the process ended.
fn ended(end: End) -> &'static str {
    match end {
        End::Slow => "Opening it takes too long.",
        End::Memory => "Opening it needs too much memory.",
        End::Failed => "An error stopped the part of the app that reads PDFs.",
        End::NotStarted => "The part of the app that reads PDFs didn't start.",
    }
}

/// Draws the document under `key`: a bar with its pages and its size, the search, and the pages.
pub fn view<H: PdfHost>(s: &H, key: &str) -> El {
    let look = s.look();
    let (comes, goes) = (key.to_owned(), key.to_owned());
    let frame = frame(look, key)
        .on_mount(move |s: &mut H, _: &mut Tx| s.pdf_mut(&comes).into_iter().for_each(|pdf| pdf.is_seen(true)))
        .on_unmount(move |s: &mut H, _: &mut Tx| s.pdf_mut(&goes).into_iter().for_each(|pdf| pdf.is_seen(false)));
    let Some(pdf) = s.pdf(key) else { return frame };
    match &pdf.content {
        Content::Waiting | Content::Opening(_) => frame.child(note(look, "Opening the PDF …", &pdf.path, None)),
        Content::Broken(problem) => frame.child(broken(look, &pdf.path, problem, None)),
        Content::Unprotected => {
            let mine = key.to_owned();
            let open = look::button(look, &format!("pdf-elsewhere-{key}"), "Open in another program");
            let open = open.on_press(move |s: &mut H, _: &mut Tx| open_elsewhere(s, &mine));
            let words =
                "This system can't keep a PDF away from your files (its kernel has no Landlock), so none is read here.";
            let words = pdf.not_opened.iter().fold(words.to_owned(), |words, problem| format!("{words} {problem}"));
            frame.child(broken(look, &pdf.path, &words, Some(open)))
        }
        Content::Ended(end) => {
            let mine = key.to_owned();
            let again = look::button(look, &format!("pdf-again-{key}"), "Try again");
            let again = again.on_press(move |s: &mut H, _: &mut Tx| s.pdf_mut(&mine).into_iter().for_each(Pdf::open));
            frame.child(broken(look, &pdf.path, ended(*end), Some(again)))
        }
        Content::Open(viewer) => {
            let bar = bar::<H>(look, viewer, key, pdf.finding);
            let find = pdf.finding.then(|| find_bar::<H>(look, pdf, viewer, key));
            let pages = {
                let (mine, asks) = (key.to_owned(), key.to_owned());
                viewer::view(
                    look,
                    viewer,
                    &pages_of(key),
                    move |s: &mut H| s.pdf_mut(&mine).and_then(Pdf::viewer_mut),
                    move |s: &mut H, link, tx| leave(s, &asks, &link, tx),
                )
            };
            let mine = key.to_owned();
            let frame = frame.on_key(move |s: &mut H, pressed: &KeyEvent, tx| self::key(s, &mine, pressed, tx));
            frame
                .child(bar.key("bar"))
                .child(look::line_across(look).key("line"))
                .children(find)
                .children(question::<H>(look, pdf, key))
                .children(pdf.cut.then(|| cut::<H>(look, key)))
                .child(pages)
                .children(copying::<H>(look, viewer, key))
                .children(viewer.over_link().map(|link| {
                    let words = |words: String, color| rune::text(words).font(text::SMALL).color(color).min_w(0.0);
                    let (host, address) = address::parts(&link.to);
                    // The end of a host says whose it is. The address gives way first.
                    let host = words(host, look.text).truncate_head().shrink();
                    let address = address.map(|address| words(address, look.muted).truncate().shrink_by(1e6));
                    // Over the pages, so that they don't move.
                    let strip = row()
                        .key("link")
                        .px(space::S)
                        .py(space::XS)
                        .max_w(640.0)
                        .gap(space::S)
                        .fill(look.raised)
                        .child(host)
                        .children(address);
                    strip.pin(None, None, Some(0.0), Some(0.0))
                }))
        }
    }
}

fn bar<H: PdfHost>(look: &Look, viewer: &Viewer, key: &str, finding: bool) -> El {
    let button = |part: &str, says: &str, glyph, act: fn(&mut Viewer)| {
        let mine = key.to_owned();
        look::icon_button(look, &format!("pdf-{part}-{key}"), says, glyph).on_press(move |s: &mut H, _: &mut Tx| {
            s.pdf_mut(&mine).and_then(Pdf::viewer_mut).into_iter().for_each(act);
        })
    };
    let words = |words: String| rune::text(words).font(text::SMALL).color(look.muted).nowrap();
    let mine = key.to_owned();
    let find = look::icon_button(look, &format!("pdf-find-{key}"), "Search in this PDF", &icons::MAGNIFYING_GLASS)
        .on_press(move |s: &mut H, tx: &mut Tx| toggle_find(s, &mine, tx));
    let (says, glyph) = match viewer.fit() {
        Fit::Page => ("Fit the width", &icons::OUTLINE_EXPAND),
        _ => ("Fit the whole page", &icons::COLLAPSE),
    };
    let fit = button("fit", says, glyph, |viewer| {
        viewer.set_fit(if viewer.fit() == Fit::Page { Fit::Width } else { Fit::Page });
    });
    let (page, pages) = (viewer.page() + 1, viewer.pages());
    let (page_words, zoom) = (format!("Page {page} of {pages}"), format!("{:.0} %", viewer.zoom() * 100.0));
    // Seven buttons, the two of these, and what is between them all. Without room for that, the page alone is said.
    let wide = |words: &str| rune::text::measure(words, &[], text::SMALL, None).0.ceil();
    let needs = 7.0 * look.icon + wide(&page_words) + wide(&zoom) + 9.0 * space::XS + 2.0 * space::S;
    let narrow = viewer.room().is_some_and(|([width, _], _)| width < needs);
    let (page_words, zoom) = if narrow { (format!("{page} of {pages}"), None) } else { (page_words, Some(zoom)) };
    row()
        .w_full()
        .h(size::HEADING)
        .shrink_by(0.0)
        .items_center()
        .gap(space::XS)
        .px(space::S)
        .child(button("before", "Page before", &icons::CHEVRON_LEFT, |v| v.go_to(v.page().saturating_sub(1))))
        .child(button("next", "Next page", &icons::CHEVRON_RIGHT, |v| v.go_to(v.page() + 1)))
        .child(words(page_words).truncate().shrink().min_w(0.0).key(format!("pdf-page-{key}")))
        .child(el().grow(1.0))
        .child(button("smaller", "Smaller", &icons::MINUS, Viewer::zoom_out))
        .children(zoom.map(words))
        .child(button("larger", "Larger", &icons::PLUS, Viewer::zoom_in))
        .child(fit)
        .child(if finding { find.fill(look.selected) } else { find })
}

fn find_bar<H: PdfHost>(look: &Look, pdf: &Pdf, viewer: &Viewer, key: &str) -> El {
    let (nth, count) = viewer.matches();
    let bar = FindBar::new(&pdf.words)
        .appearance(FindBarAppearance::Inline)
        .label("Search in this PDF")
        .placeholder("Search in this PDF")
        .key(format!("pdf-find-bar-{key}"))
        .input_key(format!("pdf-words-{key}"))
        .next_key(format!("pdf-next-match-{key}"))
        .previous_key(format!("pdf-match-before-{key}"))
        .close_key(format!("pdf-end-find-{key}"))
        .autofocus();
    let bar = if viewer.is_scan() {
        bar.status_text("This is a scan: its pages are pictures without text")
    } else if viewer.searching() && count == 0 {
        bar.status_text("Searching …")
    } else if viewer.searching() {
        bar.status_text(format!("{} of {count} so far", nth.map_or(0, |nth| nth + 1)))
    } else if viewer.unsearched() > 0 {
        let (nth, without) = (nth.map_or(0, |nth| nth + 1), viewer.unsearched());
        let pages = if without == 1 { "page" } else { "pages" };
        bar.status_text(format!("{nth} of {count}. {without} {pages} couldn't be searched"))
    } else {
        bar.matches(nth, count)
    };
    let (edit, change, step, close) = (key.to_owned(), key.to_owned(), key.to_owned(), key.to_owned());
    let again = key.to_owned();
    // A key in a text field doesn't come to what is around it.
    let bar = bar.on_key(move |s: &mut H, pressed: &KeyEvent, tx| self::key(s, &again, pressed, tx));
    bar.on_edit_opt(move |s: &mut H| s.pdf_mut(&edit).map(|pdf| &mut pdf.words))
        .on_change(move |s: &mut H, _| s.pdf_mut(&change).into_iter().for_each(Pdf::find))
        .on_step(move |s: &mut H, forward, _| {
            s.pdf_mut(&step).and_then(Pdf::viewer_mut).into_iter().for_each(|viewer| viewer.step_match(forward));
        })
        .on_close(move |s: &mut H, tx| end_find(s, &close, tx))
        .build(&look.kit())
        .transition(motion::arrive())
}

fn toggle_find<H: PdfHost>(s: &mut H, key: &str, tx: &mut Tx) {
    let Some(pdf) = s.pdf_mut(key) else { return };
    if pdf.finding {
        return end_find(s, key, tx);
    }
    pdf.find();
    tx.focus(format!("pdf-words-{key}"), true);
}

fn end_find<H: PdfHost>(s: &mut H, key: &str, tx: &mut Tx) {
    s.pdf_mut(key).into_iter().for_each(Pdf::end_find);
    tx.focus(pages_of(key), false);
}

/// Ctrl+F anywhere in the document opens the search.
fn key<H: PdfHost>(s: &mut H, key: &str, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    if !pressed.is_command('f') || pressed.mods.alt || pressed.mods.shift {
        return false;
    }
    let Some(pdf) = s.pdf_mut(key) else { return false };
    pdf.find();
    tx.focus(format!("pdf-words-{key}"), true);
    true
}

/// The question about `link` in the file `path`, if one has to be asked.
fn doubt_about(link: &Link, path: &str) -> Option<Doubt> {
    let To::Address(address) = &link.to else { return None };
    let question = address::doubt(&link.words, &address::leads(address, path)?)?;
    Some(Doubt { address: address.clone(), question, other: false })
}

/// Follows a link that leads out of the document. The file can come from anywhere, so all it gets is a web page, a mail
/// or a file of the project, as the window allows them, and the person is asked when it isn't plain where it leads.
/// Everything else is refused.
fn leave<H: PdfHost>(s: &mut H, key: &str, link: &Link, tx: &mut Tx) {
    let other = tx.mods().cmd;
    let Some(pdf) = s.pdf_mut(key) else { return };
    let wants = match &link.to {
        To::Address(address) => {
            if address::leads(address, &pdf.path).is_none() {
                let words = format!("A link in {} isn't followed: {}", name(&pdf.path), address.escape_debug());
                return s.say(words);
            }
            match doubt_about(link, &pdf.path) {
                Some(doubt) => pdf.doubt = Some(Doubt { other, ..doubt }),
                None => follow(s, key, address, other, tx),
            }
            return;
        }
        To::Other(what) => address::wants(*what),
        inside => unreachable!("the viewer goes to {inside:?}"),
    };
    let words = format!("This link in {} wants to {wants}. That isn't done here.", name(&pdf.path));
    s.say(words);
}

fn follow<H: PdfHost>(s: &mut H, key: &str, address: &str, other: bool, tx: &mut Tx) {
    let Some(pdf) = s.pdf(key) else { return };
    let (session, path) = (pdf.session.clone(), pdf.path.clone());
    s.follow(&session, address, Some(&path), other, tx);
}

/// So much of an address is shown under the question about it.
const ADDRESS: usize = 300;

/// The question about a link that may not lead where it seems to.
fn question<H: PdfHost>(look: &Look, pdf: &Pdf, key: &str) -> Option<El> {
    let doubt = pdf.doubt.as_ref()?;
    // All of it has to be read, however narrow the display is, and a host can be one long word.
    let words = |words: &str, color| rune::text(words.to_owned()).font(text::SMALL).color(color).wrap_anywhere();
    let (open, stay) = (key.to_owned(), key.to_owned());
    let open = look::button(look, &format!("pdf-follow-{key}"), "Open it").fill(look.selected).on_press(
        move |s: &mut H, tx: &mut Tx| {
            let Some(doubt) = s.pdf_mut(&open).and_then(|pdf| pdf.doubt.take()) else { return };
            follow(s, &open, &doubt.address, doubt.other, tx);
        },
    );
    let stay = look::button(look, &format!("pdf-stay-{key}"), "Cancel").fill(look.selected).on_press(
        move |s: &mut H, _: &mut Tx| {
            s.pdf_mut(&stay).into_iter().for_each(|pdf| pdf.doubt = None);
        },
    );
    // The question names the host, so a very long address needn't fill the display.
    let mut address: String = doubt.address.escape_debug().take(ADDRESS + 1).collect();
    if address.chars().count() > ADDRESS {
        address.pop();
        address.push('…');
    }
    let bar = rune::col().key(format!("pdf-doubt-{key}")).role("alert").label(doubt.question.clone());
    let bar = bar.w_full().shrink_by(0.0).gap(space::S).px(space::M).py(space::S).fill(look.raised);
    let bar = bar
        .child(words(&doubt.question, look.text))
        .child(words(&address, look.muted))
        .child(row().w_full().gap(space::S).child(el().grow(1.0)).child(open).child(stay));
    Some(bar.transition(motion::arrive()))
}

/// What says that the end of the file is missing. Its pages that are left look like a whole document.
fn cut<H: PdfHost>(look: &Look, key: &str) -> El {
    let mine = key.to_owned();
    let close = look::icon_button(look, &format!("pdf-cut-known-{key}"), "Close", &icons::CLOSE_SMALL)
        .on_press(move |s: &mut H, _: &mut Tx| s.pdf_mut(&mine).into_iter().for_each(|pdf| pdf.cut = false));
    let words = "This file is damaged: its end is missing, and pages may be missing too. Try to get the file again.";
    let bar = row().key(format!("pdf-cut-{key}")).role("status").label(words).w_full().shrink_by(0.0).items_center();
    let bar = bar.gap(space::S).px(space::M).py(space::XS).fill(look.raised);
    bar.child(rune::text(words).font(text::SMALL).color(look.text).wrap().grow(1.0).shrink().min_w(0.0)).child(close)
}

/// What says how far a copy is that takes a while, or how it ended. It is over the pages, so that they don't move.
fn copying<H: PdfHost>(look: &Look, viewer: &Viewer, key: &str) -> Option<El> {
    let button = |part: &str, says: &str, act: fn(&mut Viewer)| {
        let mine = key.to_owned();
        look::button(look, &format!("pdf-{part}-{key}"), says).fill(look.selected).on_press(
            move |s: &mut H, _: &mut Tx| {
                s.pdf_mut(&mine).and_then(Pdf::viewer_mut).into_iter().for_each(act);
            },
        )
    };
    let (words, button) = if let Some((done, of)) = viewer.copying() {
        (format!("Copying … {done} of {of} pages"), button("stop-copying", "Stop", Viewer::stop_copying))
    } else {
        let words = match viewer.copy_ended()? {
            Copied::Without(1) => "Copied without 1 page that couldn't be read.".to_owned(),
            Copied::Without(pages) => format!("Copied without {pages} pages that couldn't be read."),
            Copied::Waits { pages, without } => {
                let without = match without {
                    0 => String::new(),
                    1 => ", without 1 that couldn't be read".to_owned(),
                    without => format!(", without {without} that couldn't be read"),
                };
                format!("{pages} pages are ready to copy{without}. You copied something else in the meantime.")
            }
            Copied::TooMuch => "Nothing was copied: it is too much text at once. Select fewer pages.".to_owned(),
            Copied::Lost => "Nothing was copied: it was interrupted. Select the text and copy it again.".to_owned(),
        };
        (words, button("copy-known", "Close", |viewer| viewer.tell_of_copy(None)))
    };
    let now = matches!(viewer.copy_ended(), Some(Copied::Waits { .. })).then(|| {
        let mine = key.to_owned();
        let now = look::button(look, &format!("pdf-copy-now-{key}"), "Copy now").fill(look.selected).shrink_by(0.0);
        now.on_press(move |s: &mut H, tx: &mut Tx| {
            let words = s.pdf_mut(&mine).and_then(Pdf::viewer_mut).and_then(Viewer::take_waiting);
            words.into_iter().for_each(|words| tx.copy(words));
        })
    });
    let strip = row()
        .key(format!("pdf-copying-{key}"))
        .role("status")
        .label(words.clone())
        .max_w(480.0)
        .shrink()
        .min_w(0.0)
        .items_center();
    // In a narrow display the buttons stand below the words.
    let strip = strip.flex_wrap().gap(space::M).px(space::M).py(space::S).radius(corner::ROW).fill(look.raised);
    let strip = strip
        .child(rune::text(words).font(text::SMALL).color(look.text).wrap().shrink().min_w(150.0))
        .children(now)
        .child(button.shrink_by(0.0));
    // Above where a link says where it leads, and as wide as it needs to be.
    let place = row().key("copying").child(strip);
    Some(place.pin(Some(space::L), None, Some(space::L), Some(space::XL * 2.0)).transition(motion::arrive()))
}

/// Opens the document in the user's own program: the file itself when it is on this computer, or else a copy.
fn open_elsewhere<H: PdfHost>(s: &mut H, key: &str) {
    let Some(pdf) = s.pdf(key) else { return };
    let folder = s.store().session(&pdf.session).map(|session| std::path::PathBuf::from(&session.directory));
    let original = folder.map(|folder| folder.join(&pdf.path));
    let Some(pdf) = s.pdf_mut(key) else { return };
    let Some(bytes) = pdf.bytes.clone() else { return };
    pdf.not_opened = None;
    pdf.elsewhere = Some(elsewhere::open(original, name(&pdf.path), bytes, pdf.copies.clone(), pdf.waker.clone()));
}
