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
    fn endings(&self) -> &'static [&'static str] {
        &[".design.html"]
    }
    fn blank(&self) -> String {
        include_str!("../web/design/new.html").to_owned()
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
