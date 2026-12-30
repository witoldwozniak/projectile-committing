//! Small pictures of files that somebody attached, in the text box and in a message. They are read beside the window, and
//! what is in them decides what they are: a name or a kind can lie.

use std::collections::HashMap;

use rune::{El, Image, ImageCache, ImageLimits, SurfaceFit, Waker, el};

use crate::{Look, corner};

/// How wide and high a small picture is.
pub const SIDE: f32 = 64.0;
/// How wide and high a whole picture is at least.
const LEAST: f32 = 16.0;
/// Pixels for each point, for sharp screens.
const SHARP: f32 = 2.0;
/// The most pixels that are read. A small file can unfold to far more, and a photo has fewer.
const MOST: u64 = 64_000_000;
/// After so many bytes the next frame goes on, because taking a large file out of its message stops the window.
const AT_ONCE: usize = 2_000_000;
/// The longest side of what is read.
const LONGEST: u32 = 16_384;

/// The small pictures that are on the screen, by names that the part chooses. They are squares of [`SIDE`], or whole with
/// [`Small::within`].
#[derive(Default)]
pub struct Small {
    /// How wide and high whole pictures are at most.
    whole: Option<[f32; 2]>,
    cache: Option<(ImageCache, Waker)>,
    known: HashMap<String, Known>,
}

struct Known {
    /// `None`: it is no picture that can be shown here.
    image: Option<Image>,
    /// The view was told that it is here, or can't be read.
    told: bool,
}

impl Small {
    /// Pictures that are shown whole, at most `wide` and `high`, and never larger than they are.
    pub fn within([wide, high]: [f32; 2]) -> Small {
        Small { whole: Some([wide, high]), ..Small::default() }
    }

    /// Whether the picture `name` was asked for.
    pub fn knows(&self, name: &str) -> bool {
        self.known.contains_key(name)
    }

    /// Reads the pictures with these `names`, and forgets the others. `content` gives what is in one, and is asked once.
    /// Returns whether one arrived, so that the view has to be drawn again. A part calls it before each frame.
    pub fn need(
        &mut self,
        names: &[String],
        waker: impl FnOnce() -> Waker,
        content: impl Fn(&str) -> Option<Vec<u8>>,
    ) -> bool {
        self.known.retain(|name, _| names.contains(name));
        if names.is_empty() {
            return false;
        }
        let (cache, waker) = self.cache.get_or_insert_with(|| {
            let waker = waker();
            (ImageCache::new(waker.clone()), waker)
        });
        let side = self.whole.map_or(SIDE, |[wide, high]| wide.max(high));
        let mut taken = 0;
        for name in names {
            if self.known.contains_key(name) {
                continue;
            }
            if taken > AT_ONCE {
                waker();
                break;
            }
            self.known.entry(name.clone()).or_insert_with(|| {
                let content = content(name);
                taken += content.as_ref().map_or(0, Vec::len);
                let content = content.filter(|content| is_picture(content));
                let limits = ImageLimits::new().with_first_frame_only(true);
                let limits = limits.with_max_source_pixels(MOST).with_max_source_side(LONGEST);
                let read = |content| cache.load_scaled_with_limits(content, side, SHARP, limits);
                Known { image: content.map(read), told: false }
            });
        }
        let mut arrived = false;
        for known in self.known.values_mut().filter(|known| !known.told) {
            let is_here = |image: &Image| image.intrinsic_size().is_some() || image.error().is_some();
            known.told = known.image.as_ref().is_none_or(is_here);
            arrived |= known.told;
        }
        arrived
    }

    /// The small picture `name`, whole or with its sides cut off to a square. It is an empty square until it was read.
    /// `None`: it can't be shown, and its name has to do.
    pub fn draw(&self, look: &Look, name: &str) -> Option<El> {
        let image = self.known.get(name)?.image.as_ref().filter(|image| image.error().is_none())?;
        let square = empty(look);
        Some(match (image.intrinsic_size(), self.whole) {
            (None, _) => square,
            (Some(_), None) => square.pixels_fit(image.pixels(), SurfaceFit::Fill),
            (Some(size), Some(most)) => {
                let [wide, high] = size;
                let scale = (most[0] / wide).min(most[1] / high).min(1.0);
                // One that is only a line can still be clicked.
                let [wide, high] = [wide * scale, high * scale].map(|side| side.max(LEAST));
                // The height follows, so that no bars stand around it where there is less room.
                let place = place(look).w(wide).aspect_ratio(wide / high).max_w_full().shrink_by(1.0).self_start();
                place.pixels_fit(image.pixels(), SurfaceFit::Fit)
            }
        })
    }
}

/// The place of a picture that isn't read yet.
pub fn empty(look: &Look) -> El {
    place(look).size(SIDE, SIDE).shrink_by(0.0)
}

fn place(look: &Look) -> El {
    el().radius(corner::ROW).fill(look.selected)
}

/// Whether `content` begins like one of the pictures that are shown small. An SVG is a program for drawing, and isn't.
fn is_picture(content: &[u8]) -> bool {
    let begins: [&[u8]; 4] = [b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"GIF87a", b"GIF89a"];
    let webp = content.starts_with(b"RIFF") && content.get(8..12) == Some(b"WEBP");
    webp || begins.iter().any(|begins| content.starts_with(begins))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;

    /// A picture of one color, not compressed, whose head says that it is `says` wide and high.
    fn png(side: u32, says: u32) -> Vec<u8> {
        fn part(out: &mut Vec<u8>, name: &[u8], data: &[u8]) {
            out.extend((data.len() as u32).to_be_bytes());
            let from = out.len();
            out.extend(name);
            out.extend(data);
            let mut sum = u32::MAX;
            for byte in &out[from..] {
                sum ^= u32::from(*byte);
                (0..8).for_each(|_| sum = sum >> 1 ^ (0xedb8_8320 & (sum & 1).wrapping_neg()));
            }
            out.extend((!sum).to_be_bytes());
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let head = [&says.to_be_bytes()[..], &says.to_be_bytes(), &[8, 0, 0, 0, 0]].concat();
        part(&mut out, b"IHDR", &head);
        let rows: Vec<u8> = (0..side).flat_map(|_| [0].into_iter().chain((0..side).map(|_| 200))).collect();
        let (mut a, mut b) = (1_u32, 0_u32);
        for byte in &rows {
            a = (a + u32::from(*byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        let len = rows.len() as u16;
        let data = [&[0x78, 1, 1][..], &len.to_le_bytes(), &(!len).to_le_bytes(), &rows, &(b << 16 | a).to_be_bytes()];
        part(&mut out, b"IDAT", &data.concat());
        part(&mut out, b"IEND", &[]);
        out
    }

    fn read(content: Vec<u8>) -> (Small, bool) {
        let mut small = Small::default();
        let names = ["one".to_owned()];
        let end = Instant::now() + Duration::from_secs(20);
        while !small.need(&names, || Arc::new(|| {}), |_| Some(content.clone())) {
            assert!(Instant::now() < end, "it is read, or it is said that it can't be");
            std::thread::sleep(Duration::from_millis(5));
        }
        let shows = small.draw(&Look::dark(), "one").is_some();
        (small, shows)
    }

    #[test]
    fn a_whole_picture_keeps_its_shape_and_isnt_made_larger() {
        for (side, wanted) in [(9, 16.0), (40, 40.0), (200, 100.0)] {
            let mut small = Small::within([300.0, 100.0]);
            let end = Instant::now() + Duration::from_secs(20);
            assert!(!small.knows("one"));
            while !small.need(&["one".into()], || Arc::new(|| {}), |_| Some(png(side, side))) {
                assert!(Instant::now() < end, "it is read");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(small.knows("one"));
            let view = move |small: &Small, _: &mut rune::Cx<Small>| {
                rune::row().child(small.draw(&Look::dark(), "one").expect("it can be read").key("it"))
            };
            let mut drawn = rune::Runtime::new(small, view, (500.0, 400.0), rune::Env::new(true, 1.0));
            drawn.frame(0.0);
            let [_, _, wide, high] = drawn.presented("it").expect("it is drawn").0;
            assert_eq!((wide, high), (wanted, wanted), "{side}");
            // Where there is less room it gets lower too.
            drawn.set_viewport((60.0, 400.0), 1.0);
            drawn.frame(0.0);
            let [_, _, wide, high] = drawn.presented("it").expect("it is drawn").0;
            assert_eq!((wide, high), (f32::min(wanted, 60.0), f32::min(wanted, 60.0)), "{side}");
        }
    }

    /// Twenty photos in one message stopped the window for half a second.
    #[test]
    fn large_files_are_taken_one_in_each_frame() {
        use std::cell::Cell;
        use std::sync::atomic::{AtomicU32, Ordering};
        let names: Vec<String> = (0..5).map(|at| at.to_string()).collect();
        let (taken, woken) = (Cell::new(0), Arc::new(AtomicU32::new(0)));
        let mut small = Small::default();
        for frame in 1..=6 {
            let wakes = Arc::clone(&woken);
            let waker = || -> Waker { Arc::new(move || _ = wakes.fetch_add(1, Ordering::Relaxed)) };
            small.need(&names, waker, |_| {
                taken.set(taken.get() + 1);
                Some(vec![0; 3_000_000])
            });
            assert_eq!(taken.get(), frame.min(5));
        }
        assert_eq!(woken.load(Ordering::Relaxed), 4, "it asks for the next frame until all are there");
    }

    #[test]
    fn a_picture_is_shown_and_let_go_of() {
        let (mut small, shows) = read(png(9, 9));
        assert!(shows);
        assert!(!small.need(&["one".into()], || unreachable!("there is one"), |_| unreachable!("it was read")));
        assert!(!small.need(&[], || unreachable!("nothing is read"), |_| None) && small.known.is_empty());
    }

    /// The name does for these.
    #[test]
    fn what_is_no_picture_or_too_large_is_not_shown() {
        let cut = png(9, 9)[..60].to_vec();
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec();
        let all = [("a text", b"no picture".to_vec()), ("cut off", cut), ("an SVG", svg), ("huge", png(9, 16_000))];
        for (what, content) in all {
            assert!(!read(content).1, "{what}");
        }
    }
}
