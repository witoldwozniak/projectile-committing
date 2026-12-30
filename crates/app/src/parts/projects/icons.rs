//! Looks for the icon of an app or a website in the folder of its project. Reading files is the window's work, and decoding
//! them that of the crate `projects`.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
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
        for home in new {
            if types::is_own(&home) {
                // Its folder is a copy of this program, whose icon is known.
                self.found.0.send((home, Arc::from(&include_bytes!("../../../../../team/desktop/icon.svg")[..]))).ok();
                waker();
                continue;
            }
            // Each on its own, so that a folder on a disk that doesn't answer holds back no other.
            let (found, waker) = (self.found.0.clone(), waker.clone());
            std::thread::spawn(move || {
                if let Some(bytes) = icon_in(Path::new(&home)) {
                    // The window may be gone by now.
                    if found.send((home, bytes.into())).is_ok() {
                        waker();
                    }
                }
            });
        }
    }

    pub fn found(&self) -> Vec<Found> {
        self.found.1.try_iter().collect()
    }
}

fn icon_in(home: &Path) -> Option<Vec<u8>> {
    // An agent can change what is in the folder. A link must not lead out of it, to something that isn't the project's.
    let home = home.canonicalize().ok()?;
    let folders = FOLDERS.map(|folder| home.join(folder));
    let mut files = folders.iter().flat_map(|folder| NAMES.iter().map(|name| folder.join(name)));
    files.find_map(|file| read(&home, &file))
}

/// What `file` holds, when it can be an icon in the folder `home`. Anything else is no error: letters stand in its place.
fn read(home: &Path, file: &Path) -> Option<Vec<u8>> {
    // Everything is asked of the opened file, because another program may put something else in its place meanwhile.
    let file = (open(file).ok()?, file);
    let about = file.0.metadata().ok()?;
    if !about.is_file() || about.len() > LARGEST || !place(&file.0, file.1)?.starts_with(home) {
        return None;
    }
    let mut bytes = Vec::new();
    file.0.take(LARGEST).read_to_end(&mut bytes).ok()?;
    (svg(&bytes) || square(&bytes)).then_some(bytes)
}

/// Opens `file` without waiting: a pipe would have to be written to first.
fn open(file: &Path) -> std::io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        /// `O_NONBLOCK`, which the standard library has no name for.
        const NO_WAITING: i32 = if cfg!(any(target_os = "linux", target_os = "android")) { 0o4000 } else { 0x4 };
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, NO_WAITING);
    }
    options.open(file)
}

/// Where the opened file really is, with every link followed. Linux tells it of the file itself. Elsewhere it is asked of
/// the path, which another program can change in between.
fn place(file: &File, path: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        _ = path;
        std::fs::read_link(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(file))).ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        _ = file;
        path.canonicalize().ok()
    }
}

/// Whether this is an SVG, whatever its name says: its first element is the picture.
pub(super) fn svg(text: &[u8]) -> bool {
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

    #[cfg(unix)]
    #[test]
    fn a_pipe_that_nobody_writes_to_holds_nothing_up() {
        let home = crate::kept::tests::nowhere();
        std::fs::create_dir_all(&home).unwrap();
        let made = std::process::Command::new("mkfifo").arg(home.join("icon.svg")).status().unwrap();
        assert!(made.success());
        std::fs::write(home.join("favicon.svg"), "<svg/>").unwrap();
        let (done, waits) = channel();
        let folder = home.clone();
        std::thread::spawn(move || done.send(icon_in(&folder)));
        let found = waits.recv_timeout(std::time::Duration::from_secs(10)).expect("it doesn't wait for the pipe");
        assert_eq!(found.as_deref(), Some(&b"<svg/>"[..]));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_link_that_is_put_in_place_of_a_file_shows_nothing_from_elsewhere() {
        use std::os::unix::fs::symlink;
        let folder = crate::kept::tests::nowhere();
        let (home, other) = (folder.join("home"), folder.join("other"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("secret.svg"), "<svg id='secret'/>").unwrap();
        std::fs::write(other.join("fine.svg"), "<svg/>").unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let (file, next) = (home.join("icon.svg"), home.join("next"));
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    symlink(other.join("secret.svg"), &next).unwrap();
                    std::fs::rename(&next, &file).unwrap();
                    std::fs::copy(other.join("fine.svg"), &next).unwrap();
                    std::fs::rename(&next, &file).unwrap();
                }
            });
            let found: Vec<_> = (0..5_000).filter_map(|_| icon_in(&home)).collect();
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(!found.is_empty() && found.iter().all(|found| found == b"<svg/>"));
        });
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
