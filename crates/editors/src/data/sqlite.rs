//! The tables of a SQLite database. Only what is on the screen is read, and a change is one statement.

use std::path::Path;
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OpenFlags, params_from_iter};

use super::{Cell, Change, Column};

/// More of one cell than this isn't read.
const LONGEST: usize = 10_000;

#[derive(Debug)]
pub struct Database {
    /// Tables and views. Only a table with a `rowid` can be changed.
    pub tables: Vec<(String, bool)>,
}

pub struct Shown {
    pub columns: Vec<Column>,
    pub count: u64,
}

impl Database {
    pub fn open(path: &Path) -> Result<Database, String> {
        let connection = connect(path, false)?;
        let mut names = connection
            .prepare("SELECT name, type FROM sqlite_schema WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY type, name")
            .map_err(say)?;
        let rows = names.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).map_err(say)?;
        let mut tables = Vec::new();
        for row in rows {
            let (name, kind) = row.map_err(say)?;
            let rowid = kind == "table" && connection.prepare(&format!("SELECT rowid FROM {} LIMIT 0", quote(&name))).is_ok();
            tables.push((name, rowid));
        }
        Ok(Database { tables })
    }

    pub fn shown(&self, path: &Path, table: &str) -> Result<Shown, String> {
        self.know(table)?;
        let connection = connect(path, false)?;
        let mut info = connection.prepare("SELECT name, type FROM pragma_table_xinfo(?1) WHERE hidden != 1").map_err(say)?;
        let columns = info.query_map([table], |row| Ok(Column { name: row.get(0)?, kind: row.get(1)? })).map_err(say)?;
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
    ) -> Result<(Vec<i64>, Vec<Vec<Cell>>), String> {
        let known = self.know(table)?;
        let connection = connect(path, false)?;
        // One more letter than is shown tells that there is more.
        let read = columns.iter().map(|column| {
            let name = quote(&column.name);
            format!("CASE WHEN length({name}) > {LONGEST} THEN substr({name}, 1, {}) ELSE {name} END", LONGEST + 1)
        });
        let rowid = if known { "rowid" } else { "0" };
        let order = if known { " ORDER BY rowid" } else { "" };
        let read = [rowid.to_owned()].into_iter().chain(read).collect::<Vec<_>>().join(", ");
        let query = format!("SELECT {read} FROM {}{order} LIMIT ?1 OFFSET ?2", quote(table));
        let mut query = connection.prepare(&query).map_err(say)?;
        let mut rows = query.query([count as i64, first as i64]).map_err(say)?;
        let (mut ids, mut all) = (Vec::new(), Vec::new());
        while let Some(row) = rows.next().map_err(say)? {
            ids.push(row.get(0).map_err(say)?);
            all.push((1..=columns.len()).map(|at| row.get_ref(at).map(cell)).collect::<Result<_, _>>().map_err(say)?);
        }
        Ok((ids, all))
    }

    pub fn each(
        &self,
        path: &Path,
        table: &str,
        columns: &[String],
        take: &mut dyn FnMut(Vec<Cell>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.know(table)?;
        let connection = connect(path, false)?;
        let read = columns.iter().map(|name| quote(name)).collect::<Vec<_>>().join(", ");
        let mut query = connection.prepare(&format!("SELECT {read} FROM {}", quote(table))).map_err(say)?;
        let mut rows = query.query([]).map_err(say)?;
        while let Some(row) = rows.next().map_err(say)? {
            take((0..columns.len()).map(|at| row.get_ref(at).map(cell)).collect::<Result<_, _>>().map_err(say)?)?;
        }
        Ok(())
    }

    /// Changes the database itself. `ids` names the row, and a cell that isn't what it was stays as it is.
    pub fn change(&self, path: &Path, table: &str, columns: &[Column], id: Option<i64>, change: &Change) -> Result<(), String> {
        if !self.know(table)? {
            return Err("Only a table can be changed here, and only one whose rows have a number.".into());
        }
        let connection = connect(path, true)?;
        let table = quote(table);
        let done = match change {
            Change::AddRow => connection.execute(&format!("INSERT INTO {table} DEFAULT VALUES"), []),
            Change::RemoveRow { .. } => {
                connection.execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [id.ok_or("No row was named.")?])
            }
            Change::AddColumn { name } => {
                return connection.execute(&format!("ALTER TABLE {table} ADD COLUMN {}", quote(name)), []).map(|_| ()).map_err(say);
            }
            Change::Set { row: None, column, to, .. } => {
                let name = quote(&columns.get(*column).ok_or("There is no such column.")?.name);
                return connection.execute(&format!("ALTER TABLE {table} RENAME COLUMN {name} TO {}", quote(to)), []).map(|_| ()).map_err(say);
            }
            Change::Set { column, to, was, .. } => {
                let id = id.ok_or("No row was named.")?;
                let column = columns.get(*column).ok_or("There is no such column.")?;
                let name = quote(&column.name);
                if matches!(was, Cell::Odd(_)) {
                    return Err("This cell can't be changed here. Ask the agent.".into());
                }
                let now = connection
                    .query_row(&format!("SELECT {name} FROM {table} WHERE rowid = ?1"), [id], |row| row.get::<_, Value>(0))
                    .map_err(|_| "This row isn't there any more.")?;
                if cell(ValueRef::from(&now)) != *was {
                    return Err("This cell was changed by somebody else meanwhile, so it was left as it is.".into());
                }
                // A column without a type keeps what it is given, so a number in it has to stay one. "007" isn't one.
                let kind = column.kind.to_uppercase();
                let words = matches!(now, Value::Text(_)) || ["CHAR", "TEXT", "CLOB"].iter().any(|one| kind.contains(one));
                let new = match (to.parse::<i64>(), to.parse::<f64>()) {
                    (Ok(whole), _) if !words && whole.to_string() == *to => Value::Integer(whole),
                    (Err(_), Ok(number)) if !words && number.is_finite() => Value::Real(number),
                    _ => Value::Text(to.clone()),
                };
                // The old value again: another program may have written since the line above.
                connection.execute(
                    &format!("UPDATE {table} SET {name} = ?1 WHERE rowid = ?2 AND {name} IS ?3"),
                    params_from_iter([new, Value::Integer(id), now]),
                )
            }
        };
        match done.map_err(say)? {
            0 => Err("This was changed by somebody else meanwhile, so it was left as it is.".into()),
            _ => Ok(()),
        }
    }

    /// Whether `table` can be changed. One that isn't there is refused, so no other text gets into a query.
    fn know(&self, table: &str) -> Result<bool, String> {
        let found = self.tables.iter().find(|(name, _)| name == table);
        found.map(|(_, rowid)| *rowid).ok_or_else(|| format!("There is no table \"{table}\"."))
    }
}

fn connect(path: &Path, write: bool) -> Result<Connection, String> {
    let access = if write { OpenFlags::SQLITE_OPEN_READ_WRITE } else { OpenFlags::SQLITE_OPEN_READ_ONLY };
    let connection = Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(say)?;
    connection.busy_timeout(Duration::from_secs(2)).map_err(say)?;
    // The file may come from anywhere: what it defines can't call functions that reach out of it.
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false).map_err(say)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true).map_err(say)?;
    Ok(connection)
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
    error.to_string()
}
