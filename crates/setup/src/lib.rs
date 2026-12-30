//! The page "Set up": what the app needs from this computer, whether it is there, and a button for what is missing.
//! `README.md` says how it fits together.

use std::collections::{HashMap, HashSet};

use look::Look;
use look::motion::press_counts;
use rune::{TextEdit, Tx};
use rune_core::time::Instant;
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
        given: HashMap<String, Typed>,
        /// [`Row::shows`], as the user saw it: nothing else is done.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shown: Option<String>,
    },
    /// Where the team's server is. It comes first, and the rows about the team ask that server.
    Server { url: String, password: Typed },
}

/// What stood in a field. It may be secret, so nothing prints it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Typed(pub String);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed(hidden)")
    }
}

/// A page of the web that a button opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub label: String,
    pub address: String,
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
    /// The step waits until the user was on this page.
    Link {
        id: String,
        link: Link,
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
    /// What the user does first, one after the other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// The page of the window where the user does it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goes: Option<Goes>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goes {
    pub label: String,
    pub page: Page,
}

/// Another page of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    /// The accounts at services with models.
    Accounts,
    /// What agents have to work with.
    Tools,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// The team can't start without it.
    Start,
    /// No agent answers without it.
    Needed,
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
    /// What stands in it already. `None` in a covered one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// It is drawn covered, and forgotten once it was sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

impl Field {
    fn value(&self) -> &str {
        self.value.as_deref().unwrap_or_default()
    }

    fn edit(&self) -> TextEdit {
        if self.secret { TextEdit::new("").secure() } else { TextEdit::new(self.value()) }
    }
}

#[derive(Default)]
pub struct State {
    /// `None` until the program has looked for the first time.
    rows: Option<Vec<Row>>,
    /// The row whose step goes on. There is one at a time: two would both ask for the password.
    does: Option<String>,
    wrote: HashMap<String, Vec<String>>,
    /// Where the user has to go for the step that goes on.
    links: HashMap<String, Link>,
    problems: HashMap<String, String>,
    /// What is written in the fields, by the row and the field.
    edits: HashMap<(String, String), TextEdit>,
    /// The rows that are there already and are changed all the same.
    changes: HashSet<String>,
    /// The rows whose output shows.
    unfolded: HashSet<String>,
    /// The row whose command was copied last.
    copied: Option<String>,
    /// When the button of a row began to do something else than before.
    changed: HashMap<String, Instant>,
    /// Why nothing can be said about this computer.
    broken: Option<String>,
}

/// Closes the innermost thing that is open on the page. Returns whether there was one.
pub fn closes<H: SetupHost>(s: &mut H) -> bool {
    let State { changes, unfolded, .. } = s.setup_mut();
    let was = !changes.is_empty() || !unfolded.is_empty();
    if changes.is_empty() {
        unfolded.clear();
    }
    changes.clear();
    // Nor does what was typed for that stay somewhere out of sight.
    if was {
        s.setup_mut().leave();
    }
    was
}

impl State {
    /// Forgets whatever secret was typed and not sent. Returns whether there was any.
    fn forget(&mut self) -> bool {
        let mut any = false;
        for edit in self.edits.values_mut().filter(|edit| edit.is_secure() && !edit.text.is_empty()) {
            *edit = TextEdit::new("").secure();
            any = true;
        }
        any
    }

    /// The page is left. A field that had the keyboard doesn't take it by itself when the page is opened again: a token that
    /// is typed then could stand there for everybody to read.
    pub fn leave(&mut self) -> bool {
        self.edits.values_mut().for_each(|edit| edit.focused = false);
        self.forget()
    }

    /// The same for fields that went with their row's state, and may come back while something else is typed.
    fn unfocus_hidden(&mut self) {
        let shows = |id: &String| {
            let row = self.rows.iter().flatten().find(|row| row.id == *id);
            row.is_some_and(|row| row.state != Is::There || self.changes.contains(id))
        };
        self.edits.iter_mut().filter(|((row, _), _)| !shows(row)).for_each(|(_, edit)| edit.focused = false);
    }

    pub fn is_busy(&self) -> bool {
        self.does.is_some()
    }

    /// Whether the row `id` is there. Not while that isn't known.
    pub fn is_there(&self, id: &str) -> bool {
        self.rows.iter().flatten().any(|row| row.id == id && row.state == Is::There)
    }

    /// Whether everything is there that the team needs to start.
    pub fn is_ready(&self) -> bool {
        let lacks = |row: &Row| row.group == Group::Start && row.state == Is::Missing;
        !self.is_busy() && self.rows.as_ref().is_some_and(|rows| !rows.iter().any(lacks))
    }
}

/// What stands on the page, for a search from elsewhere. Until this computer was looked at it is what the app always needs.
pub fn words<H: SetupHost>(s: &H) -> String {
    let rows = s.setup().rows.iter().flatten().map(|row| format!("{} {}", row.title, row.why));
    format!("programs git name email address github sound notifications {}", rows.collect::<Vec<_>>().join(" "))
}

/// A window with the page in it: the main one, or a small one before there is a team.
pub trait SetupHost: Sized + 'static {
    fn look(&self) -> &Look;
    /// What is known of the pages that were drawn, for [`look::page()`].
    fn pages(&self) -> &look::Pages;
    fn setup(&self) -> &State;
    fn setup_mut(&mut self) -> &mut State;
    /// Hands it to the program, and starts that when it doesn't run. What goes wrong comes as [`breaks`].
    fn ask_setup(&mut self, ask: Ask);
    /// Whether the button that starts the team stands under the rows.
    fn starts(&self) -> bool {
        false
    }
    fn start(&mut self, _: &mut Tx) {}
    /// Whether the team runs: only then there is a terminal that a command can run in, and there are other pages.
    fn has_team(&self) -> bool {
        false
    }
    fn run(&mut self, _command: &str, _: &mut Tx) {}
    fn open_page(&mut self, _: Page, _: &mut Tx) {}
    fn say(&mut self, why: String);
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
                let does = |row: &Row| (row.state, row.button.clone(), row.shows.clone());
                if before.iter().any(|one| one.id == row.id && does(one) != does(row)) {
                    state.changed.insert(row.id.clone(), Instant::now());
                }
                // It may have come in another way, and then what went wrong before is over.
                if row.state == Is::There {
                    state.problems.remove(&row.id);
                    state.wrote.remove(&row.id);
                    state.unfolded.remove(&row.id);
                }
                for field in &row.fields {
                    let was = before.iter().find(|one| one.id == row.id);
                    let was = was.and_then(|row| row.fields.iter().find(|one| one.id == field.id));
                    let edit = state.edits.entry((row.id.clone(), field.id.clone()));
                    let edit = edit.or_insert_with(|| field.edit());
                    // What the user is typing stays.
                    if edit.text == was.map_or("", Field::value) && edit.text != field.value() {
                        let focused = edit.focused;
                        *edit = field.edit();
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
        Tell::Link { id, link } => _ = state.links.insert(id, link),
        Tell::Ended { id, problem } => {
            state.links.remove(&id);
            if problem.is_none() {
                state.changes.remove(&id);
            }
            state.problems.extend(problem.map(|problem| (id, problem)));
            state.does = None;
        }
    }
    state.unfocus_hidden();
}

/// The program has ended or can't be started, and `why`.
pub fn breaks<H: SetupHost>(s: &mut H, why: String) {
    let state = s.setup_mut();
    state.does = None;
    state.links.clear();
    state.broken = Some(why);
}

/// Opens the fields of a row that is there already, with the keyboard in the first.
fn change<H: SetupHost>(s: &mut H, id: &str) {
    let state = s.setup_mut();
    state.changes.insert(id.to_owned());
    let first = state.rows.iter().flatten().find(|row| row.id == id).and_then(|row| row.fields.first());
    let Some(first) = first.map(|field| field.id.clone()) else { return };
    for ((row, field), edit) in &mut state.edits {
        edit.focused = row == id && *field == first;
    }
}

/// Does what the button of the row `id` says, with what stands in its fields. Whoever presses it right after it got other words
/// read the ones from before.
fn act<H: SetupHost>(s: &mut H, id: &str) {
    let state = s.setup_mut();
    if let Some(since) = state.changed.get_mut(id) {
        let (now, stood) = (Instant::now(), since.elapsed());
        if !press_counts(since, now, stood) {
            return;
        }
    }
    let row = state.rows.iter().flatten().find(|row| row.id == id);
    let Some(row) = row.filter(|_| state.does.is_none()) else { return };
    let edits = &mut state.edits;
    let typed = |field: &Field| {
        let edit = edits.get_mut(&(id.to_owned(), field.id.clone()));
        let text = edit.map_or_else(String::new, |edit| {
            let text = edit.text.clone();
            if field.secret {
                *edit = field.edit();
            }
            text
        });
        (field.id.clone(), Typed(text))
    };
    let (given, shown) = (row.fields.iter().map(typed).collect(), row.shows.clone());
    state.problems.remove(id);
    state.wrote.remove(id);
    state.does = Some(id.to_owned());
    s.ask_setup(Ask::Do { id: id.to_owned(), given, shown });
}
