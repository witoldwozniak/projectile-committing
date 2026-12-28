//! PDFs on the display: read, searched and selected, not changed. The pages are drawn by a part of Darkline (`viewer`).
//!
//! The display keeps a [`Pdf`] for each file and hands it out through [`PdfHost`]. It gives a file's content to
//! [`Pdf::read`], again when the file has changed, calls [`Pdf::poll`] before each frame and draws it with [`view`].
//!
//! In a browser there is only a message in the place of the pages (`browser`).

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod reader;
#[cfg(not(target_arch = "wasm32"))]
mod viewer;

use host::Host;
use look::{Look, space, text};
use rune::{El, col};

#[cfg(target_arch = "wasm32")]
pub use browser::{Pdf, key, view};
#[cfg(not(target_arch = "wasm32"))]
pub use reader::{Pdf, key, scenes, view};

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
fn note(look: &Look, title: &str, words: &str) -> El {
    let title = rune::text(title.to_owned()).font(text::NAME).color(look.text);
    let words = rune::text(words.to_owned()).font(text::BODY).color(look.muted);
    let words = col().max_w(420.0).gap(space::XS).items_center().child(title).child(words);
    col().grow(1.0).w_full().center().padding(space::XL).child(words)
}

/// Why the file `path` can't be shown.
fn broken(look: &Look, path: &str, problem: &str) -> El {
    let title = format!("{} can't be shown", name(path));
    note(look, &title, problem).role("alert").label(format!("{title}. {problem}"))
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
