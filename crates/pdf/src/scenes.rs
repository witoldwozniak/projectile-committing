use super::*;
use host::{Place, Scene, Stage};
use rune::Cx;

/// The size of the pictures.
pub const SIZE: (f32, f32) = (860.0, 900.0);
pub const KEY: &str = "docs/handbook.pdf";

pub type Window = Stage<Option<Pdf>>;

impl PdfHost for Window {
    fn pdf(&self, key: &str) -> Option<&Pdf> {
        self.part.as_ref().filter(|_| key == KEY)
    }
    fn pdf_mut(&mut self, key: &str) -> Option<&mut Pdf> {
        self.part.as_mut().filter(|_| key == KEY)
    }
}

pub fn scenes() -> Vec<Scene> {
    let scene = |name, about, make| Scene::new(name, about, SIZE, make, draw);
    vec![
        scene("pdf/long", "A PDF of 40 pages, between two of them", |look| window(look, long())),
        scene("pdf/search", "Its search, with the third match marked", |look| window(look, searched())),
        scene("pdf/scan", "A scanned PDF, and what its search says", |look| window(look, scan())),
        scene("pdf/broken", "A file that isn't a PDF any more", |look| window(look, broken())),
    ]
}

pub fn window(look: Look, pdf: Pdf) -> Window {
    Stage::new(Some(pdf), look, &[], Place::Home)
}

pub fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    view(s, KEY)
}

/// `bytes`, opened and drawn. The scenes don't poll, so nothing may be left to do.
fn opened(bytes: Vec<u8>) -> Pdf {
    let mut pdf = Pdf::new("ses_first", KEY, std::sync::Arc::new(|| {}));
    pdf.read(Ok(bytes));
    pdf.settle(inside(false), SCALE);
    pdf
}

/// The room for the pages.
fn inside(finding: bool) -> (f32, f32) {
    let find = if finding { FIND } else { 0.0 };
    (SIZE.0, SIZE.1 - size::HEADING - size::LINE - find)
}

/// How tall the bar of the search is.
const FIND: f32 = 32.0;
/// What a picture is drawn with, so its letters are sharp.
const SCALE: f32 = 2.0;

fn long() -> Pdf {
    let mut pdf = opened(samples::long(40));
    let viewer = pdf.viewer_mut().expect("it opens");
    viewer.go_to(3);
    viewer.scroll_to_gap();
    pdf.settle(inside(false), SCALE);
    pdf
}

fn searched() -> Pdf {
    let mut pdf = opened(samples::long(40));
    pdf.words = TextEdit::new("lens");
    pdf.find();
    pdf.settle(inside(true), SCALE);
    let viewer = pdf.viewer_mut().expect("it opens");
    viewer.wait_search();
    (0..2).for_each(|_| viewer.step_match(true));
    pdf.settle(inside(true), SCALE);
    pdf
}

fn scan() -> Pdf {
    let mut pdf = opened(samples::scanned(2));
    pdf.words = TextEdit::new("lamp");
    pdf.find();
    pdf.settle(inside(true), SCALE);
    pdf
}

fn broken() -> Pdf {
    let mut bytes = samples::long(3);
    // Nothing of a PDF is left in it.
    bytes.iter_mut().for_each(|byte| *byte = byte.wrapping_add(1));
    opened(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pages are drawn beforehand for the room they get. In another one they would be drawn anew, and be missing.
    #[test]
    fn the_scenes_know_their_room() {
        for (pdf, finding) in [(long(), false), (searched(), true)] {
            let drawn = host::draw(window(Look::dark(), pdf), SIZE, draw);
            let (_, top) = drawn.find(&format!("pdf-pages-{KEY}")).expect("the pages are there");
            assert!((top - (SIZE.1 - inside(finding).1 / 2.0)).abs() < 0.6, "with the search: {finding}");
        }
    }
}
