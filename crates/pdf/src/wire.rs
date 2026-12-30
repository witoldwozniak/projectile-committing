//! What the window and the process with the engine say to each other, over the pipes of that process.
//!
//! Each message is JSON, and some bring bytes: the document, or the colors of a tile. A frame is the length of the JSON,
//! the length of the bytes (both four bytes, the smallest first), and then the two.

use std::collections::BTreeSet;
use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The first that the process writes. What a library prints before it is skipped.
pub const HELLO: &[u8] = b"\0the engine is here\0";
/// Nothing that the engine says is longer than this, in JSON and in bytes. The text of a whole book fits, and so does the
/// largest tile.
const LONGEST: (usize, usize) = (32 << 20, 4 << 20);
/// So many matches of a page, and so many places of the selection on it, are told where they are. A page of ordinary text
/// has fewer. The window makes an element of each, and a file can have any number.
pub const MARKS: usize = 1_000;
/// So many links of a page are told.
pub const LINKS: usize = 2_000;
/// The side of a tile, in pixels.
pub const TILE: u32 = 512;

/// A picture of a part of a page. `scale` is in steps of 1/256 pixels for a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tile {
    pub page: usize,
    pub scale: u32,
    /// Its column and row, or the whole page.
    pub part: Option<(u32, u32)>,
}

impl Tile {
    pub fn quantize(scale: f32) -> u32 {
        (scale * 256.0).round().max(1.0) as u32
    }

    pub fn scale(&self) -> f32 {
        self.scale as f32 / 256.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Pick {
    /// Starts a selection. The number of clicks says whether by letters, words or lines.
    Start {
        page: usize,
        at: [f32; 2],
        clicks: u32,
    },
    Extend {
        page: usize,
        at: [f32; 2],
    },
    All,
    Nothing,
    /// It stays, and other pages are on screen.
    Same,
}

/// What the window asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// The first one. It brings the document. The pages in `without` aren't touched. `careful`: one job at a time.
    Open {
        without: BTreeSet<usize>,
        careful: bool,
    },
    /// All tiles that are needed now, the most urgent first. Those from before that aren't here aren't needed any more.
    Tiles(Vec<Tile>),
    /// The links of these pages, in place of those asked for before.
    Pages(Vec<usize>),
    /// Changes the selection, and says where it is on the pages from the first to the one before the last of `seen`.
    Select {
        pick: Pick,
        seen: (usize, usize),
    },
    /// Reads all that is selected, in place of the copy before.
    Copy {
        id: u64,
    },
    StopCopying,
    /// Searches from the page `from` on, in place of the search before.
    Find {
        id: u64,
        words: String,
        from: usize,
    },
    /// Where the matches of this page are, at most [`MARKS`] of them, and among them the one at `around`.
    Places {
        id: u64,
        page: usize,
        around: usize,
    },
    StopFinding,
}

/// Something that takes time, and more than it gets when a file is made for that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Job {
    Open,
    Tile(Tile),
    Page(usize),
    Select(usize),
    Copy(usize),
    Find(usize),
}

impl Job {
    /// The page it is about.
    pub fn page(self) -> Option<usize> {
        match self {
            Job::Open => None,
            Job::Tile(tile) => Some(tile.page),
            Job::Page(page) | Job::Select(page) | Job::Copy(page) | Job::Find(page) => Some(page),
        }
    }
}

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum To {
    Page {
        page: usize,
        top: Option<f32>,
    },
    Before,
    Next,
    First,
    Last,
    Back,
    Forward,
    /// As the document gives it. It can be anything.
    Address(String),
    /// It wants something that isn't done here.
    Other(Wants),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wants {
    File,
    Command,
    Play,
    Layer,
    Script,
    Form,
    Program,
    Model,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// Left, top, right and bottom on the page.
    pub place: [f32; 4],
    pub to: To,
    /// The text under it.
    pub words: String,
}

/// Why a file isn't shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    NoPdf,
    Cut,
    Locked,
    /// It is locked in a way that can't be undone, or its key is damaged.
    Key,
    TooWide,
    /// The process can't be shut in on this system, so it read nothing.
    Unprotected,
}

/// Why something of a page isn't there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Missing {
    /// It is too large to be unpacked.
    Large,
    /// The file is damaged.
    Damaged,
}

/// What the engine says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Say {
    /// The width and height of each page. `cut`: the end of the file is missing.
    Opened {
        sizes: Vec<[f32; 2]>,
        cut: bool,
    },
    Refused(Why),
    /// From here on the time of this job runs.
    Begins(Job),
    Ends(Job),
    /// The engine made an error in this job.
    Failed(Job),
    /// The bytes are its colors, four for each pixel, unless all have the `color`. `cut`: drawing it took too much.
    Tile {
        tile: Tile,
        size: (u32, u32),
        color: Option<[u8; 4]>,
        cut: bool,
    },
    /// `picture`: the page is a picture without text.
    Page {
        page: usize,
        links: Vec<Link>,
        picture: bool,
        missing: Option<Missing>,
    },
    /// Whether something is selected, and where it is on the pages that were asked for.
    Selected {
        any: bool,
        places: Vec<(usize, Vec<[f32; 4]>)>,
    },
    /// A copy takes a while: so many of its pages are read.
    Copying {
        id: u64,
        done: usize,
        of: usize,
    },
    /// The bytes are the next piece of what is copied. `without`: so many pages couldn't be read.
    Copied {
        id: u64,
        last: bool,
        without: usize,
    },
    /// It is more than [`crate::limits::COPY`], so nothing of it comes.
    TooMuch {
        id: u64,
    },
    /// How many matches the page has.
    Found {
        id: u64,
        page: usize,
        count: usize,
    },
    /// Where the matches from `first` on are.
    Places {
        id: u64,
        page: usize,
        first: usize,
        places: Vec<Vec<[f32; 4]>>,
    },
    /// All pages were searched, but for so many.
    Searched {
        id: u64,
        without: usize,
    },
}

pub fn write(to: &mut impl Write, message: &impl Serialize, bytes: &[u8]) -> io::Result<()> {
    let json = serde_json::to_vec(message)?;
    let length = |part: &[u8]| u32::try_from(part.len()).map(u32::to_le_bytes).map_err(io::Error::other);
    to.write_all(&length(&json)?)?;
    to.write_all(&length(bytes)?)?;
    to.write_all(&json)?;
    to.write_all(bytes)?;
    to.flush()
}

/// The next message, or `None` when the other side has ended. `longest` is the most that the two parts may have.
pub fn read<T: DeserializeOwned>(
    from: &mut impl Read,
    longest: Option<(usize, usize)>,
) -> io::Result<Option<(T, Vec<u8>)>> {
    let mut lengths = [0; 8];
    match from.read_exact(&mut lengths) {
        Err(end) if end.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        other => other?,
    }
    let [a, b, c, d, e, f, g, h] = lengths;
    let (json, bytes) = (u32::from_le_bytes([a, b, c, d]) as usize, u32::from_le_bytes([e, f, g, h]) as usize);
    if longest.is_some_and(|longest| json > longest.0 || bytes > longest.1) {
        return Err(io::Error::other(format!("a message of {json} and {bytes} bytes")));
    }
    let mut part = |length: usize| {
        let mut part = vec![0; length];
        from.read_exact(&mut part).map(|()| part)
    };
    let (json, bytes) = (part(json)?, part(bytes)?);
    Ok(Some((serde_json::from_slice(&json)?, bytes)))
}

/// [`read`] for what the engine says, and about how much memory that takes.
pub fn hear(from: &mut impl Read) -> io::Result<Option<(Say, Vec<u8>, usize)>> {
    let mut counted = Counted { from, bytes: 0 };
    let Some((say, bytes)) = read(&mut counted, Some(LONGEST))? else { return Ok(None) };
    // Lists of lists take several times as much as their JSON.
    let length = bytes.len() + (counted.bytes - bytes.len()) * 8;
    Ok(Some((say, bytes, length)))
}

struct Counted<'a, R> {
    from: &'a mut R,
    bytes: usize,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let count = self.from.read(into)?;
        self.bytes += count;
        Ok(count)
    }
}
