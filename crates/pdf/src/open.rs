//! The PDFs that are on screen.

use std::cell::RefCell;

use rune::{El, Tx, Waker};

use crate::{Pdf, PdfHost, view};

/// So many stay open. One that is drawn again after more others begins at its first page.
const KEPT: usize = 8;

/// A file to draw.
pub struct File<'a> {
    /// Nothing else on screen has this key.
    pub key: &'a str,
    pub session: &'a str,
    pub path: &'a str,
    pub bytes: &'a [u8],
    /// Another one for each content of the file.
    pub version: u64,
}

struct Open {
    key: String,
    version: u64,
    pdf: Pdf,
}

/// A file that was drawn and isn't open yet, or not in this version.
struct Wanted {
    key: String,
    session: String,
    path: String,
    bytes: Vec<u8>,
    version: u64,
}

/// Keeps the PDFs that are on screen, and some that were.
#[derive(Default)]
pub struct Pdfs {
    /// Those drawn last are at the end.
    open: Vec<Open>,
    drawn: RefCell<Vec<String>>,
    // What `draw` found. It can only look at the window, so `poll` does the rest.
    wanted: RefCell<Vec<Wanted>>,
}

impl Pdfs {
    pub fn get(&self, key: &str) -> Option<&Pdf> {
        self.open.iter().find(|open| open.key == key).map(|open| &open.pdf)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Pdf> {
        self.open.iter_mut().find(|open| open.key == key).map(|open| &mut open.pdf)
    }

    #[cfg(test)]
    pub fn wanted_nothing(&self) -> bool {
        self.wanted.borrow().is_empty()
    }

    /// Runs before each frame. Returns whether something changed that is drawn.
    pub fn poll(&mut self, waker: &Waker, tx: &mut Tx) -> bool {
        let mut changed = false;
        for Wanted { key, session, path, bytes, version } in self.wanted.take() {
            let before = self.open.iter().position(|open| open.key == key).map(|at| self.open.remove(at).pdf);
            let mut pdf = before.unwrap_or_else(|| Pdf::new(&session, &path, waker.clone()));
            pdf.read(Ok(bytes));
            self.open.push(Open { key, version, pdf });
            changed = true;
        }
        for key in self.drawn.take() {
            if let Some(at) = self.open.iter().position(|open| open.key == key) {
                let open = self.open.remove(at);
                self.open.push(open);
            }
        }
        self.open.drain(..self.open.len().saturating_sub(KEPT));
        for open in &mut self.open {
            changed |= open.pdf.poll(tx);
        }
        changed
    }
}

/// Draws a file, and opens it when it isn't open in this version. The one before stays on screen until then.
pub fn draw<H: PdfHost>(s: &H, pdfs: &Pdfs, file: File, waker: &Waker) -> El {
    let File { key, session, path, bytes, version } = file;
    let here = pdfs.open.iter().any(|open| open.key == key && open.version == version);
    let mut wanted = pdfs.wanted.borrow_mut();
    if !here && !wanted.iter().any(|wanted| wanted.key == key && wanted.version == version) {
        // A version that nobody opened yet is old already.
        wanted.retain(|wanted| wanted.key != key);
        let [key, session, path] = [key, session, path].map(str::to_owned);
        wanted.push(Wanted { key, session, path, bytes: bytes.to_owned(), version });
        waker();
    }
    pdfs.drawn.borrow_mut().push(key.to_owned());
    view(s, key)
}

/// Whether the file with this name is a PDF.
pub fn is(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, end)| end.eq_ignore_ascii_case("pdf"))
}
