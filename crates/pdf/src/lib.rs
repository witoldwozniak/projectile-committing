//! PDFs on the display: read, searched and selected, not changed. The pages are drawn by a part of Darkline (`viewer`).
//!
//! The display keeps a [`Pdf`] for each file and hands it out through [`PdfHost`]. It gives a file's content to
//! [`Pdf::read`], again when the file has changed, calls [`Pdf::poll`] before each frame and draws it with [`view`].

// They wait for the pages, which a browser can't.
#[cfg(not(target_arch = "wasm32"))]
mod samples;
#[cfg(not(target_arch = "wasm32"))]
mod scenes;
#[cfg(test)]
mod tests;
mod viewer;

use std::sync::mpsc::{Receiver, channel};

use host::Host;
use look::{Look, motion, size, space, text};
use reader_core::{Document, Error, ErrorKind, LinkTarget, PageKind};
use rune::{El, KeyEvent, TextEdit, Tx, Waker, col, el, row};
use rune_kit::{FindBar, FindBarAppearance};
use rune_theme_opencode::icons;

#[cfg(not(target_arch = "wasm32"))]
pub use scenes::scenes;
use viewer::{Fit, Spot, Viewer};

/// Installs what a browser has to load for documents that come without their fonts: Darkline's 14 standard fonts and the
/// tables for Chinese, Japanese and Korean (its `scripts/web.sh` makes both files). Without them such text isn't drawn.
/// Says which of the two can't be read.
#[cfg(target_arch = "wasm32")]
pub fn install_fonts(fonts: &[u8], tables: &[u8]) -> Result<(), &'static str> {
    if !reader_core::install_web_standard_fonts(fonts) {
        return Err("The standard fonts for PDFs can't be read.");
    }
    if !reader_core::install_web_cmaps(tables) {
        return Err("The tables for Chinese, Japanese and Korean text in PDFs can't be read.");
    }
    Ok(())
}

/// The window, as this part sees it.
pub trait PdfHost: Host {
    /// The document that is shown under `key`, unless it was closed.
    fn pdf(&self, key: &str) -> Option<&Pdf>;
    fn pdf_mut(&mut self, key: &str) -> Option<&mut Pdf>;
}

/// So many pages from the first on tell whether a document is a scan.
const SAMPLE: usize = 5;

/// A document and whether it is a scan, or why it can't be shown.
type Opened = Result<(Document, bool), String>;

enum Content {
    /// Nothing came yet, or it is being read.
    Opening,
    Open {
        viewer: Box<Viewer>,
        /// Its pages are pictures without text.
        scan: bool,
    },
    /// Why it can't be shown.
    Broken(String),
}

/// A PDF on the display.
pub struct Pdf {
    session: String,
    path: String,
    waker: Waker,
    content: Content,
    opened: Option<Receiver<Opened>>,
    /// Where the view was, for the next version of the file.
    spot: Option<Spot>,
    finding: bool,
    words: TextEdit,
}

impl Pdf {
    /// The file `path` of the project that `session` works in. [`Self::read`] brings its content.
    pub fn new(session: &str, path: &str, waker: Waker) -> Pdf {
        let content = Content::Opening;
        let (session, path, words) = (session.to_owned(), path.to_owned(), TextEdit::default());
        Pdf { session, path, waker, content, opened: None, spot: None, finding: false, words }
    }

    /// The content of the file, or why it isn't there. A newer version takes the place of the one on screen as soon as
    /// it is open, at the same page.
    pub fn read(&mut self, content: Result<Vec<u8>, String>) {
        let (send, opened) = channel();
        self.opened = Some(opened);
        let waker = self.waker.clone();
        viewer::spawn("pdf-open", move || {
            let opened = content.and_then(|bytes| open(bytes).map_err(|problem| why(&problem)));
            // The tab may be closed by now.
            send.send(opened).ok();
            waker();
        });
    }

    fn show(&mut self, content: Content) {
        if let Content::Open { viewer, .. } = &self.content {
            self.spot = viewer.spot();
        }
        self.content = content;
    }

    /// Runs before each frame. Returns whether something changed that is drawn.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let opened = self.opened.as_ref().and_then(|opened| opened.try_recv().ok());
        let news = opened.is_some();
        if let Some(opened) = opened {
            self.take(opened);
        }
        match &mut self.content {
            Content::Open { viewer, .. } => viewer.poll(tx) || news,
            _ => news,
        }
    }

    fn take(&mut self, opened: Opened) {
        self.opened = None;
        let room = self.viewer_mut().and_then(|viewer| viewer.room());
        self.show(Content::Opening);
        self.content = match opened {
            Err(problem) => Content::Broken(problem),
            Ok((doc, scan)) => {
                let mut viewer = Box::new(Viewer::new(doc, self.spot, self.waker.clone()));
                // Rune says how much room there is only when that changes.
                if let Some((size, scale)) = room {
                    viewer.resize(size, scale);
                }
                if self.finding {
                    viewer.search(&self.words.text);
                }
                Content::Open { viewer, scan }
            }
        };
    }

    /// Waits until the file is open and the pages for a view of this size are drawn, for pictures and tests.
    #[cfg(not(target_arch = "wasm32"))]
    fn settle(&mut self, size: (f32, f32), scale: f32) {
        const LONGEST: std::time::Duration = std::time::Duration::from_secs(60);
        if let Some(opened) = &self.opened {
            let opened = opened.recv_timeout(LONGEST).expect("a file opens in time");
            self.take(opened);
        }
        if let Content::Open { viewer, .. } = &mut self.content {
            viewer.resize([size.0, size.1], scale);
            assert!(viewer.wait(LONGEST), "the pages are drawn in time");
        }
    }

    fn viewer_mut(&mut self) -> Option<&mut Viewer> {
        match &mut self.content {
            Content::Open { viewer, .. } => Some(viewer),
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

/// Reads a file. It is somebody else's, so nothing in it may stop the app.
fn open(bytes: Vec<u8>) -> Result<(Document, bool), Error> {
    let doc = Document::from_bytes(bytes, None)?;
    let pages = doc.page_count();
    if pages == 0 {
        return Err(Error::new(ErrorKind::Truncated, "no pages"));
    }
    let kinds: Vec<PageKind> = (0..pages.min(SAMPLE)).filter_map(|page| Some(doc.analyze(page).ok()?.kind)).collect();
    let pictures = kinds.iter().filter(|kind| **kind == PageKind::ImageOnly).count();
    let scan = pictures > 0 && !kinds.contains(&PageKind::Text);
    Ok((doc, scan))
}

/// What the person is told about a file that doesn't open.
fn why(problem: &Error) -> String {
    match problem.kind {
        ErrorKind::Encrypted => {
            "It is locked, and there is no way to enter a password here yet. Another program may open it.".into()
        }
        ErrorKind::Truncated => "There is no whole page in it. It may be cut short.".into(),
        ErrorKind::InvalidPdf => "It isn't a PDF, or it is damaged.".into(),
        _ => format!("Reading it failed: {}.", problem.message),
    }
}

/// Draws the document under `key`: a bar with its pages and its size, the search, and the pages.
pub fn view<H: PdfHost>(s: &H, key: &str) -> El {
    let look = s.look();
    let frame = col().key(format!("pdf-{key}")).w_full().h_full().fill(look.chat);
    let Some(pdf) = s.pdf(key) else { return frame };
    let note = |title: &str, words: &str| {
        let title = rune::text(title.to_owned()).font(text::NAME).color(look.text);
        let words = rune::text(words.to_owned()).font(text::BODY).color(look.muted);
        let words = col().max_w(420.0).gap(space::XS).items_center().child(title).child(words);
        frame_center(words)
    };
    match &pdf.content {
        Content::Opening => frame.child(note("Opening the PDF …", &pdf.path)),
        Content::Broken(problem) => {
            let title = format!("{} can't be shown", name(&pdf.path));
            frame.child(note(&title, problem).role("alert").label(format!("{title}. {problem}")))
        }
        Content::Open { viewer, scan } => {
            let bar = bar::<H>(look, viewer, key, pdf.finding);
            let find = pdf.finding.then(|| find_bar::<H>(look, pdf, viewer, *scan, key));
            let pages = {
                let (mine, asks) = (key.to_owned(), key.to_owned());
                viewer::view(
                    look,
                    viewer,
                    &format!("pdf-pages-{key}"),
                    move |s: &mut H| s.pdf_mut(&mine).and_then(Pdf::viewer_mut),
                    move |s: &mut H, target, tx| leave(s, &asks, target, tx),
                )
            };
            frame.child(bar).child(look::line_across(look)).children(find).child(pages)
        }
    }
}

fn frame_center(child: El) -> El {
    col().grow(1.0).w_full().center().padding(space::XL).child(child)
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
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
    row()
        .w_full()
        .h(size::HEADING)
        .shrink_by(0.0)
        .items_center()
        .gap(space::XS)
        .px(space::S)
        .child(button("before", "Page before", &icons::CHEVRON_LEFT, |v| v.go_to(v.page().saturating_sub(1))))
        .child(button("next", "Next page", &icons::CHEVRON_RIGHT, |v| v.go_to(v.page() + 1)))
        .child(words(format!("Page {} of {}", viewer.page() + 1, viewer.pages())).key(format!("pdf-page-{key}")))
        .child(el().grow(1.0))
        .child(button("smaller", "Smaller", &icons::MINUS, Viewer::zoom_out))
        .child(words(format!("{:.0} %", viewer.zoom() * 100.0)))
        .child(button("larger", "Larger", &icons::PLUS, Viewer::zoom_in))
        .child(fit)
        .child(if finding { find.fill(look.selected) } else { find })
}

fn find_bar<H: PdfHost>(look: &Look, pdf: &Pdf, viewer: &Viewer, scan: bool, key: &str) -> El {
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
    let bar = if scan {
        bar.status_text("This is a scan: its pages are pictures without text")
    } else if let Some(problem) = viewer.search_problem() {
        bar.status_text(format!("The search stopped: {problem}"))
    } else if viewer.searching() && count == 0 {
        bar.status_text("Searching …")
    } else {
        bar.matches(nth, count)
    };
    let (edit, change, step, close) = (key.to_owned(), key.to_owned(), key.to_owned(), key.to_owned());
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
    tx.focus(format!("pdf-pages-{key}"), false);
}

/// A key that nothing with the focus took, while the document under `key` is in front. Returns whether it did something.
pub fn key<H: PdfHost>(s: &mut H, key: &str, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    let open = s.pdf_mut(key).and_then(Pdf::viewer_mut).is_some();
    if !open || !pressed.is_command('f') || pressed.mods.alt || pressed.mods.shift {
        return false;
    }
    s.pdf_mut(key).into_iter().for_each(Pdf::find);
    tx.focus(format!("pdf-words-{key}"), true);
    true
}

/// Follows a link that leads out of the document. The file can come from anywhere, so all it gets is a web page, a mail
/// or a file of the project, as the window allows them. Everything else is refused.
fn leave<H: PdfHost>(s: &mut H, key: &str, target: LinkTarget, tx: &mut Tx) {
    let Some(pdf) = s.pdf(key) else { return };
    let (session, path) = (pdf.session.clone(), pdf.path.clone());
    let wants = match target {
        LinkTarget::Uri(link) => return s.follow(&session, &link, Some(&path), tx.mods().cmd, tx),
        LinkTarget::Page { .. } => unreachable!("the viewer goes there"),
        LinkTarget::GoToR { .. } => "open another file",
        LinkTarget::Named(_) => "use a command of a PDF program",
        LinkTarget::Media(_) => "play something",
        LinkTarget::SetOcgState(_) => "show or hide a layer",
        LinkTarget::JavaScript(_) => "run a script",
        LinkTarget::SubmitForm { .. } => "send a form",
        LinkTarget::Launch { .. } => "start a program",
        LinkTarget::View3D { .. } => "turn a 3D model",
    };
    s.say(format!("This link in {} wants to {wants}. That isn't done here.", name(&path)));
}
