//! PDFs on the display: read, searched and selected, not changed. The pages are drawn by a part of Darkline (`viewer`).
//!
//! The window keeps [`Pdfs`] and hands them out through [`PdfHost`]. Wherever the display has a PDF to show, it calls
//! [`draw`] with the content, and [`Pdfs::poll`] before each frame.
//!
//! The engine that reads a PDF runs in a process of its own (`engine`), because a file from anywhere can make it take
//! forever or fill the memory. It is the same program: `main` begins with [`is_reader`] and [`read_for_the_window`].
//!
//! In a browser there is only a message in the place of the pages (`browser`).

#[cfg(not(target_arch = "wasm32"))]
mod address;
#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod engine;
#[cfg(not(target_arch = "wasm32"))]
mod limits;
mod open;
#[cfg(not(target_arch = "wasm32"))]
mod process;
#[cfg(not(target_arch = "wasm32"))]
mod reader;
#[cfg(not(target_arch = "wasm32"))]
mod viewer;
#[cfg(not(target_arch = "wasm32"))]
mod wire;

use host::Host;
use look::{Look, space, text};
use rune::{El, col};

#[cfg(target_arch = "wasm32")]
use browser::Copies;
#[cfg(target_arch = "wasm32")]
pub use browser::{Pdf, Spot, view};
#[cfg(not(target_arch = "wasm32"))]
pub use engine::{is_reader, read_for_the_window};
pub use open::{File, Pdfs, draw, is, key_of, leads_to_pages};
#[cfg(not(target_arch = "wasm32"))]
use reader::Copies;
#[cfg(not(target_arch = "wasm32"))]
pub use reader::{Pdf, scenes, view};
#[cfg(not(target_arch = "wasm32"))]
pub use viewer::Spot;

/// The window, as this part sees it.
pub trait PdfHost: Host {
    /// The document that is shown under `key`, unless it was closed.
    fn pdf(&self, key: &str) -> Option<&Pdf>;
    fn pdf_mut(&mut self, key: &str) -> Option<&mut Pdf>;
}

fn frame(look: &Look, key: &str) -> El {
    col().key(format!("pdf-{key}")).w_full().h_full().fill(look.chat)
}

/// Words in the place of the pages.
fn note(look: &Look, title: &str, words: &str, button: Option<El>) -> El {
    let title = rune::text(title.to_owned()).font(text::NAME).color(look.text);
    let words = rune::text(words.to_owned()).font(text::BODY).color(look.muted);
    let words = col().max_w(420.0).gap(space::XS).items_center().child(title).child(words);
    let button = button.map(|button| col().pt(space::M).child(button));
    let words = words.children(button);
    col().grow(1.0).w_full().center().padding(space::XL).child(words)
}

/// Why the file `path` can't be shown.
fn broken(look: &Look, path: &str, problem: &str, button: Option<El>) -> El {
    let title = format!("{} can't be shown", name(path));
    note(look, &title, problem, button).role("alert").label(format!("{title}. {problem}"))
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
