//! The page "Set up": what the app needs from this computer, whether it is there, and a button for what is missing.
//! `README.md` says how it fits together.

use std::collections::{HashMap, HashSet};

use look::Look;
use rune::{TextEdit, Tx};
use serde::{Deserialize, Serialize};

mod scenes;
#[cfg(test)]
mod tests;
mod view;

pub use scenes::scenes;
pub use view::view;

/// How many lines of what a step writes are kept.
const LINES: usize = 500;

/// What the window asks the program for (`team/setup/run.ts`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// How everything is now.
    Check,
    /// What the button of the row `id` says.
    Do {
        id: String,
        given: HashMap<String, String>,
        /// [`Row::shows`], as the user saw it: nothing else is done.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shown: Option<String>,
    },
}

/// What the program says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tell", rename_all = "snake_case")]
pub enum Tell {
    Rows {
        rows: Vec<Row>,
    },
    /// A line that the step wrote.
    Wrote {
        id: String,
        line: String,
    },
    /// The step is over. `problem`: why it didn't work.
    Ended {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub group: Group,
    pub title: String,
    /// Why it is needed.
    pub why: String,
    pub state: Is,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub says: Option<String>,
    /// The words of the button that does it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<String>,
    /// What the button will do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows: Option<String>,
    /// A command for a terminal, because no button can do it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// The team can't start without it.
    Start,
    Extra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Is {
    There,
    Missing,
    /// It can't be checked now, which keeps nobody from starting.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Default)]
pub struct State {
    /// `None` until the program has looked for the first time.
    rows: Option<Vec<Row>>,
    /// The row whose step goes on. There is one at a time: two would both ask for the password.
    does: Option<String>,
    wrote: HashMap<String, Vec<String>>,
    problems: HashMap<String, String>,
    /// What is written in the fields, by the row and the field.
    edits: HashMap<(String, String), TextEdit>,
    /// The rows that are there already and are changed all the same.
    changes: HashSet<String>,
    /// The rows whose output shows.
    unfolded: HashSet<String>,
    /// The row whose command was copied last.
    copied: Option<String>,
    /// Why nothing can be said about this computer.
    broken: Option<String>,
}

impl State {
    pub fn is_busy(&self) -> bool {
        self.does.is_some()
    }

    /// Whether everything is there that the team needs to start.
    pub fn is_ready(&self) -> bool {
        let lacks = |row: &Row| row.group == Group::Start && row.state == Is::Missing;
        !self.is_busy() && self.rows.as_ref().is_some_and(|rows| !rows.iter().any(lacks))
    }
}

/// A window with the page in it: the main one, or a small one before there is a team.
pub trait SetupHost: Sized + 'static {
    fn look(&self) -> &Look;
    fn setup(&self) -> &State;
    fn setup_mut(&mut self) -> &mut State;
    /// Hands it to the program, and starts that when it doesn't run. What goes wrong comes as [`breaks`].
    fn ask_setup(&mut self, ask: Ask);
    /// Whether the button that starts the team stands under the rows.
    fn starts(&self) -> bool {
        false
    }
    fn start(&mut self, _: &mut Tx) {}
}

/// Looks again, such as when the page opens or the user comes back from a terminal. A step looks by itself when it is over.
pub fn check<H: SetupHost>(s: &mut H) {
    if !s.setup().is_busy() {
        s.ask_setup(Ask::Check);
    }
}

pub fn hear<H: SetupHost>(s: &mut H, tell: Tell) {
    let state = s.setup_mut();
    state.broken = None;
    match tell {
        Tell::Rows { rows } => {
            let before = state.rows.take().unwrap_or_default();
            for row in &rows {
                // It may have come in another way, and then what went wrong before is over.
                if row.state == Is::There {
                    state.problems.remove(&row.id);
                    state.wrote.remove(&row.id);
                    state.unfolded.remove(&row.id);
                }
                for field in &row.fields {
                    let was = before.iter().find(|one| one.id == row.id);
                    let was = was.and_then(|row| row.fields.iter().find(|one| one.id == field.id));
                    let edit = state.edits.entry((row.id.clone(), field.id.clone())).or_default();
                    // What the user is typing stays.
                    if edit.text == was.map_or("", |field| &field.value) && edit.text != field.value {
                        let focused = edit.focused;
                        *edit = TextEdit::new(&field.value);
                        edit.focused = focused;
                    }
                }
            }
            state.rows = Some(rows);
        }
        Tell::Wrote { id, line } => {
            let lines = state.wrote.entry(id).or_default();
            lines.push(line);
            let more = lines.len().saturating_sub(LINES);
            lines.drain(..more);
        }
        Tell::Ended { id, problem } => {
            if problem.is_none() {
                state.changes.remove(&id);
            }
            state.problems.extend(problem.map(|problem| (id, problem)));
            state.does = None;
        }
    }
}

/// The program has ended or can't be started, and `why`.
pub fn breaks<H: SetupHost>(s: &mut H, why: String) {
    let state = s.setup_mut();
    state.does = None;
    state.broken = Some(why);
}

/// Does what the button of the row `id` says, with what stands in its fields.
fn act<H: SetupHost>(s: &mut H, id: &str) {
    let state = s.setup_mut();
    let row = state.rows.iter().flatten().find(|row| row.id == id);
    let Some(row) = row.filter(|_| state.does.is_none()) else { return };
    let typed = |field: &Field| {
        let edit = state.edits.get(&(id.to_owned(), field.id.clone()));
        (field.id.clone(), edit.map_or_else(String::new, |edit| edit.text.clone()))
    };
    let (given, shown) = (row.fields.iter().map(typed).collect(), row.shows.clone());
    state.problems.remove(id);
    state.wrote.remove(id);
    state.does = Some(id.to_owned());
    s.ask_setup(Ask::Do { id: id.to_owned(), given, shown });
}
