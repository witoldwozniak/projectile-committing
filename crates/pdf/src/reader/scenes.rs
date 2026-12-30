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
        scene("pdf/link", "A link whose text names another address, after a click", |look| window(look, link())),
        Scene::new(
            "pdf/link-narrow",
            "The same in a narrow display, with a host that is one long word",
            NARROW,
            |look| window(look, link_narrow()),
            draw,
        ),
        scene("pdf/strip", "Where a link leads whose host is very long, under the pointer", |look| {
            window(look, strip())
        }),
        scene("pdf/given-up", "A page that ended its process, among others", |look| window(look, given_up())),
        scene("pdf/searching", "Its search, while it goes on", |look| window(look, searching())),
        scene("pdf/copying", "A copy of many pages, which can be stopped", |look| window(look, copying())),
        Scene::new(
            "pdf/too-much-text",
            "A copy that was too much, in a narrow display",
            NARROW,
            |look| window(look, too_much_text()),
            draw,
        ),
        Scene::new(
            "pdf/copy-waits",
            "A copy that doesn't replace what was copied meanwhile, in a narrow display",
            NARROW,
            |look| window(look, copy_waits()),
            draw,
        ),
        scene("pdf/cut", "A file whose end is missing", |look| window(look, cut())),
        scene("pdf/ended", "A file that took too long to open", |look| window(look, ended_early())),
        scene("pdf/unprotected", "A system that can't shut in what reads a PDF", |look| window(look, unprotected())),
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
    let mut pdf = Pdf::new("ses_first", KEY, Copies::default().keeper(), std::sync::Arc::new(|| {}));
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
const FIND: f32 = 36.0;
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
    (0..2).for_each(|_| viewer.step_match(true));
    pdf.settle(inside(true), SCALE);
    pdf
}

fn searching() -> Pdf {
    let mut pdf = searched();
    pdf.viewer_mut().expect("it opens").seem_to_search();
    pdf
}

fn copying() -> Pdf {
    let mut pdf = long();
    pdf.viewer_mut().expect("it opens").seem_to_copy(12, 40);
    pdf
}

fn too_much_text() -> Pdf {
    let mut pdf = opened(samples::long(40));
    pdf.settle((NARROW.0, NARROW.1 - size::HEADING - size::LINE), SCALE);
    pdf.viewer_mut().expect("it opens").tell_of_copy(Some(Copied::TooMuch));
    pdf
}

fn copy_waits() -> Pdf {
    let mut pdf = opened(samples::long(40));
    pdf.settle((NARROW.0, NARROW.1 - size::HEADING - size::LINE), SCALE);
    let waits = Copied::Waits { pages: 1200, without: 0 };
    pdf.viewer_mut().expect("it opens").tell_of_copy(Some(waits));
    pdf
}

fn cut() -> Pdf {
    let mut pdf = opened(samples::cut());
    let size = (SIZE.0, inside(false).1 - CUT);
    pdf.settle(size, SCALE);
    pdf.viewer_mut().expect("it opens").go_to(usize::MAX);
    pdf.settle(size, SCALE);
    pdf
}

/// How tall the bar about a file without its end is.
const CUT: f32 = 40.0;

fn scan() -> Pdf {
    let mut pdf = opened(samples::scanned(2));
    pdf.words = TextEdit::new("lamp");
    pdf.find();
    pdf.settle(inside(true), SCALE);
    pdf
}

fn link() -> Pdf {
    let mut pdf = opened(samples::letters(&[("https://bank.example", "https://bank.example@evil.example/")]));
    let link = pdf.viewer_mut().expect("it opens").links_of(0)[0].clone();
    pdf.settle((SIZE.0, inside(false).1 - QUESTION), SCALE);
    pdf.doubt = doubt_about(&link, KEY);
    pdf
}

fn strip() -> Pdf {
    let host = format!("bank.example.{}.evil.example", ["w".repeat(60), "m".repeat(60)].join("."));
    let mut pdf = opened(samples::letters(&[("The tide tables", &format!("https://{host}/tides"))]));
    let viewer = pdf.viewer_mut().expect("it opens");
    let link = viewer.links_of(0)[0].clone();
    viewer.point_at(link);
    pdf
}

fn link_narrow() -> Pdf {
    let address = format!("https://bank.example.{}.evil.example/", "w".repeat(60));
    let mut pdf = opened(samples::letters(&[("https://bank.example", &address)]));
    let link = pdf.viewer_mut().expect("it opens").links_of(0)[0].clone();
    pdf.settle((NARROW.0, NARROW.1 - size::HEADING - size::LINE - LONG_QUESTION), SCALE);
    pdf.doubt = doubt_about(&link, KEY);
    pdf
}

/// How tall the question about a link is.
const QUESTION: f32 = 102.0;
const LONG_QUESTION: f32 = 246.0;
/// As narrow as a display gets.
const NARROW: (f32, f32) = (300.0, 560.0);

fn given_up() -> Pdf {
    let mut pdf = opened(samples::long(5));
    let viewer = pdf.viewer_mut().expect("it opens");
    viewer.give_up(1, End::Slow);
    viewer.go_to(1);
    pdf.settle(inside(false), SCALE);
    pdf
}

fn ended_early() -> Pdf {
    let mut pdf = opened(samples::long(1));
    pdf.content = Content::Ended(End::Slow);
    pdf
}

fn unprotected() -> Pdf {
    let mut pdf = opened(samples::long(1));
    pdf.content = Content::Unprotected;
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
        let height = |finding| inside(finding).1;
        let long_question = NARROW.1 - size::HEADING - size::LINE - LONG_QUESTION;
        for (what, pdf, size, pages) in [
            ("a long one", long(), SIZE, height(false)),
            ("the search", searched(), SIZE, height(true)),
            ("a file without its end", cut(), SIZE, height(false) - CUT),
            ("a link", link(), SIZE, height(false) - QUESTION),
            ("a link in a narrow display", link_narrow(), NARROW, long_question),
        ] {
            let drawn = host::draw(window(Look::dark(), pdf), size, draw);
            let (_, middle) = drawn.find(&format!("pdf-pages-{KEY}")).expect("the pages are there");
            let there = (size.1 - middle) * 2.0;
            assert!((there - pages).abs() < 1.2, "{what}: the pages have {there} and not {pages}");
        }
    }

    /// The page is what a narrow bar still says in full.
    #[test]
    fn a_narrow_bar_says_the_page_and_leaves_out_the_size() {
        let says = |pdf, size| host::words(&mut host::draw(window(Look::dark(), pdf), size, draw));
        let wide = says(link(), SIZE);
        assert!(wide.contains("Page 1 of ") && wide.contains(" %"), "{wide}");
        let narrow = says(link_narrow(), NARROW);
        assert!(narrow.contains("1 of ") && !narrow.contains("Page 1 of ") && !narrow.contains(" %"), "{narrow}");
    }
}
