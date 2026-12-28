//! What somebody said and marked on a picture, whoever recorded it. Hex does today (`hex.rs`), and nothing outside that
//! file knows of it.

use std::sync::Arc;

use rune::Pixels;
use types::Time;

use crate::place::Why;

/// A recording in which somebody spoke and drew.
#[derive(Clone, Debug)]
pub struct Pointed {
    /// Its name, which no other has.
    pub id: String,
    /// What was said. Empty when nothing was, and `silent` can say why.
    pub said: String,
    pub silent: Option<String>,
    /// When it began. `None`: that isn't known.
    pub start: Option<Time>,
    /// How long it is, in milliseconds.
    pub length: Time,
    pub surface: Surface,
    pub marks: Vec<Mark>,
    pub pictures: Vec<Picture>,
    /// What isn't here of it, each in a sentence.
    pub missing: Vec<String>,
    /// The program that recorded it has sent it to an agent already.
    pub sent: bool,
}

/// What the picture shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    /// The content of this window, in this size in points. Marks are measured in it.
    Window { size: [f64; 2] },
    /// Something else, so that no mark has a place.
    Elsewhere(Why),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub shape: Shape,
    /// In milliseconds from the start.
    pub from: Time,
    pub until: Time,
    /// Left, top, right and bottom, as shares of the picture.
    pub area: [f32; 4],
    /// Where an arrow points.
    pub tip: Option<[f32; 2]>,
    /// The picture that shows it, by its place in [`Pointed::pictures`].
    pub picture: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Circle,
    /// Below something, or through it.
    Line,
    Arrow,
    Point,
    /// Anything else that was drawn.
    Drawn,
    /// A moment, without anything drawn.
    Moment,
}

impl Shape {
    pub fn words(self) -> &'static str {
        match self {
            Shape::Circle => "Circled",
            Shape::Line => "Underlined",
            Shape::Arrow => "Arrow",
            Shape::Point => "Tapped",
            Shape::Drawn => "Marked",
            Shape::Moment => "This moment",
        }
    }
}

/// A picture as it goes out: made again from its pixels, so nothing hides in the file.
#[derive(Clone, Debug)]
pub struct Picture {
    pub name: String,
    pub png: Arc<[u8]>,
    /// What the card shows, maybe smaller.
    pub pixels: Pixels,
    /// Of the one that goes out.
    pub size: [u32; 2],
}
