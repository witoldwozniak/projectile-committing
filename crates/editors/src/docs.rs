//! Docs: Markdown, written in Rune's own text area.

use rune::El;

use crate::{Editor, EditorsHost, File, merge};

pub struct Docs;

impl Editor for Docs {
    fn name(&self) -> &'static str {
        "document"
    }
    fn endings(&self) -> &'static [&'static str] {
        &[".md", ".markdown"]
    }
    fn blank(&self) -> String {
        "# Untitled\n".to_owned()
    }
    fn check(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn merge(&self, base: &str, mine: &str, theirs: &str) -> Result<String, String> {
        merge::lines(base, mine, theirs)
    }
}

pub(crate) fn view<H: EditorsHost>(s: &H, file: &File) -> El {
    rune::text(file.text().to_owned()).font(look::text::BODY).color(s.look().text)
}
