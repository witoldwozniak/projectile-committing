//! The icons of projects: the picture that a project has, or the icon in its folder, or letters in a color that someone
//! chose for it or that its name gets.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use look::{Look, corner, size, text};
use rune::{Color, El, Image, ImageCache, SurfaceFit, Waker, el};

use crate::ProjectsHost;

/// A picture that is larger than this isn't an icon. In bytes, as it stands in the address: that is read while the window
/// draws, so it has to be little.
const LARGEST: usize = 256 * 1024;
/// Screens that show more pixels for each point than this get no sharper picture.
const SHARP: f32 = 2.0;

/// An icon this small has room for one letter.
const SMALL: f32 = 16.0;

/// The pictures that were read, by the folder of their project.
#[derive(Default)]
pub struct Pictures {
    cache: Option<ImageCache>,
    all: HashMap<String, (u64, Image)>,
    /// The icons that the window found in the folders of projects.
    files: HashMap<String, Arc<[u8]>>,
    /// How many of them could be drawn the last time.
    ready: usize,
    /// The projects changed, so there may be others.
    pub stale: bool,
}

impl Pictures {
    /// `waker` is called when a picture was decoded, which happens beside the window.
    pub fn attach(&mut self, waker: Waker) {
        (self.cache, self.stale) = (Some(ImageCache::new(waker)), true);
    }

    /// Waits for all of them, for a scene that is drawn once. Returns whether every one could be read.
    pub fn wait(&self) -> bool {
        self.all.values().fold(true, |all, (_, image)| image.wait().is_ok() && all)
    }
}

/// The window found an icon in the folder of the project `home`: `bytes` is what the file holds. It shows where the project
/// has no picture of its own and nobody chose a color for its letters.
pub fn found<H: ProjectsHost>(s: &mut H, home: &str, bytes: Arc<[u8]>) {
    let pictures = &mut s.projects_mut().pictures;
    pictures.files.insert(home.to_owned(), bytes);
    pictures.stale = true;
}

/// What the picture of a project is read from.
enum Source {
    Address(String),
    File(Arc<[u8]>),
}

/// Reads the pictures that are new. Returns whether there is more to draw than before.
pub fn poll<H: ProjectsHost>(s: &mut H) -> bool {
    if s.projects().pictures.stale {
        let (projects, files) = (&s.store().projects, &s.projects().pictures.files);
        let known = projects.order().iter().filter_map(|home| {
            let project = projects.at(home);
            let picture = project.and_then(|project| project.picture.clone()).map(Source::Address);
            let chosen = project.is_some_and(|project| project.color.is_some());
            let file = || files.get(home).filter(|_| !chosen).cloned().map(Source::File);
            Some((home.clone(), picture.or_else(file)?))
        });
        let known: Vec<(String, Source)> = known.collect();
        let pictures = &mut s.projects_mut().pictures;
        if let Some(cache) = &pictures.cache {
            pictures.stale = false;
            pictures.all.retain(|home, _| known.iter().any(|(known, _)| known == home));
            for (home, source) in known {
                let mut hash = DefaultHasher::new();
                match &source {
                    Source::Address(address) => address.hash(&mut hash),
                    Source::File(bytes) => bytes.hash(&mut hash),
                }
                let hash = hash.finish();
                if pictures.all.get(&home).is_some_and(|(before, _)| *before == hash) {
                    continue;
                }
                pictures.all.remove(&home);
                let bytes = match source {
                    Source::Address(address) => content(&address),
                    Source::File(bytes) => Some(bytes.to_vec()),
                };
                if let Some(bytes) = bytes {
                    pictures.all.insert(home, (hash, cache.load_scaled(bytes, size::PROJECT, SHARP)));
                }
            }
        }
    }
    let pictures = &mut s.projects_mut().pictures;
    let ready = pictures.all.values().filter(|(_, image)| image.is_ready()).count();
    std::mem::replace(&mut pictures.ready, ready) != ready
}

/// The project's own picture, once it could be read.
pub fn picture<'a, H: ProjectsHost>(s: &'a H, home: &str) -> Option<&'a Image> {
    let (_, image) = s.projects().pictures.all.get(home)?;
    (image.is_ready() && image.error().is_none()).then_some(image)
}

/// The icon of the project in the folder `home`. It has letters until its picture is there, and when that can't be read.
pub fn icon<H: ProjectsHost>(s: &H, home: &str, side: f32) -> El {
    let look = s.look();
    let corner = corner::PROJECT * side / size::PROJECT;
    if let Some(image) = picture(s, home) {
        return el().size(side, side).shrink_by(0.0).radius(corner).pixels_fit(image.pixels(), SurfaceFit::Fill);
    }
    let name = s.store().projects.name(home);
    if side > SMALL {
        return look::project(look, name, side).fill(color(s, home));
    }
    let letter = look::letters(name).chars().take(1).collect::<String>();
    let letter = rune::text(letter).font(text::BADGE).color(look.on_fill);
    el().size(side, side).shrink_by(0.0).center().radius(corner).fill(color(s, home)).child(letter)
}

/// The color behind a project's letters: the one that someone chose for it, or one that its name gets. Two that stand next
/// to each other never get the same, because then only the letters would tell them apart.
pub fn color<H: ProjectsHost>(s: &H, home: &str) -> Color {
    let (look, projects) = (s.look(), &s.store().projects);
    let chosen = |home: &String| {
        projects.at(home).and_then(|project| project.color.as_deref()).and_then(|name| named(look, name))
    };
    let order = projects.order();
    let mut above = None;
    for (at, one) in order.iter().enumerate() {
        let below = order.get(at + 1).and_then(chosen);
        let color = chosen(one).unwrap_or_else(|| {
            let first = look.tint(projects.name(one)).fill;
            let from = look.tints.iter().position(|tint| tint.fill == first).expect("it is one of them");
            let mut others = look.tints.iter().cycle().skip(from).take(look.tints.len()).map(|tint| tint.fill);
            others.find(|color| above != Some(*color) && below != Some(*color)).expect("there are more than two")
        });
        if one == home {
            return color;
        }
        above = Some(color);
    }
    // It stands in no list.
    look.tint(projects.name(home)).fill
}

/// OpenCode's names for colors, in ours.
fn named(look: &Look, name: &str) -> Option<Color> {
    let tint = |at: usize| Some(look.tints[at].fill);
    match name {
        "green" => tint(1),
        "pink" => tint(2),
        "purple" => tint(3),
        "blue" => tint(4),
        "yellow" => tint(5),
        "cyan" => tint(6),
        "orange" => tint(7),
        "red" => Some(look.news),
        "gray" => Some(look.muted.mix(Color::BLACK, 0.45)),
        _ => None,
    }
}

/// What a `data:` address holds, when it is an image. Nothing is fetched for another address.
fn content(address: &str) -> Option<Vec<u8>> {
    if address.len() > LARGEST {
        return None;
    }
    let (kind, content) = address.strip_prefix("data:image/")?.split_once(',')?;
    if kind.split(';').any(|word| word.eq_ignore_ascii_case("base64")) {
        return STANDARD.decode(content.trim()).ok();
    }
    // Letters outside of what an address can hold stand as %3C.
    let mut bytes = Vec::with_capacity(content.len());
    let mut rest = content.as_bytes();
    while let [first, after @ ..] = rest {
        let hex = |at: usize| after.get(at).and_then(|digit| char::from(*digit).to_digit(16));
        match (first, hex(0), hex(1)) {
            (b'%', Some(high), Some(low)) => {
                bytes.push((high * 16 + low) as u8);
                rest = &after[2..];
            }
            _ => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_images_that_are_in_the_address_are_read() {
        assert_eq!(content("data:image/png;base64,aGk=").as_deref(), Some(&b"hi"[..]));
        assert_eq!(content("data:image/svg+xml,%3Csvg%2F%3E 5%").as_deref(), Some(&b"<svg/> 5%"[..]));
        for other in ["https://example.org/a.png", "data:text/html,hi", "data:image/png;base64,!", "/etc/passwd", ""] {
            assert_eq!(content(other), None, "{other}");
        }
    }
}
