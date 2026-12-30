//! The PDFs that are on screen.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use rune::{El, Tx, Waker};

use crate::{Copies, Pdf, PdfHost, Spot, view};

/// How long a document that nobody sees stays open.
pub const UNSEEN: Duration = if cfg!(test) { Duration::from_millis(700) } else { Duration::from_secs(180) };
/// So many stay open besides those on screen.
const KEPT: usize = 4;
/// The places of so many closed ones are remembered.
const SPOTS: usize = 200;

/// A file to draw.
pub struct File<'a> {
    /// Where it is on screen. Files of other conversations and projects may have the same key.
    pub key: &'a str,
    pub session: &'a str,
    /// The folder that `path` is in.
    pub folder: &'a str,
    pub path: &'a str,
    pub bytes: &'a [u8],
    /// Another one for each content of the file while it is open, and from the beginning when it is opened again.
    pub version: u64,
    /// The harness's name for this content.
    pub from: &'a str,
}

/// Which content of a file it is.
type Version = (u64, String);

struct Open {
    key: String,
    version: Version,
    pdf: Pdf,
}

/// A file that was drawn and isn't open yet, or not in this version.
struct Wanted {
    key: String,
    session: String,
    path: String,
    bytes: Vec<u8>,
    version: Version,
}

/// Keeps the PDFs that are on screen, and for a while some that were.
#[derive(Default)]
pub struct Pdfs {
    open: Vec<Open>,
    /// Where those stood that were closed, because nobody saw them for long.
    spots: HashMap<String, Spot>,
    // What `draw` found. It can only look at the window, so `poll` does the rest.
    wanted: RefCell<Vec<Wanted>>,
    /// What other programs read.
    copies: Copies,
    /// What earlier windows left was looked for.
    #[cfg(not(target_arch = "wasm32"))]
    cleaned: bool,
}

impl Pdfs {
    pub fn get(&self, key: &str) -> Option<&Pdf> {
        self.open.iter().find(|open| open.key == key).map(|open| &open.pdf)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Pdf> {
        self.open.iter_mut().find(|open| open.key == key).map(|open| &mut open.pdf)
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.open.len()
    }

    #[cfg(test)]
    pub fn wanted_nothing(&self) -> bool {
        self.wanted.borrow().is_empty()
    }

    /// Removes what other programs read of the documents. The window closes.
    pub fn quit(&mut self) {
        self.copies.clear();
    }

    /// Runs before each frame. Returns whether something changed that is drawn.
    pub fn poll(&mut self, waker: &Waker, tx: &mut Tx) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if !std::mem::replace(&mut self.cleaned, true) {
            // Nobody waits for it, and the next window tries again.
            std::thread::spawn(|| {
                if let Err(problem) = crate::reader::elsewhere::clean(&std::env::temp_dir()) {
                    eprintln!("Old copies of PDFs weren't looked for: {problem}");
                }
            });
        }
        let mut changed = false;
        for Wanted { key, session, path, bytes, version } in self.wanted.take() {
            let before = self.open.iter().position(|open| open.key == key).map(|at| self.open.remove(at).pdf);
            let mut pdf = before.unwrap_or_else(|| {
                let mut pdf = Pdf::new(&session, &path, self.copies.keeper(), waker.clone());
                pdf.begin_at(self.spots.remove(&key));
                pdf
            });
            pdf.read(Ok(bytes));
            self.open.push(Open { key, version, pdf });
            changed = true;
        }
        self.close(tx);
        for open in &mut self.open {
            changed |= open.pdf.poll(tx);
        }
        changed
    }

    /// Closes those that nobody saw for long, and the oldest when there are many.
    fn close(&mut self, tx: &mut Tx) {
        let mut unseen: Vec<_> = self.open.iter().filter_map(|open| open.pdf.unseen()).collect();
        unseen.sort();
        let longest = unseen.get(KEPT).copied().unwrap_or(UNSEEN).min(UNSEEN);
        if self.spots.len() > SPOTS {
            self.spots.clear();
        }
        for closed in self.open.extract_if(.., |open| open.pdf.unseen().is_some_and(|unseen| unseen >= longest)) {
            self.spots.extend(closed.pdf.spot().map(|spot| (closed.key, spot)));
        }
        let next = self.open.iter().filter_map(|open| open.pdf.unseen()).max();
        next.into_iter().for_each(|unseen| tx.wake_after(UNSEEN.saturating_sub(unseen)));
    }
}

/// The key of a document. The numbers of tabs and versions begin anew in every conversation and for every file, and a
/// document stays here for a while after it was closed, so only all of this together says which one it is.
pub fn key_of(key: &str, session: &str, folder: &str, path: &str) -> String {
    format!("{key} in {session}: {folder}/{path}")
}

/// Draws a file, and opens it when it isn't open in this version. The one before stays on screen until then.
pub fn draw<H: PdfHost>(s: &H, pdfs: &Pdfs, file: File, waker: &Waker) -> El {
    let File { key, session, folder, path, bytes, version, from } = file;
    let key = &key_of(key, session, folder, path);
    let is_it = |(number, name): &Version| *number == version && name == from;
    let here = pdfs.open.iter().any(|open| open.key == *key && is_it(&open.version));
    let mut wanted = pdfs.wanted.borrow_mut();
    if !here && !wanted.iter().any(|wanted| wanted.key == *key && is_it(&wanted.version)) {
        // A version that nobody opened yet is old already.
        wanted.retain(|wanted| wanted.key != *key);
        let [key, session, path] = [key, session, path].map(str::to_owned);
        let version = (version, from.to_owned());
        wanted.push(Wanted { key, session, path, bytes: bytes.to_owned(), version });
        waker();
    }
    drop(wanted);
    view(s, key)
}

/// The key of a document's pages begins like this.
const PAGES: &str = "pdf-pages-";

/// The key of the pages of the document `key`, which take the keys of whoever reads it.
#[cfg_attr(target_arch = "wasm32", expect(dead_code, reason = "there are no pages in a browser"))]
pub fn pages_of(key: &str) -> String {
    format!("{PAGES}{key}")
}

/// Whether Rune's path `path` leads to the pages of a document.
pub fn leads_to_pages(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|last| last.trim_start_matches("#!").starts_with(PAGES))
}

/// Whether the file with this name is a PDF.
pub fn is(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, end)| end.eq_ignore_ascii_case("pdf"))
}
