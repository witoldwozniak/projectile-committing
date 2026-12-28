//! The tables of a SQLite database, to look at. The file comes from an agent, so it is opened for reading only, what it
//! defines can't reach out of it, and no query runs for longer than [`LONGEST_QUERY`].

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OpenFlags};

use super::{Cell, Column};

/// More of one cell than this isn't read.
const LONGEST: usize = 10_000;
/// Another program that writes may have to wait this long for us.
const LONGEST_QUERY: Duration = Duration::from_secs(5);
/// The most bytes of one value. A view could make up a larger one than the memory holds.
const LARGEST: i32 = 64 << 20;
const LARGEST_COPY: u64 = 1 << 30;

#[derive(Debug)]
pub struct Database {
    /// Tables and views, and whether the rows of each have a `rowid` to be sorted by.
    pub tables: Vec<(String, bool)>,
    copy: Option<Copied>,
}

/// A database whose log no program has taken in, such as after a crash. SQLite would write beside it to read that, so it
/// does it here, and this is gone afterwards.
#[derive(Debug)]
struct Copied(PathBuf);

impl Copied {
    fn of(path: &Path) -> Result<Copied, String> {
        let say = |error: std::io::Error| format!("This database couldn't be copied to read its log: {error}");
        let size = |path: &Path| std::fs::metadata(path).map(|about| about.len());
        let log = beside(path, "-wal");
        if size(path).map_err(say)? + size(&log).map_err(say)? > LARGEST_COPY {
            return Err(
                "This database is larger than 1 GB and has changes in a file beside it (-wal) that no program has \
                        taken in yet. Ask the agent to open it once and to close it."
                    .to_owned(),
            );
        }
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).expect("the system has random numbers");
        let folder = std::env::temp_dir().join(format!("projectile-data-{:016x}", u64::from_ne_bytes(bytes)));
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&folder).map_err(say)?;
        let copied = Copied(folder);
        std::fs::copy(path, copied.file()).map_err(say)?;
        std::fs::copy(&log, beside(&copied.file(), "-wal")).map_err(say)?;
        Ok(copied)
    }

    fn file(&self) -> PathBuf {
        self.0.join("copy.db")
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Shown {
    pub columns: Vec<Column>,
    pub count: u64,
}

impl Database {
    pub fn open(path: &Path) -> Result<Database, String> {
        let copy = if has_log(path)? && beside(path, "-wal").exists() && !beside(path, "-shm").exists() {
            Some(Copied::of(path)?)
        } else {
            None
        };
        let inside = copy.as_ref().map(Copied::file);
        let path = inside.as_deref().unwrap_or(path);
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
        drop(names);
        Ok(Database { tables, copy })
    }

    fn connect(&self, path: &Path) -> Result<Limited, String> {
        open(self.copy.as_ref().map(Copied::file).as_deref().unwrap_or(path))
    }

    pub fn shown(&self, path: &Path, table: &str) -> Result<Shown, String> {
        self.know(table)?;
        let connection = self.connect(path)?;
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
        let connection = self.connect(path)?;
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
        let connection = self.connect(path)?;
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

fn beside(path: &Path, what: &str) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(what);
    name.into()
}

/// Whether it keeps a write-ahead log: https://sqlite.org/fileformat2.html#file_format_version_numbers
fn has_log(path: &Path) -> Result<bool, String> {
    let mut head = [0; 20];
    let read = std::fs::File::open(path).and_then(|mut file| std::io::Read::read(&mut file, &mut head));
    Ok(read.map_err(|error| error.to_string())? == 20 && head[19] == 2)
}

/// How to open the file so that nothing is made beside it. SQLite makes two files for a database with a log, also for
/// somebody who only reads.
fn address(path: &Path) -> Result<String, String> {
    let mut address = String::from("file:");
    for byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => address.push(char::from(*byte)),
            _ => address.push_str(&format!("%{byte:02X}")),
        }
    }
    if has_log(path)? && !beside(path, "-wal").exists() {
        // Nobody has it open, so it doesn't change under us, and SQLite doesn't have to look.
        address.push_str("?immutable=1");
    }
    Ok(address)
}

fn limited(path: &Path, longest: Duration) -> Result<Limited, String> {
    let access = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
    let connection = Connection::open_with_flags(address(path)?, access).map_err(say)?;
    connection.busy_timeout(Duration::from_secs(2)).map_err(say)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false).map_err(say)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true).map_err(say)?;
    connection.set_limit(Limit::SQLITE_LIMIT_LENGTH, LARGEST).map_err(say)?;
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
        Some(ErrorCode::TooBig) => "A value in it is larger than 64 MB, which is too much to look at here.".to_owned(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(name: &str, sql: &str) -> Temp {
            let folder = std::env::temp_dir().join(format!("editors-{name} #?%-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join("a.db");
            Connection::open(&path).unwrap().execute_batch(sql).unwrap();
            Temp(path)
        }
        fn beside(&self) -> usize {
            std::fs::read_dir(self.0.parent().unwrap()).unwrap().count() - 1
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            std::fs::remove_dir_all(self.0.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn it_can_only_be_read_and_what_it_defines_is_not_trusted() {
        for log in ["", "PRAGMA journal_mode = wal;"] {
            let file = Temp::new("locked", &format!("{log} CREATE TABLE t (a); INSERT INTO t VALUES (1);"));
            let connection = open(&file.0).unwrap();
            for sql in ["INSERT INTO t VALUES (2)", "DROP TABLE t", "PRAGMA user_version = 7"] {
                let refused = connection.execute_batch(sql).map_err(|error| error.sqlite_error_code());
                assert_eq!(refused, Err(Some(ErrorCode::ReadOnly)), "{sql}");
            }
            assert!(!connection.db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA).unwrap());
            assert!(connection.db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE).unwrap());
        }
    }

    #[test]
    fn looking_leaves_nothing_beside_the_file() {
        let file = Temp::new("log", "PRAGMA journal_mode = wal; CREATE TABLE t (a); INSERT INTO t VALUES (1);");
        assert_eq!(file.beside(), 0);
        let database = Database::open(&file.0).unwrap();
        assert_eq!(database.shown(&file.0, "t").unwrap().count, 1);
        assert_eq!(file.beside(), 0);
        // While another program has it open, what that has written is there too, and its files stay.
        let other = Connection::open(&file.0).unwrap();
        other.execute_batch("INSERT INTO t VALUES (2)").unwrap();
        assert_eq!((database.shown(&file.0, "t").unwrap().count, file.beside()), (2, 2));
        // What a crash leaves: a log, and nobody who has it open.
        std::fs::copy(beside(&file.0, "-wal"), file.0.with_file_name("kept")).unwrap();
        std::fs::copy(&file.0, file.0.with_file_name("kept.db")).unwrap();
        drop(other);
        let crashed = file.0.with_file_name("kept.db");
        std::fs::rename(file.0.with_file_name("kept"), beside(&crashed, "-wal")).unwrap();
        let before = (std::fs::read(&crashed).unwrap(), std::fs::read(beside(&crashed, "-wal")).unwrap());
        let database = Database::open(&crashed).unwrap();
        assert_eq!(database.shown(&crashed, "t").unwrap().count, 2);
        let copy = database.copy.as_ref().unwrap().0.clone();
        drop(database);
        assert!(!copy.exists());
        assert_eq!((std::fs::read(&crashed).unwrap(), std::fs::read(beside(&crashed, "-wal")).unwrap()), before);
        assert_eq!(file.beside(), 2);
    }

    #[test]
    fn a_value_that_is_larger_than_the_memory_is_refused() {
        let file = Temp::new("large", "CREATE VIEW large AS SELECT hex(zeroblob(200000000)) AS a;");
        let database = Database::open(&file.0).unwrap();
        let columns = database.shown(&file.0, "large").unwrap().columns;
        assert!(database.rows(&file.0, "large", &columns, 0, 1).unwrap_err().contains("64 MB"));
    }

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
