//! Data: a CSV, JSON or SQLite file as a table and as charts. The page of this editor (`web/data/`) draws them, and a
//! [`Reader`] beside it gives the page the rows it shows. A file is never read as a whole to look at it: the reader keeps
//! where every 256th row starts and reads from there, and a chart is counted up while the file passes by.
//!
//! A change to a CSV or JSON file is written by the reader, in one step and only when the file is still the one the user
//! saw ([`crate::replace`]). README.md says why it doesn't go through [`types::Command::Write`]. A database can only be looked at: it comes from an agent, so it is never opened for
//! writing. The user comments on it instead.

mod chart;
mod history;
mod records;
mod sqlite;
mod text;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use history::History;
use sqlite::Database;
use text::Text;

use crate::replace::{self, read_whole, real, replace};
use crate::{Answers, Asset, Editor};

const PAGE: &[Asset] = include!("../web/data/dist/assets.rs");

pub struct Data;

impl Editor for Data {
    fn name(&self) -> &'static str {
        "table of data"
    }
    fn kind(&self) -> look::Kind {
        look::Kind::Data
    }
    fn endings(&self) -> &'static [&'static str] {
        &[".csv", ".tsv", ".jsonl", ".ndjson", ".sqlite", ".sqlite3", ".db"]
    }
    /// Most people open JSON to read or change its text.
    fn also(&self) -> &'static [&'static str] {
        &[".json"]
    }
    fn blank(&self) -> String {
        "Name,Value\nFirst,1\n".to_owned()
    }
    fn about(&self) -> &'static str {
        "CSV with the names of the columns in the first row, a JSON list of objects, JSON with one object on each line, or a \
         SQLite database. The user sees a table and can draw charts by any column. Write numbers without separators for \
         thousands, and dates like 2026-12-28. The user can change CSV and JSON up to 8 MB, and only look at a database."
    }
    fn check(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn merge(&self, base: &str, mine: &str, theirs: &str) -> Result<String, String> {
        crate::merge::lines(base, mine, theirs)
    }
    fn page(&self) -> Option<&'static [Asset]> {
        Some(PAGE)
    }
    fn answers(&self, path: &Path) -> Option<Box<dyn Answers>> {
        Some(Box::new(Table { path: real(path), reader: None }))
    }
}

/// A file with its reader, once it could be opened.
struct Table {
    path: PathBuf,
    reader: Option<Reader>,
}

impl Answers for Table {
    /// What is in a new file depends on what it is called.
    fn create(&mut self) -> Result<(), String> {
        if self.path.exists() {
            return Ok(());
        }
        let blank = match ending(&self.path).as_str() {
            "csv" => Data.blank(),
            "tsv" => Data.blank().replace(',', "\t"),
            "json" => "[\n  {\"name\": \"First\", \"value\": 1}\n]\n".to_owned(),
            "jsonl" | "ndjson" => "{\"name\": \"First\", \"value\": 1}\n".to_owned(),
            _ => return Err("A new database is made by the agent.".to_owned()),
        };
        replace(&self.path, None, |beside| std::fs::write(beside, blank).map_err(|error| error.to_string())).map(drop)
    }

    fn answer(&mut self, ask: Value) -> Result<Value, String> {
        let ask = serde_json::from_value(ask).map_err(|odd| odd.to_string())?;
        let Table { path, reader } = self;
        let mut answer = || match &mut *reader {
            Some(reader) => reader.answer(&ask),
            none => none.insert(Reader::open(path)?).answer(&ask),
        };
        match ask {
            // What is changed is what the user saw, or nothing.
            Ask::Change { .. } | Ask::Travel { .. } => answer(),
            _ => read_whole(path, answer),
        }
    }
}
/// A larger CSV or JSON file can be looked at and not changed, because a change replaces all of its text.
const WRITABLE: u64 = 8 << 20;
/// The most rows of one answer.
const MOST_ROWS: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cell {
    Null,
    Text(String),
    /// As it is written, so nothing is lost by rounding.
    Number(String),
    /// A list, an object, `true` or `false`.
    Json(String),
    /// Something that can only be looked at: bytes, a broken row, or the beginning of a very long text.
    Odd(String),
}

impl Cell {
    /// What stands in a CSV file.
    fn said(text: String) -> Cell {
        if number(&text).is_some() { Cell::Number(text) } else { Cell::Text(text) }
    }

    fn json(raw: &str) -> Cell {
        match raw.as_bytes().first() {
            _ if raw.len() > 10_000 => Cell::Odd(raw.chars().take(500).collect()),
            Some(b'n') => Cell::Null,
            Some(b'"') => serde_json::from_str(raw).map_or_else(|_| Cell::Odd(raw.to_owned()), Cell::Text),
            Some(b'-' | b'0'..=b'9') => Cell::Number(raw.to_owned()),
            _ => Cell::Json(raw.to_owned()),
        }
    }

    fn words(&self) -> &str {
        match self {
            Cell::Null => "",
            Cell::Text(words) | Cell::Number(words) | Cell::Json(words) | Cell::Odd(words) => words,
        }
    }

    fn number(&self) -> Option<f64> {
        number(self.words())
    }
}

/// `inf`, `nan` and an empty text aren't numbers here.
fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    text.bytes().any(|byte| byte.is_ascii_digit()).then(|| text.parse().ok()).flatten().filter(|n: &f64| n.is_finite())
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Column {
    pub name: String,
    /// The type that a database gives it.
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// `row` is `None` for the names on top. `was` is what the person saw there.
    Set {
        row: Option<u64>,
        column: usize,
        was: Cell,
        to: String,
    },
    /// Fills the cells from `row` and `column` on. Rows that aren't there yet are added.
    Paste {
        row: u64,
        column: usize,
        rows: Vec<Vec<String>>,
    },
    AddRow,
    RemoveRow {
        row: u64,
    },
    AddColumn {
        name: String,
    },
}

/// What the page can ask for. `table` is empty for a file that is only one.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Which tables there are, and the columns of one.
    Open {
        table: Option<String>,
    },
    Rows {
        table: String,
        first: u64,
        count: usize,
    },
    Chart {
        table: String,
        chart: chart::Chart,
    },
    /// `stamp` is the one that came with the rows.
    Change {
        change: Change,
        stamp: String,
    },
    /// Takes the user's last change back, or does it again.
    Travel {
        back: bool,
    },
}

enum Kind {
    Text(Text),
    Database(Database),
}

/// A data file that is open. It notices by itself when the file has changed.
pub struct Reader {
    path: PathBuf,
    stamp: String,
    kind: Kind,
    history: History,
}

impl Reader {
    pub fn open(path: &Path) -> Result<Reader, String> {
        let stamp = stamp(path)?;
        Ok(Reader { path: path.to_owned(), stamp, kind: kind(path)?, history: History::default() })
    }

    /// Answers the page. It can take a while for a large file, so it is not for the thread that draws.
    pub fn answer(&mut self, ask: &Ask) -> Result<Value, String> {
        let now = stamp(&self.path)?;
        if now != self.stamp {
            self.kind = kind(&self.path)?;
            self.stamp = now;
            // The steps follow what others change. One that has become too large can't be changed here, and isn't read whole.
            let size = std::fs::metadata(&self.path).map_err(|error| error.to_string())?.len();
            if self.history.steps() != (0, 0) && size <= WRITABLE {
                self.history.look(&whole(&self.path)?.1);
            }
        }
        let path = &self.path;
        match (ask, &self.kind) {
            (Ask::Open { .. }, Kind::Text(text)) => Ok(json!({
                "tables": [""], "table": "", "columns": text.columns(), "count": text.count(), "stamp": self.stamp,
                "changes": std::fs::metadata(path).map_err(|error| error.to_string())?.len() <= WRITABLE,
            })),
            (Ask::Open { table }, Kind::Database(database)) => {
                let names: Vec<_> = database.tables.iter().map(|(name, _)| name).collect();
                let named = table.as_ref().and_then(|table| database.tables.iter().find(|(name, _)| name == table));
                let Some((table, _)) = named.or(database.tables.first()) else {
                    return Ok(
                        json!({ "tables": [], "table": "", "columns": [], "count": 0, "stamp": self.stamp, "changes": false }),
                    );
                };
                let shown = database.shown(path, table)?;
                Ok(
                    json!({ "tables": names, "table": table, "columns": shown.columns, "count": shown.count, "stamp": self.stamp, "changes": false }),
                )
            }
            (Ask::Rows { first, count, .. }, Kind::Text(text)) => {
                Ok(json!({ "rows": text.rows(path, *first, (*count).min(MOST_ROWS))?, "stamp": self.stamp }))
            }
            (Ask::Rows { table, first, count }, Kind::Database(database)) => {
                let columns = database.shown(path, table)?.columns;
                let rows = database.rows(path, table, &columns, *first, (*count).min(MOST_ROWS))?;
                Ok(json!({ "rows": rows, "stamp": self.stamp }))
            }
            (Ask::Chart { chart, .. }, Kind::Text(text)) => {
                let names: Vec<_> = text.columns().into_iter().map(|column| column.name).collect();
                let wanted = chart.columns();
                let places =
                    wanted.iter().map(|name| names.iter().position(|one| one == name)).collect::<Option<Vec<_>>>();
                let places = places.ok_or("A column of this chart isn't there any more.")?;
                chart.draw(&mut |take| {
                    text.each(path, &mut |cells| take(places.iter().map(|at| cells[*at].clone()).collect()))
                })
            }
            (Ask::Chart { table, chart }, Kind::Database(database)) => {
                let known = database.shown(path, table)?.columns;
                let wanted = chart.columns();
                if !wanted.iter().all(|name| known.iter().any(|column| column.name == *name)) {
                    return Err("A column of this chart isn't there any more.".into());
                }
                chart.draw(&mut |take| database.each(path, table, &wanted, take))
            }
            (Ask::Change { stamp, .. }, Kind::Text(_)) if *stamp != self.stamp => {
                Err("The file was changed by somebody else meanwhile. Look at it as it is now, and try again.".into())
            }
            (Ask::Change { change, .. }, Kind::Text(text)) => {
                let new = text.changed(path, change)?;
                let (seen, old) = whole(path)?;
                let stamp = self.write(&seen, &new)?;
                self.history.changed(&old, &new);
                Ok(self.went(stamp))
            }
            (Ask::Travel { back }, Kind::Text(_)) => {
                let (seen, old) = whole(path)?;
                let new = self.history.travel(&old, *back)?;
                let stamp = self.write(&seen, &new)?;
                self.history.went(*back, &new);
                Ok(self.went(stamp))
            }
            (Ask::Change { .. } | Ask::Travel { .. }, Kind::Database(_)) => {
                Err("A database can only be looked at here. Ask the agent to change it.".into())
            }
        }
    }
}

impl Reader {
    /// Replaces the text of the file, unless somebody else has changed it since `seen`.
    fn write(&self, seen: &str, new: &str) -> Result<String, String> {
        if *self.stamp != stamp(&self.path)? {
            return Err("The file was changed by somebody else meanwhile.".into());
        }
        replace(&self.path, Some(seen), |beside| std::fs::write(beside, new).map_err(|error| error.to_string()))
    }

    /// The answer after a change.
    fn went(&self, stamp: String) -> Value {
        let (undo, redo) = self.history.steps();
        json!({ "stamp": with_log(stamp, &self.path), "undo": undo, "redo": redo })
    }
}

/// The text of the file, and the stamp from before it was read.
fn whole(path: &Path) -> Result<(String, String), String> {
    let seen = replace::stamp(path)?;
    if std::fs::metadata(path).map_err(|error| error.to_string())?.len() > WRITABLE {
        return Err(format!("This file is larger than {} MB now, so it can't be changed here.", WRITABLE >> 20));
    }
    Ok((seen, std::fs::read_to_string(path).map_err(|error| error.to_string())?))
}

fn ending(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn kind(path: &Path) -> Result<Kind, String> {
    if matches!(ending(path).as_str(), "sqlite" | "sqlite3" | "db") {
        Database::open(path).map(Kind::Database)
    } else {
        Text::open(path).map(Kind::Text)
    }
}

/// Differs whenever the file does.
fn stamp(path: &Path) -> Result<String, String> {
    Ok(with_log(replace::stamp(path)?, path))
}

/// A database that is being written keeps what is new in a file beside it.
fn with_log(own: String, path: &Path) -> String {
    let mut beside = path.as_os_str().to_owned();
    beside.push("-wal");
    format!("{own}+{}", replace::stamp(Path::new(&beside)).unwrap_or_default())
}

#[cfg(test)]
mod tests;
