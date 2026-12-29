//! Where a mark was: on which file and line, or on what else. A place is either right or not named, so everything that
//! makes it uncertain has a [`Why`], and the user and the agent read it.

use types::Time;

use crate::pointed::{Mark, Pointed, Shape, Surface};
use crate::shown::{Record, Row, View, What};

/// The start of a recording is known to about this many milliseconds. What was on screen has to stay the same for this
/// long after a mark.
const UNSURE: Time = 300;
/// The same before a mark. It is longer, because the record says where things go, and they take a moment to glide there, such
/// as when the chat and the display change places (`look::motion`).
const GLIDES: Time = 1000;
/// How far the size of a recording may be from that of the window: it can be rounded.
const ROUNDED: f64 = 1.0;
/// The part of a mark that has to be on one thing.
const ON_ONE: f32 = 0.8;

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Lines {
        path: String,
        first: u32,
        last: u32,
        /// The first of them.
        words: String,
        /// Which text of the file this was.
        version: u64,
    },
    File {
        path: String,
    },
    /// Where in the picture, in percent from its left and top edge.
    Picture {
        path: String,
        at: [u32; 2],
    },
    /// It may have gone on to another one. `None`: one with the user's own sign-ins, which is never named.
    Page {
        address: Option<String>,
    },
    OwnPage {
        path: String,
    },
    Terminal {
        name: String,
    },
    Folder,
    Changes,
    Chat,
}

/// A [`Place`], and the folder that its path is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub directory: String,
    pub place: Place,
}

/// Why a mark has no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    // For all marks of a recording
    WholeScreen,
    PartOfScreen,
    Phone,
    /// The recording is of a window, and doesn't say which.
    Unnamed,
    OtherProgram,
    /// More than one window of this app was open, or that isn't known.
    Several,
    NoStart,
    // For one mark
    /// Its size isn't that of the window.
    Size,
    /// What was on screen isn't known for that time.
    Unknown,
    /// It changed during the mark.
    Moved,
    /// There is nothing of the display there.
    Beside,
    /// More than one thing is there.
    Between,
    /// It is in the folder of another conversation.
    Elsewhere,
}

impl Why {
    pub fn words(self) -> &'static str {
        match self {
            Why::WholeScreen => {
                "This is a picture of the whole screen, and nobody knows where on it this app's window was."
            }
            Why::PartOfScreen => {
                "This is a picture of a part of the screen, and nobody knows where this app's window was."
            }
            Why::Phone => "This is a picture of a phone.",
            Why::Unnamed => {
                "Hex recorded a window and doesn't say which one, or where in it the marks are. They can also be in the \
                 wrong place in the picture."
            }
            Why::OtherProgram => "This is the window of another program.",
            Why::Several => "More than one window of this app may have been open.",
            Why::NoStart => "The recording doesn't say when it began.",
            Why::Size => "the recording has another size than the window had",
            Why::Unknown => "what was on the display then isn't known",
            Why::Moved => "the display changed or scrolled at that moment",
            Why::Beside => "it isn't on the display, or something covered it",
            Why::Between => "it goes over more than one thing",
            Why::Elsewhere => "it is in the project of another conversation",
        }
    }
}

/// Where `mark` was. `now` is when the recording was read.
pub fn place(pointed: &Pointed, mark: &Mark, record: &Record, now: Time) -> Result<Placed, Why> {
    let size = match pointed.surface {
        Surface::Window { size } => size,
        Surface::Elsewhere(why) => return Err(why),
    };
    let start = pointed.start.ok_or(Why::NoStart)?;
    // The times come from another program and can be anything.
    let from = start.saturating_add(mark.from).saturating_sub(GLIDES);
    let until = start.saturating_add(mark.until).saturating_add(UNSURE);
    // The record says what is on screen now, and nothing of what comes. A clock that was set back makes such a recording.
    if until > now {
        return Err(Why::Unknown);
    }
    let mut all = record.between(from, until).ok_or(Why::Unknown)?;
    let shown = all.next().ok_or(Why::Unknown)?;
    let same = |other: &crate::shown::Shown| {
        (other.window, &other.directory, &other.views) == (shown.window, &shown.directory, &shown.views)
    };
    // The window as a whole, not only what is under the mark: a side that closes makes room for the other.
    if !all.all(same) {
        return Err(Why::Moved);
    }
    let close = |one: f64, other: f32| (one - f64::from(other * shown.larger)).abs() <= ROUNDED;
    if !close(size[0], shown.window[0]) || !close(size[1], shown.window[1]) {
        return Err(Why::Size);
    }
    let [width, height] = shown.window;
    let [left, top, right, bottom] = mark.area;
    let area = [left * width, top * height, right * width, bottom * height];
    let view = under(&shown.views, area)?;
    let tip = mark.tip.map(|[x, y]| [x * width, y * height]);
    let middle = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
    let [x, y] = tip.unwrap_or(middle);
    if !inside(view.rect, [x, y]) {
        return Err(Why::Between);
    }
    let place = match &view.what {
        What::Lines { path, version, rows, words } => {
            let (first, last) = lines(rows, mark.shape, area, y).ok_or(Why::Beside)?;
            let from = rows.first().map_or(first, |row| row.line);
            let words = words.lines().nth(first.saturating_sub(from) as usize).unwrap_or_default().trim().to_owned();
            Place::Lines { path: path.clone(), first, last, words, version: *version }
        }
        What::File { path } => Place::File { path: path.clone() },
        What::Picture { path } => {
            let [left, top, width, height] = view.rect;
            let percent = |part: f32, whole: f32| (part / whole * 100.0).round().clamp(0.0, 100.0) as u32;
            Place::Picture { path: path.clone(), at: [percent(x - left, width), percent(y - top, height)] }
        }
        What::Page { address } => Place::Page { address: address.clone() },
        What::OwnPage { path } => Place::OwnPage { path: path.clone() },
        What::Terminal { name } => Place::Terminal { name: name.clone() },
        What::Folder => Place::Folder,
        What::Changes => Place::Changes,
        What::Chat => Place::Chat,
    };
    Ok(Placed { directory: shown.directory.clone(), place })
}

impl Placed {
    /// The same for a conversation that works in the folder `directory`. The agent of another one has other files, pages
    /// and terminals.
    pub fn seen_from(&self, directory: &str) -> Result<&Place, Why> {
        if self.directory == directory { Ok(&self.place) } else { Err(Why::Elsewhere) }
    }

    /// Whether the file was seen with another text since.
    pub fn changed(&self, record: &Record) -> bool {
        let Place::Lines { path, version, .. } = &self.place else { return false };
        record.latest(&self.directory, path).is_some_and(|now| now != *version)
    }
}

fn inside([left, top, width, height]: [f32; 4], [x, y]: [f32; 2]) -> bool {
    x >= left && x < left + width && y >= top && y < top + height
}

/// The one view that `area` is on.
fn under(views: &[View], area: [f32; 4]) -> Result<&View, Why> {
    // A straight line has no width or no height.
    let [left, top, right, bottom] = [area[0], area[1], area[2].max(area[0] + 1.0), area[3].max(area[1] + 1.0)];
    let whole = (right - left) * (bottom - top);
    let part = |view: &View| {
        let [x, y, width, height] = view.rect;
        let across = right.min(x + width) - left.max(x);
        let down = bottom.min(y + height) - top.max(y);
        across.max(0.0) * down.max(0.0) / whole
    };
    let mut on = views.iter().map(|view| (view, part(view))).filter(|(_, part)| *part > 0.0);
    match (on.next(), on.next()) {
        (Some((view, part)), None) if part >= ON_ONE => Ok(view),
        (None, _) => Err(Why::Beside),
        _ => Err(Why::Between),
    }
}

/// The first and the last line that a mark of this shape means. `y` is its tip or its middle.
fn lines(rows: &[Row], shape: Shape, area: [f32; 4], y: f32) -> Option<(u32, u32)> {
    let at = |y: f32| rows.iter().find(|row| y >= row.top && y < row.bottom);
    if shape == Shape::Line {
        // It stands below the words it is for.
        let row =
            at(y).or_else(|| rows.last().filter(|row| y - row.bottom < row.bottom - row.top && y >= row.bottom))?;
        let height = row.bottom - row.top;
        let row = at(y - height * 0.4)?;
        return Some((row.line, row.line));
    }
    let within = rows.iter().filter(|row| {
        let middle = (row.top + row.bottom) / 2.0;
        matches!(shape, Shape::Circle | Shape::Drawn) && middle >= area[1] && middle <= area[3]
    });
    let lines = within.map(|row| row.line).fold(None, |lines: Option<(u32, u32)>, line| {
        Some(lines.map_or((line, line), |(first, last)| (first.min(line), last.max(line))))
    });
    lines.or_else(|| at(y).map(|row| (row.line, row.line)))
}
