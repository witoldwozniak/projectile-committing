//! The tables of a SQLite database, to look at. The file comes from an agent, so it is opened for reading only, what it
//! defines can't reach out of it, and no query runs for longer than [`LONGEST_QUERY`].

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OpenFlags};

use super::{Cell, Column};

/// More of one cell than this isn't read.
const LONGEST: usize = 10_000;
const LONGEST_QUERY: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub struct Database {
    /// Tables and views, and whether the rows of each have a `rowid` to be sorted by.
    pub tables: Vec<(String, bool)>,
}

pub struct Shown {
    pub columns: Vec<Column>,
    pub count: u64,
}

impl Database {
    pub fn open(path: &Path) -> Result<Database, String> {
        let connection = open(path)?;
        let mut names = connection
            .prepare("SELECT name, type FROM sqlite_schema WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY type, name")
            .map_err(say)?;
        let rows = names.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).map_err(say)?;
        let mut tables = Vec::new();
        for row in rows {
            let (name, kind) = row.map_err(say)?;
            let rowid =
                kind == "table" && connection.prepare(&format!("SELECT rowid FROM {} LIMIT 0", quote(&name))).is_ok();
            tables.push((name, rowid));
        }
        Ok(Database { tables })
    }

    pub fn shown(&self, path: &Path, table: &str) -> Result<Shown, String> {
        self.know(table)?;
        let connection = open(path)?;
        let mut info =
            connection.prepare("SELECT name, type FROM pragma_table_xinfo(?1) WHERE hidden != 1").map_err(say)?;
        let columns =
            info.query_map([table], |row| Ok(Column { name: row.get(0)?, kind: row.get(1)? })).map_err(say)?;
        let columns = columns.collect::<Result<_, _>>().map_err(say)?;
        let count = connection
            .query_row(&format!("SELECT count(*) FROM {}", quote(table)), [], |row| row.get::<_, i64>(0))
            .map_err(say)?;
        Ok(Shown { columns, count: count.unsigned_abs() })
    }

    pub fn rows(
        &self,
        path: &Path,
        table: &str,
        columns: &[Column],
        first: u64,
        count: usize,
    ) -> Result<Vec<Vec<Cell>>, String> {
        let known = self.know(table)?;
        let connection = open(path)?;
        // One more letter than is shown tells that there is more.
        let read = columns.iter().map(|column| {
            let name = quote(&column.name);
            format!("CASE WHEN length({name}) > {LONGEST} THEN substr({name}, 1, {}) ELSE {name} END", LONGEST + 1)
        });
        let order = if known { " ORDER BY rowid" } else { "" };
        let read = read.collect::<Vec<_>>().join(", ");
        let query = format!("SELECT {read} FROM {}{order} LIMIT ?1 OFFSET ?2", quote(table));
        let mut query = connection.prepare(&query).map_err(say)?;
        let mut rows = query.query([count as i64, first as i64]).map_err(say)?;
        let mut all = Vec::new();
        while let Some(row) = rows.next().map_err(say)? {
            all.push((0..columns.len()).map(|at| row.get_ref(at).map(cell)).collect::<Result<_, _>>().map_err(say)?);
        }
        Ok(all)
    }

    pub fn each(
        &self,
        path: &Path,
        table: &str,
        columns: &[String],
        take: &mut dyn FnMut(Vec<Cell>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.know(table)?;
        let connection = open(path)?;
        let read = columns.iter().map(|name| quote(name)).collect::<Vec<_>>().join(", ");
        let mut query = connection.prepare(&format!("SELECT {read} FROM {}", quote(table))).map_err(say)?;
        let mut rows = query.query([]).map_err(say)?;
        while let Some(row) = rows.next().map_err(say)? {
            take((0..columns.len()).map(|at| row.get_ref(at).map(cell)).collect::<Result<_, _>>().map_err(say)?)?;
        }
        Ok(())
    }

    /// Whether the rows of `table` have a `rowid`. One that isn't there is refused, so no other text gets into a query.
    fn know(&self, table: &str) -> Result<bool, String> {
        let found = self.tables.iter().find(|(name, _)| name == table);
        found.map(|(_, rowid)| *rowid).ok_or_else(|| format!("There is no table \"{table}\"."))
    }
}

/// A connection that is interrupted when it takes too long.
struct Limited {
    connection: Connection,
    /// Tells the clock to stop when this is dropped.
    _clock: mpsc::Sender<()>,
}

impl std::ops::Deref for Limited {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.connection
    }
}

fn open(path: &Path) -> Result<Limited, String> {
    limited(path, LONGEST_QUERY)
}

fn limited(path: &Path, longest: Duration) -> Result<Limited, String> {
    let access = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, access).map_err(say)?;
    connection.busy_timeout(Duration::from_secs(2)).map_err(say)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false).map_err(say)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true).map_err(say)?;
    let (_clock, stopped) = mpsc::channel();
    let handle = connection.get_interrupt_handle();
    std::thread::spawn(move || {
        while stopped.recv_timeout(longest) == Err(mpsc::RecvTimeoutError::Timeout) {
            handle.interrupt();
        }
    });
    Ok(Limited { connection, _clock })
}

fn cell(value: ValueRef) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(whole) => Cell::Number(whole.to_string()),
        ValueRef::Real(number) => Cell::Number(number.to_string()),
        ValueRef::Text(text) if text.len() > LONGEST => {
            Cell::Odd(String::from_utf8_lossy(text).chars().take(500).collect())
        }
        ValueRef::Text(text) => Cell::Text(String::from_utf8_lossy(text).into_owned()),
        ValueRef::Blob(bytes) => Cell::Odd(format!("{} bytes", bytes.len())),
    }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn say(error: rusqlite::Error) -> String {
    match error.sqlite_error_code() {
        Some(ErrorCode::OperationInterrupted) => "This took too long, so it was stopped.".to_owned(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view can count forever.
    #[test]
    fn a_query_that_never_ends_is_stopped() {
        let path = std::env::temp_dir().join(format!("editors-forever-{}.db", std::process::id()));
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE VIEW forever AS WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x FROM n;")
            .unwrap();
        let connection = limited(&path, Duration::from_millis(100)).unwrap();
        let counted = connection.query_row("SELECT count(*) FROM forever", [], |row| row.get::<_, i64>(0));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(counted.map_err(say), Err("This took too long, so it was stopped.".to_owned()));
    }
}
