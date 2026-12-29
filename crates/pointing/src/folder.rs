//! Hex's folder of captures. A thread of its own looks into it each second while the window is open, because nothing tells
//! us of a new one, and reads the pictures, so the window never waits for the disk.
//!
//! The files belong to another program. A capture can hold anything that was on the screen, so nothing here writes, logs
//! or keeps a file of it.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use rune::{
    ImageCache, ImageLimits, Pixels, RasterFormat, Waker, downsample_rgba, encode_png_rgba8, probe_raster_with_format,
};
use types::Time;

use crate::hex;
use crate::place::Why;
use crate::pointed::{Picture, Pointed, Surface};
use crate::windows::Windows;

/// The name that Hex gives its packages at the end.
const ENDING: &str = ".hexannotation";
/// How often the folder is looked at.
const LOOKS: Duration = Duration::from_secs(1);
/// The most pictures of one capture, and the most bytes that all of them may have in a message.
const MOST_PICTURES: usize = 4;
const MOST_BYTES: usize = 15 << 20;
/// The most bytes of a file that is read at all.
const MOST_MANIFEST: u64 = 16 << 20;
const MOST_PICTURE: u64 = 30 << 20;
/// A picture of a screen has at most this many pixels on a side, and in all: one of 3840 by 2160 has 8.3 million.
const MOST_SIDE: u32 = 8192;
const MOST_PIXELS: u64 = 10_000_000;
/// The longer side of the picture that the card shows. The one that goes out stays as it is.
const SHOWN: u32 = 1280;
/// How long a finished capture is looked at again: Hex adds the words later when its model wasn't ready.
const MAY_CHANGE: Duration = Duration::from_secs(10 * 60);
/// How often one is read at most.
const READS: u8 = 4;

/// What the window wants of the thread, which ends when this is gone.
#[derive(Default)]
pub struct Wanted {
    /// As many captures wait as may. Then only more words for those that were read already are of use.
    pub full: AtomicBool,
}

/// What the thread tells the window.
#[derive(Debug)]
pub enum Told {
    Pointed(Box<Pointed>),
    /// A capture can't be used, or the folder can't be read, and why.
    Problem(String),
}

/// Where Hex keeps its files, unless `HEX_APPLICATION_SUPPORT_DIR` says otherwise.
fn support() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if let Some(named) = set("HEX_APPLICATION_SUPPORT_DIR") {
        return Some(named);
    }
    let data = if cfg!(target_os = "macos") {
        set("HOME")?.join("Library/Application Support")
    } else if cfg!(target_os = "windows") {
        set("LOCALAPPDATA")?
    } else {
        // A path that isn't whole doesn't count there.
        let named = set("XDG_DATA_HOME").filter(|path| path.is_absolute());
        named.or_else(|| Some(set("HOME")?.join(".local/share")))?
    };
    Some(data.join("hex"))
}

/// The folder with the captures. Hex's settings can name another one. When they can't be read, Hex uses the usual one too.
fn captures(support: &Path) -> PathBuf {
    let settings = regular(&support.join("settings.json"), MOST_MANIFEST).ok();
    let settings = settings.and_then(|settings| serde_json::from_slice::<serde_json::Value>(&settings).ok());
    let named = settings.as_ref().and_then(|settings| settings["capture"]["folder"].as_str());
    named.map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| support.join("annotations"))
}

/// Starts to look for new captures, until nobody holds `wanted` any more.
pub fn watch(app: &'static str, tell: SyncSender<Told>, wanted: Weak<Wanted>, wake: Waker) {
    match support() {
        Some(support) => watch_in(app, support, crate::windows::file(), tell, wanted, wake),
        None => {
            let why = "Captures from Hex can't be found, because HOME isn't set.".to_owned();
            // The window holds the other end.
            tell.send(Told::Problem(why)).expect("it is held");
            wake();
        }
    }
}

/// The same with Hex's files in `support`, and the lock of the windows in `lock`.
pub fn watch_in(
    app: &'static str,
    support: PathBuf,
    lock: PathBuf,
    tell: SyncSender<Told>,
    wanted: Weak<Wanted>,
    wake: Waker,
) {
    let work = move || {
        let mut folder = Folder::new(app);
        let mut windows = Windows::at(&lock);
        let mut waits = None;
        while let Some(full) = wanted.upgrade().map(|wanted| wanted.full.load(Ordering::Relaxed)) {
            windows.look();
            if waits.is_none() {
                waits = folder.look(&captures(&support), &windows, full);
            }
            if let Some(told) = waits.take() {
                match tell.try_send(told) {
                    Ok(()) => wake(),
                    // The window hasn't taken the last one, such as while it is minimized.
                    Err(TrySendError::Full(told)) => waits = Some(told),
                    // It closed.
                    Err(TrySendError::Disconnected(_)) => return,
                }
            }
            std::thread::sleep(LOOKS);
        }
    };
    std::thread::Builder::new().name("captures".into()).spawn(work).expect("the system has a thread left");
}

/// A package as it was when it was last looked at.
enum Known {
    /// Hex is still writing it.
    Going,
    /// It was there before this window, or is too old to change.
    Done,
    /// When its description was written, and how often it was read.
    Read(SystemTime, u8),
}

pub struct Folder {
    app: &'static str,
    known: HashMap<String, Known>,
    /// The folder that was looked at last.
    at: Option<PathBuf>,
    /// The folder can't be read, and that was said.
    said: bool,
}

impl Folder {
    pub fn new(app: &'static str) -> Folder {
        Folder { app, known: HashMap::new(), at: None, said: false }
    }

    /// What is new in the folder `at`, one at a time. While it is `full`, only what Hex added to one that was read. The first time, only what isn't finished yet can become new.
    pub fn look(&mut self, at: &Path, windows: &Windows, full: bool) -> Option<Told> {
        let first = self.at.as_deref() != Some(at);
        if first {
            (self.at, self.said) = (Some(at.to_owned()), false);
            self.known.clear();
        }
        let names = match names(at) {
            Ok(names) => names,
            Err(problem) => {
                let told = Told::Problem(format!("Hex's folder with captures can't be read: {problem}"));
                return (!std::mem::replace(&mut self.said, true)).then_some(told);
            }
        };
        self.said = false;
        let there: HashSet<&String> = names.iter().collect();
        self.known.retain(|known, _| there.contains(known));
        let mut told = None;
        for name in names {
            if matches!(self.known.get(&name), Some(Known::Done)) {
                continue;
            }
            let package = at.join(&name);
            // Hex writes the description last, in one step.
            let written = fs::symlink_metadata(package.join("annotation.json"));
            let written = written.ok().filter(fs::Metadata::is_file).and_then(|file| file.modified().ok());
            let known = match (written, self.known.get(&name)) {
                (None, Some(Known::Read(..))) => continue,
                (None, _) => Known::Going,
                (Some(_), None) if first => Known::Done,
                (Some(now), Some(Known::Read(before, _))) if now == *before => {
                    if before.elapsed().is_ok_and(|since| since < MAY_CHANGE) {
                        continue;
                    }
                    Known::Done
                }
                (Some(_), Some(Known::Read(_, READS..))) => Known::Done,
                // The others have their turn when the window has this one: pictures need much memory.
                (Some(_), known) if told.is_some() || (full && !matches!(known, Some(Known::Read(..)))) => continue,
                (Some(now), known) => {
                    let reads = if let Some(Known::Read(_, reads)) = known { reads + 1 } else { 1 };
                    told = Some(match read(&package, &name, self.app, windows) {
                        Ok(pointed) => Told::Pointed(Box::new(pointed)),
                        Err(why) => Told::Problem(format!("A capture from Hex can't be used: {why}.")),
                    });
                    Known::Read(now, reads)
                }
            };
            self.known.insert(name, known);
        }
        told
    }
}

/// The names of the packages in `at`, the oldest first. None when Hex never made one.
fn names(at: &Path) -> Result<Vec<String>, String> {
    let entries = match fs::read_dir(at) {
        Ok(entries) => entries,
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(problem) => return Err(problem.to_string()),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|problem| problem.to_string())?;
        // A link isn't a folder here.
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Ok(name) = entry.file_name().into_string()
            && name.ends_with(ENDING)
        {
            names.push(name);
        }
    }
    names.sort_unstable();
    Ok(names)
}

/// Reads a finished package.
pub fn read(package: &Path, name: &str, app: &str, windows: &Windows) -> Result<Pointed, String> {
    let manifest = regular(&package.join("annotation.json"), MOST_MANIFEST)
        .map_err(|problem| format!("its description can't be read: {problem}"))?;
    let mut said = hex::read(name, &manifest, app, MOST_PICTURES)?;
    let mut pictures = Vec::new();
    let mut bytes = 0;
    // Where each file went.
    let mut places = Vec::new();
    for file in &said.files {
        let read = picture(package, file, pictures.len() + 1);
        places.push(match read {
            Ok(picture) if bytes + picture.png.len() <= MOST_BYTES => {
                bytes += picture.png.len();
                pictures.push(picture);
                Some(pictures.len() - 1)
            }
            Ok(_) => {
                said.missing
                    .push("A picture is missing, because together they are too large for a message.".to_owned());
                None
            }
            Err(why) => {
                said.missing.push(format!("A picture is missing: {why}."));
                None
            }
        });
    }
    said.missing.dedup();
    for mark in &mut said.marks {
        mark.picture = mark.picture.and_then(|at| places[at]);
    }
    let surface = match (said.surface, said.start) {
        (Surface::Window { .. }, Some(start)) if !windows.alone_since(start) => Surface::Elsewhere(Why::Several),
        (surface, _) => surface,
    };
    if pictures.is_empty() && said.words.is_empty() {
        let why =
            said.missing.first().map_or("nothing was said and there is no picture", |why| why.trim_end_matches('.'));
        return Err(why.to_owned());
    }
    Ok(Pointed {
        id: name.to_owned(),
        said: said.words,
        silent: said.silent,
        start: said.start,
        length: said.length,
        surface,
        marks: said.marks,
        pictures,
        missing: said.missing,
        sent: said.sent,
    })
}

/// The picture `file` of a package, made new from its pixels.
fn picture(package: &Path, file: &str, number: usize) -> Result<Picture, String> {
    let bytes = regular(&within(package, file)?, MOST_PICTURE)?;
    let limits = ImageLimits::new()
        .with_max_side(MOST_SIDE)
        .with_max_pixels(MOST_PIXELS)
        .with_first_frame_only(true)
        .with_mips(false);
    let broken = || "it is broken or too large".to_owned();
    // Only what Hex writes: an SVG, for one, could lead to other files.
    let (_, format) = probe_raster_with_format(&bytes, limits).map_err(|_| broken())?;
    if !matches!(format, RasterFormat::Png | RasterFormat::Webp) {
        return Err("it is of a kind that Hex doesn't write".to_owned());
    }
    let image = ImageCache::new(Arc::new(|| {})).load_with_limits(bytes, limits);
    image.wait().map_err(|_| broken())?;
    let (width, height, rgba) = image.to_rgba().ok_or_else(broken)?;
    // Two copies of it are enough.
    drop(image);
    let png = encode_png_rgba8(width, height, &rgba).map_err(|_| broken())?;
    let by = f64::from(SHOWN) / f64::from(width.max(height));
    let pixels = if by < 1.0 {
        let side = |side: u32| ((f64::from(side) * by).round() as u32).max(1);
        let small = downsample_rgba(width, height, &rgba, side(width), side(height)).map_err(|_| broken())?;
        Pixels::from_rgba(side(width), side(height), small)
    } else {
        Pixels::from_rgba(width, height, rgba)
    };
    Ok(Picture { name: format!("capture-{number}.png"), png: png.into(), pixels, size: [width, height] })
}

/// The file `name` of a package, unless it leads elsewhere.
fn within(package: &Path, name: &str) -> Result<PathBuf, String> {
    let elsewhere = || "its path leads out of the capture".to_owned();
    let name = Path::new(name);
    if name.as_os_str().is_empty() || !name.components().all(|part| matches!(part, Component::Normal(_))) {
        return Err(elsewhere());
    }
    let root = package.canonicalize().map_err(|_| "it isn't there".to_owned())?;
    let file = package.join(name).canonicalize().map_err(|_| "it isn't there".to_owned())?;
    if file.starts_with(root) { Ok(file) } else { Err(elsewhere()) }
}

/// The content of an ordinary file with at most `most` bytes. Anything else, such as a pipe, could keep the thread waiting.
fn regular(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let problem = |problem: std::io::Error| match problem.kind() {
        std::io::ErrorKind::NotFound => "it isn't there".to_owned(),
        // Without the path, which has the name of the user in it.
        kind => kind.to_string(),
    };
    if !fs::symlink_metadata(path).map_err(problem)?.is_file() {
        return Err("it isn't an ordinary file".to_owned());
    }
    let mut bytes = Vec::new();
    // It may grow meanwhile.
    File::open(path).map_err(problem)?.take(most + 1).read_to_end(&mut bytes).map_err(problem)?;
    if bytes.len() as u64 > most { Err("it is too large".to_owned()) } else { Ok(bytes) }
}

/// Now, in milliseconds since 1970.
pub fn now() -> Time {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.expect("the clock is after 1970").as_millis() as Time
}
