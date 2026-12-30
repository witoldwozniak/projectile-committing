//! Design: one HTML page that an agent draws. The user looks at it at the width of a phone, a tablet and a desktop,
//! comments on it and changes its texts, and doesn't drag anything around. The view is a page (`web/design/`), which shows
//! the file without anything in it that runs or loads.

use crate::{Asset, Editor, merge};

#[cfg(not(target_arch = "wasm32"))]
const PAGE: &[Asset] = include!("../web/design/dist/assets.rs");
#[cfg(target_arch = "wasm32")]
const PAGE: &[Asset] = &[];

pub struct Design;

impl Editor for Design {
    fn name(&self) -> &'static str {
        "design"
    }
    fn kind(&self) -> look::Kind {
        look::Kind::Design
    }
    fn endings(&self) -> &'static [&'static str] {
        &[".design.html"]
    }
    fn blank(&self) -> String {
        include_str!("../web/design/new.html").to_owned()
    }
    fn about(&self) -> &'static str {
        "One HTML page, which the user looks at 390, 820 and 1280 wide. Styles go into a <style> in the head. Scripts don't \
         run and nothing loads, not even a file beside it: put pictures in as data: addresses or as SVG. Close every \
         element, and give each text an element of its own, so that the user can change it."
    }
    /// As for [`crate::slides::Slides`]: every text is an HTML page, and a change goes to the place of one text.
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
