//! Data: a CSV, JSON or SQLite file as a table and as charts. The page of this editor (`web/data/`) draws them, and a
//! [`Reader`] beside it gives the page the rows it shows. A file is never read as a whole to look at it: the reader keeps
//! where every 256th row starts and reads from there, and a chart is counted up while the file passes by.
//!
//! A change to a CSV or JSON file comes back as the new text, which goes the way of every other change
//! ([`types::Command::Write`]). A database can only be looked at: it comes from an agent, so it is never opened for
//! writing. The user comments on it instead.

mod chart;
mod records;
mod sqlite;
mod text;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use sqlite::Database;
use text::Text;

/// The names of the files that this editor opens.
pub const ENDINGS: &[&str] = &["csv", "tsv", "json", "jsonl", "ndjson", "sqlite", "sqlite3", "db"];
/// What a new one holds.
pub const NEW: &str = "Name,Value\nFirst,1\n";
/// A larger CSV or JSON file can be looked at and not changed, because a change replaces all of its text.
const WRITABLE: u64 = 8 << 20;
/// The most rows of one answer.
const PAGE: usize = 500;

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
}

impl Reader {
    pub fn open(path: &Path) -> Result<Reader, String> {
        let stamp = stamp(path)?;
        Ok(Reader { path: path.to_owned(), stamp, kind: kind(path)? })
    }

    /// Answers the page. It can take a while for a large file, so it is not for the thread that draws.
    pub fn answer(&mut self, ask: &Ask) -> Result<Value, String> {
        let now = stamp(&self.path)?;
        if now != self.stamp {
            self.kind = kind(&self.path)?;
            self.stamp = now;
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
                Ok(json!({ "rows": text.rows(path, *first, (*count).min(PAGE))?, "stamp": self.stamp }))
            }
            (Ask::Rows { table, first, count }, Kind::Database(database)) => {
                let columns = database.shown(path, table)?.columns;
                let rows = database.rows(path, table, &columns, *first, (*count).min(PAGE))?;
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
            (Ask::Change { change, .. }, Kind::Text(text)) => Ok(json!({ "text": text.changed(path, change)? })),
            (Ask::Change { .. }, Kind::Database(_)) => {
                Err("A database can only be looked at here. Ask the agent to change it.".into())
            }
        }
    }
}

fn kind(path: &Path) -> Result<Kind, String> {
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if matches!(ending.as_str(), "sqlite" | "sqlite3" | "db") {
        Database::open(path).map(Kind::Database)
    } else {
        Text::open(path).map(Kind::Text)
    }
}

/// Differs whenever the file does. A database that is being written keeps what is new in a file beside it.
fn stamp(path: &Path) -> Result<String, String> {
    let one = |path: &Path| {
        let about = std::fs::metadata(path).ok()?;
        let at = about.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
        Some(format!("{at}-{}", about.len()))
    };
    let own = one(path).ok_or_else(|| format!("{} can't be read.", path.display()))?;
    let mut beside = path.as_os_str().to_owned();
    beside.push("-wal");
    Ok([own, one(Path::new(&beside)).unwrap_or_default()].join("-"))
}

#[cfg(test)]
mod tests;
