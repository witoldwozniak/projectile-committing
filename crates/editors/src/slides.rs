//! Slides: an HTML file in which each `<section>` is a slide of 1280 by 720. An agent writes it, and the user changes its
//! texts, adds and removes slides, comments on them, and exports them as a PDF. The view is a page (`web/slides/`), which
//! shows the file without anything in it that runs or loads.

use crate::{Asset, Editor, merge};

#[cfg(not(target_arch = "wasm32"))]
const PAGE: &[Asset] = include!("../web/slides/dist/assets.rs");
#[cfg(target_arch = "wasm32")]
const PAGE: &[Asset] = &[];

pub struct Slides;

impl Editor for Slides {
    fn name(&self) -> &'static str {
        "presentation"
    }
    fn kind(&self) -> look::Kind {
        look::Kind::Slides
    }
    fn endings(&self) -> &'static [&'static str] {
        &[".slides.html"]
    }
    fn blank(&self) -> String {
        include_str!("../web/slides/new.html").to_owned()
    }
    fn about(&self) -> &'static str {
        "HTML. Each <section> is one slide of 1280 by 720, and nothing else is shown. Styles go into a <style> in the head. \
         Scripts don't run and nothing loads, not even a file beside it: put pictures in as data: addresses or as SVG. \
         Close every element, and give each text an element of its own, so that the user can change it. For the PDF, give \
         the page the same size with @page { size: 1280px 720px; margin: 0 }."
    }
    /// Every text is an HTML page. A change goes to the place of one text, and what the page can't tell apart it leaves to
    /// the agent, so nothing can be lost.
    fn check(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn merge(&self, base: &str, mine: &str, theirs: &str) -> Result<String, String> {
        merge::lines(base, mine, theirs)
    }
    fn page(&self) -> Option<&'static [Asset]> {
        Some(PAGE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_text_here_and_a_new_slide_there_come_together() {
        let base = Slides.blank();
        let mine = base.replace("<h1>Title</h1>", "<h1>Harbor lights</h1>");
        let theirs = base.replace("</section>\n", "</section>\n<section>\n  <h2>Two</h2>\n</section>\n");
        assert!(mine != base && theirs != base);
        let both = Slides.merge(&base, &mine, &theirs).unwrap();
        assert!(both.contains("Harbor lights") && both.contains("<h2>Two</h2>"));
        assert_eq!(both.matches("<section>").count(), 2);
    }
}
