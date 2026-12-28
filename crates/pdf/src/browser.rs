//! PDFs aren't drawn in a browser. An error in the library that reads them ends the whole app there, because nothing can
//! catch it, and a file from anywhere may cause one. There are no threads either, so a heavy page would stop the window.

use rune::{El, Tx, Waker};

use crate::{PdfHost, broken, frame};

/// There are no places in one.
#[derive(Clone, Copy)]
pub enum Spot {}

/// There are no other programs either.
#[derive(Default)]
pub struct Copies;

pub struct Keeper;

impl Copies {
    pub fn keeper(&self) -> Keeper {
        Keeper
    }

    pub fn clear(&mut self) {}
}

/// A PDF on the display, of which only the name is shown.
pub struct Pdf {
    path: String,
}

impl Pdf {
    pub fn new(_: &str, path: &str, _: Keeper, _: Waker) -> Pdf {
        Pdf { path: path.to_owned() }
    }

    pub fn read(&mut self, _: Result<Vec<u8>, String>) {}

    pub fn spot(&self) -> Option<Spot> {
        None
    }

    pub fn unseen(&self) -> Option<std::time::Duration> {
        None
    }

    pub fn begin_at(&mut self, _: Option<Spot>) {}

    pub fn poll(&mut self, _: &mut Tx) -> bool {
        false
    }
}

pub fn view<H: PdfHost>(s: &H, key: &str) -> El {
    let frame = frame(s.look(), key);
    let words = "PDFs are only shown on the computer.";
    match s.pdf(key) {
        Some(pdf) => frame.child(broken(s.look(), &pdf.path, words, None)),
        None => frame,
    }
}
