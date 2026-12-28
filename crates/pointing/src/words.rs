//! What goes into the text box: what was said, and a line for each mark. The user reads and changes it before anything is
//! sent, so nothing goes to an agent that isn't in it or in the pictures.

use crate::place::{Place, Placed, Why};
use crate::plain;
use crate::pointed::{Pointed, Shape, Surface};
use crate::shown::Record;

/// Signs of a line of code that are quoted, and of a path.
const MOST_QUOTED: usize = 120;
const MOST_PATH: usize = 400;

/// A time in a recording, such as `1:05`.
pub fn clock(ms: types::Time) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// `words` as code in Markdown, whatever is in them.
fn code(words: &str, most: usize) -> String {
    let (words, cut) = plain(words, most);
    let longest = words.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let (fence, apart) = ("`".repeat(longest + 1), if longest > 0 { " " } else { "" });
    format!("{fence}{apart}{words}{}{apart}{fence}", if cut { "…" } else { "" })
}

impl Place {
    /// `changed`: the file has another text now.
    fn words(&self, changed: bool) -> String {
        match self {
            Place::Lines { path, first, last, words, .. } => {
                let lines = if first == last { format!("line {first}") } else { format!("lines {first} to {last}") };
                let begins = match (words.is_empty(), first == last) {
                    (true, _) => String::new(),
                    (_, true) => format!(": {}", code(words, MOST_QUOTED)),
                    (_, false) => format!(", which begin with {}", code(words, MOST_QUOTED)),
                };
                let changed = if changed { " (the file has changed since, so look for these words)" } else { "" };
                format!("{}, {lines}{begins}{changed}", code(path, MOST_PATH))
            }
            Place::File { path } => format!("{}, shown without line numbers", code(path, MOST_PATH)),
            Place::Picture { path, at: [x, y] } => {
                format!("the picture {}, {x}% from the left and {y}% from the top", code(path, MOST_PATH))
            }
            Place::Page { address: Some(address) } => {
                format!("the web page that was opened as {}", code(&bare(address), MOST_PATH))
            }
            Place::OwnPage { path } => format!("the web page that was opened as {}", code(path, MOST_PATH)),
            Place::Page { address: None } => "a page of the user's own".to_owned(),
            Place::Terminal { name } => format!("the terminal {}", code(name, MOST_QUOTED)),
            Place::Folder => "the list of files".to_owned(),
            Place::Changes => "the changes in the code".to_owned(),
            Place::Chat => "the chat of a thread".to_owned(),
        }
    }
}

/// An address without what can hold a secret: a sign-in, and what stands behind the path.
fn bare(address: &str) -> String {
    let end = address.find(['?', '#']).unwrap_or(address.len());
    let (scheme, rest) = address[..end].split_once("://").unwrap_or(("", &address[..end]));
    let host = rest.split('/').next().unwrap_or(rest);
    let without = host.rfind('@').map_or(rest, |at| &rest[at + 1..]);
    if scheme.is_empty() { without.to_owned() } else { format!("{scheme}://{without}") }
}

/// What the places are told with: the folder of the conversation they are for, and what the display showed since.
pub struct From<'a> {
    pub directory: &'a str,
    pub record: &'a Record,
}

/// A line for each mark, in their order.
pub fn marks(pointed: &Pointed, places: &[Result<Placed, Why>], from: &From) -> Vec<String> {
    let line = |(mark, place): (&crate::Mark, &Result<Placed, Why>)| {
        let picture = mark.picture.filter(|_| pointed.pictures.len() > 1);
        let picture = picture.map(|at| format!(", picture {}", at + 1)).unwrap_or_default();
        let words = |placed: &Placed| Ok(placed.seen_from(from.directory)?.words(placed.changed(from.record)));
        let place = match (place.as_ref().map_err(|why| *why).and_then(words), mark.shape, pointed.surface) {
            // The reason is the same for all of them, and stands below.
            (_, Shape::Moment, _) | (Err(_), _, Surface::Elsewhere(_)) => String::new(),
            (Err(Why::NoStart), ..) => String::new(),
            (Ok(place), ..) => format!(": {place}"),
            (Err(why), ..) => format!(": place not known, because {}", why.words()),
        };
        format!("{} at {}{picture}{place}", mark.shape.words(), clock(mark.from))
    };
    pointed.marks.iter().zip(places).map(line).collect()
}

/// Why no mark has a place, when that is so for all of them.
pub fn nowhere(pointed: &Pointed) -> Option<&'static str> {
    if pointed.marks.iter().all(|mark| mark.shape == Shape::Moment) {
        return None;
    }
    match (pointed.surface, pointed.start) {
        (Surface::Elsewhere(why), _) => Some(why.words()),
        (Surface::Window { .. }, None) => Some(Why::NoStart.words()),
        _ => None,
    }
}

/// The whole message.
pub fn message(pointed: &Pointed, places: &[Result<Placed, Why>], from: &From) -> String {
    let mut parts = Vec::new();
    if !pointed.said.is_empty() {
        // What begins with a slash would be a command.
        let quote = if pointed.said.starts_with('/') { "> " } else { "" };
        parts.push(format!("{quote}{}", pointed.said));
    }
    let marks = marks(pointed, places, from);
    if !marks.is_empty() {
        let pictures = match pointed.pictures.len() {
            0 => "I drew on the screen while I spoke. There is no picture of it:",
            1 => "I drew on the screen while I spoke. The attached picture shows it:",
            _ => "I drew on the screen while I spoke. The attached pictures show it:",
        };
        let lines = marks.iter().enumerate().map(|(at, line)| format!("{}. {line}", at + 1));
        parts.push(format!("{pictures}\n{}", lines.collect::<Vec<_>>().join("\n")));
    } else if !pointed.pictures.is_empty() {
        parts.push("The attached picture shows my screen while I spoke.".to_owned());
    }
    parts.extend(nowhere(pointed).map(|why| format!("The places of the marks aren't known. {why}")));
    parts.extend((!pointed.missing.is_empty()).then(|| pointed.missing.join(" ")));
    parts.join("\n\n")
}
