//! Looks for the icon of an app or a website in the folder of its project. Reading files is the window's work, and decoding
//! them that of the crate `projects`.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use rune::Waker;

/// Where projects keep theirs, the likeliest first.
const FOLDERS: [&str; 12] = [
    "",
    "assets",
    "public",
    "static",
    "app",
    "src/app",
    "src/assets",
    "resources",
    "build",
    "icons",
    "src-tauri/icons",
    "docs",
];
/// Made for a square place, unlike most logos.
const NAMES: [&str; 6] = ["icon.svg", "icon.png", "app-icon.png", "apple-touch-icon.png", "favicon.svg", "favicon.png"];
/// In bytes. A larger one isn't an icon.
const LARGEST: u64 = 1024 * 1024;
/// A picture with fewer pixels on a side looks broken at the size of the strip.
const SMALLEST: u32 = 32;

type Found = (String, Arc<[u8]>);

pub struct Files {
    waker: Option<Waker>,
    /// The projects whose folders were looked at. Once for each window.
    asked: HashSet<String>,
    found: (Sender<Found>, Receiver<Found>),
}

impl Default for Files {
    fn default() -> Files {
        Files { waker: None, asked: HashSet::new(), found: channel() }
    }
}

impl Files {
    pub fn attach(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /// Looks into the folders of the projects that are new, beside the window: a disk can be slow.
    pub fn look_in(&mut self, homes: &[String]) {
        let Some(waker) = self.waker.clone() else { return };
        let new: Vec<String> = homes.iter().filter(|home| !self.asked.contains(*home)).cloned().collect();
        if new.is_empty() {
            return;
        }
        self.asked.extend(new.iter().cloned());
        let found = self.found.0.clone();
        std::thread::spawn(move || {
            for home in new {
                if let Some(bytes) = icon_in(Path::new(&home)) {
                    // The window may be gone by now.
                    if found.send((home, bytes.into())).is_err() {
                        return;
                    }
                    waker();
                }
            }
        });
    }

    pub fn found(&self) -> Vec<Found> {
        self.found.1.try_iter().collect()
    }
}

fn icon_in(home: &Path) -> Option<Vec<u8>> {
    // An agent can change what is in the folder. A link must not lead out of it, to something that isn't the project's.
    let home = home.canonicalize().ok()?;
    let folders = FOLDERS.map(|folder| home.join(folder));
    let files = folders.iter().flat_map(|folder| NAMES.iter().map(|name| folder.join(name)));
    let mut files = files.filter_map(|file| file.canonicalize().ok()).filter(|file| file.starts_with(&home));
    files.find_map(|file| read(&file))
}

/// What `file` holds, when it can be an icon. Anything else is no error: letters stand in its place.
fn read(file: &Path) -> Option<Vec<u8>> {
    // Not a pipe or a device, which would never end.
    let about = std::fs::metadata(file).ok()?;
    if !about.is_file() || about.len() > LARGEST {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(file).ok()?.take(LARGEST).read_to_end(&mut bytes).ok()?;
    (svg(&bytes) || square(&bytes)).then_some(bytes)
}

/// Whether this is an SVG, whatever its name says: its first element is the picture.
fn svg(text: &[u8]) -> bool {
    let Ok(mut rest) = std::str::from_utf8(text) else { return false };
    // What may stand before it.
    loop {
        rest = rest.trim_start_matches('\u{feff}').trim_start();
        let end = match rest {
            _ if rest.starts_with("<!--") => "-->",
            _ if rest.starts_with("<?") || rest.starts_with("<!") => ">",
            _ => return rest.starts_with("<svg"),
        };
        let Some(at) = rest.find(end) else { return false };
        rest = &rest[at + end.len()..];
    }
}

/// Whether this is a PNG that is as wide as it is tall, and large enough. Its first part says so.
fn square(png: &[u8]) -> bool {
    let side = |at: usize| png.get(at..at + 4).map(|four| u32::from_be_bytes(four.try_into().expect("four bytes")));
    let (wide, tall) = (side(16), side(20));
    png.starts_with(b"\x89PNG\r\n\x1a\n") && wide == tall && wide.is_some_and(|side| side >= SMALLEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The beginning of a PNG with this size.
    fn png(wide: u32, tall: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(wide.to_be_bytes());
        bytes.extend(tall.to_be_bytes());
        bytes
    }

    #[test]
    fn the_first_file_that_can_be_an_icon_is_taken() {
        let home = crate::kept::tests::nowhere();
        let write = |name: &str, bytes: &[u8]| {
            let file = home.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        };
        write("README.md", b"words");
        assert_eq!(icon_in(&home), None);
        write("icon.png", &png(640, 200));
        write("app-icon.png", &png(16, 16));
        write("favicon.png", b"no picture");
        write("favicon.svg", &vec![b' '; LARGEST as usize + 1]);
        std::fs::create_dir_all(home.join("icon.svg")).unwrap();
        assert_eq!(icon_in(&home), None, "a banner, a tiny one, no picture, a huge one and a folder");
        write("public/icon.png", &png(64, 64));
        assert_eq!(icon_in(&home), Some(png(64, 64)));
        std::fs::remove_dir(home.join("icon.svg")).unwrap();
        write("icon.svg", b"<svg/>");
        assert_eq!(icon_in(&home).as_deref(), Some(&b"<svg/>"[..]));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn only_a_picture_counts_as_one() {
        for text in ["<svg/>", "\u{feff}\n<?xml version='1.0'?>\n<!DOCTYPE svg>\n<!-- a > b -->\n<svg>"] {
            assert!(svg(text.as_bytes()), "{text}");
        }
        for text in ["", "words", "<html><svg/></html>", "<!-- <svg/>", "<?xml"] {
            assert!(!svg(text.as_bytes()), "{text}");
        }
        assert!(!svg(b"\xff<svg/>"));
    }

    #[cfg(unix)]
    #[test]
    fn no_link_leads_out_of_the_project() {
        use std::os::unix::fs::symlink;
        let folder = crate::kept::tests::nowhere();
        let (home, other) = (folder.join("home"), folder.join("home-of-another"));
        std::fs::create_dir_all(home.join("art")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("icon.svg"), "<svg/>").unwrap();
        symlink(other.join("icon.svg"), home.join("icon.svg")).unwrap();
        symlink(&other, home.join("assets")).unwrap();
        symlink("/dev/zero", home.join("icon.png")).unwrap();
        assert_eq!(icon_in(&home), None);
        // Inside the project a link is as good as the file, and the project itself may be reached through one.
        std::fs::write(home.join("art/lamp.svg"), "<svg id='lamp'/>").unwrap();
        symlink(home.join("art/lamp.svg"), home.join("favicon.svg")).unwrap();
        symlink(&home, folder.join("short")).unwrap();
        assert_eq!(icon_in(&folder.join("short")).as_deref(), Some(&b"<svg id='lamp'/>"[..]));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn each_folder_is_looked_at_once_beside_the_window() {
        let home = crate::kept::tests::nowhere();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("icon.svg"), "<svg/>").unwrap();
        let homes = [home.to_str().unwrap().to_owned(), "/nowhere/at/all".into()];
        let (woke, wakes) = channel();
        let mut files = Files::default();
        files.look_in(&homes);
        assert!(files.asked.is_empty(), "without a window there is nobody to tell");
        files.attach(Arc::new(move || _ = woke.send(())));
        (0..3).for_each(|_| files.look_in(&homes));
        wakes.recv_timeout(std::time::Duration::from_secs(10)).expect("it was found");
        assert_eq!(files.found(), [(homes[0].clone(), (&b"<svg/>"[..]).into())]);
        assert!(wakes.recv_timeout(std::time::Duration::from_millis(100)).is_err(), "once");
        std::fs::remove_dir_all(home).unwrap();
    }
}
