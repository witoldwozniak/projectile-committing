//! What [Hex](https://anoma.ly/hex/) writes down of a capture that its Annotate made (its `docs/hex-annotation.md`). The
//! file comes from another program and can say anything, so every number is checked, every list has an end, and words lose
//! what nobody can see. `README.md` says what is missing in it to know the place of a mark on Linux.

use serde::Deserialize;
use types::Time;

use crate::place::Why;
use crate::plain;
use crate::pointed::{Mark, Shape, Surface};

/// The most of what a capture has that is taken from it.
pub const MOST_MARKS: usize = 40;
/// Signs of what was said. Ten minutes of speech have about 9,000.
const MOST_SAID: usize = 12_000;
/// No capture is longer than a day.
const MOST_LENGTH: u64 = 24 * 60 * 60 * 1000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Package {
    format_version: u64,
    annotation: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Annotation {
    created_at_ms: u64,
    duration_ms: u64,
    target: Target,
    #[serde(default)]
    transcript: Transcript,
    #[serde(default)]
    marks: Vec<Drawn>,
    #[serde(default)]
    keyframes: Vec<Keyframe>,
    #[serde(default)]
    contact_sheet: String,
    #[serde(default)]
    destination: Option<serde_json::Value>,
    #[serde(default)]
    no_screen: Option<String>,
}

#[derive(Deserialize)]
struct Target {
    mode: String,
    #[serde(default)]
    app: Option<String>,
    frame: Frame,
}

#[derive(Deserialize)]
struct Frame {
    width: f64,
    height: f64,
    #[serde(default)]
    scale: f64,
}

#[derive(Default, Deserialize)]
struct Transcript {
    #[serde(default)]
    text: String,
    #[serde(default)]
    missing: Option<Missing>,
}

#[derive(Deserialize)]
struct Missing {
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Drawn {
    #[serde(default)]
    id: String,
    t0: u64,
    t1: u64,
    box_norm: [f32; 4],
    shape: String,
    #[serde(default)]
    to: Option<[f32; 2]>,
    #[serde(default)]
    frame: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keyframe {
    file: String,
    #[serde(default)]
    t: u64,
    #[serde(default)]
    mark_id: Option<String>,
}

/// What a capture says of itself, before its pictures are read.
#[derive(Debug)]
pub struct Said {
    pub words: String,
    pub silent: Option<String>,
    pub start: Option<Time>,
    pub length: Time,
    pub surface: Surface,
    /// `picture` counts in [`Self::files`].
    pub marks: Vec<Mark>,
    /// The pictures to show, by their paths in the package, which nobody has checked yet.
    pub files: Vec<String>,
    pub missing: Vec<String>,
    pub sent: bool,
}

/// Reads `annotation.json` of the package with the name `package`. `app` is what this app calls itself, and `most` is how
/// many pictures are wanted.
pub fn read(package: &str, manifest: &[u8], app: &str, most: usize) -> Result<Said, String> {
    let odd = |e: serde_json::Error| {
        // Its message can hold words of the file.
        format!("its description can't be read (line {}, column {})", e.line(), e.column())
    };
    let Package { format_version, annotation } = serde_json::from_slice(manifest).map_err(odd)?;
    if format_version != 1 {
        return Err(format!("it has the format {format_version}, and this app knows only format 1"));
    }
    let read: Annotation = serde_json::from_value(annotation)
        .map_err(|_| "its description isn't what this app knows of Hex's captures".to_owned())?;
    let length = read.duration_ms.min(MOST_LENGTH) as Time;

    let mut missing = Vec::new();
    let (words, cut) = plain(&read.transcript.text, MOST_SAID);
    if cut {
        missing.push("What was said is longer than fits here, so its end is missing.".to_owned());
    }
    let silent = read.transcript.missing.map(|missing| plain(&missing.reason, 200).0).filter(|why| !why.is_empty());

    if read.marks.len() > MOST_MARKS {
        missing.push(format!("Only the first {MOST_MARKS} of {} marks are here.", read.marks.len()));
    }
    let drawn: Vec<Drawn> = read.marks.into_iter().take(MOST_MARKS).collect();
    let wanted: Vec<Option<String>> = drawn.iter().map(|mark| picture_of(mark, &read.keyframes)).collect();
    let mut files: Vec<String> = Vec::new();
    for file in wanted.iter().flatten() {
        if !files.contains(file) {
            files.push(file.clone());
        }
    }
    if files.is_empty() {
        // Nothing was drawn. All pictures in one sheet say what was on screen.
        let sheet = Some(read.contact_sheet).filter(|sheet| !sheet.is_empty());
        files.extend(sheet.or_else(|| read.keyframes.first().map(|first| first.file.clone())));
    }
    if files.len() > most {
        missing.push(format!("Only the first {most} of {} pictures with marks are here.", files.len()));
        files.truncate(most);
    }
    if let Some(why) = read.no_screen {
        let (why, _) = plain(&why, 200);
        missing.push(format!("Hex recorded no picture of the screen: {why}"));
    }
    let marks: Vec<Mark> = drawn
        .iter()
        .zip(&wanted)
        .filter_map(|(mark, file)| {
            let picture = file.as_ref().and_then(|file| files.iter().position(|one| one == file));
            to_mark(mark, picture, length)
        })
        .collect();
    if marks.len() < drawn.len() {
        missing.push(match drawn.len() - marks.len() {
            1 => "One mark can't be understood.".to_owned(),
            odd => format!("{odd} marks can't be understood."),
        });
    }
    Ok(Said {
        words,
        silent,
        start: start(package, length, read.created_at_ms),
        length,
        surface: surface(&read.target, app),
        marks,
        files,
        missing,
        sent: read.destination.is_some_and(|destination| !destination.is_null()),
    })
}

/// The picture that shows `mark`.
fn picture_of(mark: &Drawn, keyframes: &[Keyframe]) -> Option<String> {
    let named = || keyframes.iter().find(|frame| !mark.id.is_empty() && frame.mark_id.as_ref() == Some(&mark.id));
    // The first one after it has it, unless the ink was wiped off.
    let after = || keyframes.iter().filter(|frame| frame.t >= mark.t1).min_by_key(|frame| frame.t);
    mark.frame.clone().or_else(|| named().or_else(after).map(|frame| frame.file.clone()))
}

fn to_mark(mark: &Drawn, picture: Option<usize>, length: Time) -> Option<Mark> {
    let share = |at: f32| (-0.001..=1.001).contains(&at).then(|| at.clamp(0.0, 1.0));
    let [left, top, right, bottom] = mark.box_norm;
    let area = [share(left)?, share(top)?, share(right)?, share(bottom)?];
    let (from, until) = (Time::try_from(mark.t0).ok()?, Time::try_from(mark.t1).ok()?);
    // A mark can end a moment after the last picture.
    if area[0] > area[2] || area[1] > area[3] || from > until || until > length + 5000 {
        return None;
    }
    let shape = match mark.shape.as_str() {
        "circle" => Shape::Circle,
        "underline" => Shape::Line,
        "arrow" => Shape::Arrow,
        "tap" | "pin" => Shape::Point,
        "flag" => Shape::Moment,
        _ => Shape::Drawn,
    };
    let tip = match (shape, mark.to) {
        (Shape::Arrow, Some([x, y])) => Some([share(x)?, share(y)?]),
        // Without its tip nobody knows where it points.
        (Shape::Arrow, None) => return None,
        _ => None,
    };
    Some(Mark { shape, from, until, area, tip, picture })
}

/// When the capture began. Only the name of its folder says that: `<milliseconds>-<random>.hexannotation`. `createdAtMs`
/// is when Hex had finished it, so it can only tell that a name is wrong.
fn start(package: &str, length: Time, finished: u64) -> Option<Time> {
    let (digits, _) = package.split_once('-')?;
    let start: Time = digits.parse().ok().filter(|_| digits.bytes().all(|byte| byte.is_ascii_digit()))?;
    let finished = Time::try_from(finished).ok()?;
    // Hex may take minutes to write down what was said.
    let after = finished.checked_sub(start)?.checked_sub(length)?;
    (-1000..=60 * 60 * 1000).contains(&after).then_some(start)
}

/// Whether the capture is of a window of this app, as far as Hex says.
fn surface(target: &Target, app: &str) -> Surface {
    match target.mode.as_str() {
        "window" => {}
        "display" => return Surface::Elsewhere(Why::WholeScreen),
        "device" => return Surface::Elsewhere(Why::Phone),
        _ => return Surface::Elsewhere(Why::PartOfScreen),
    }
    // Not the title: a web page about this app has its name in it too.
    let Some(name) = target.app.as_deref().filter(|name| !name.trim().is_empty()) else {
        return Surface::Elsewhere(Why::Unnamed);
    };
    let letters = |name: &str| {
        name.trim_end_matches(".exe").chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
    };
    if letters(name) != letters(app) {
        return Surface::Elsewhere(Why::OtherProgram);
    }
    let Frame { width, height, scale } = target.frame;
    // On Windows the size is in pixels.
    let scale = if cfg!(target_os = "windows") && scale > 0.0 { scale } else { 1.0 };
    Surface::Window { size: [width / scale, height / scale] }
}
