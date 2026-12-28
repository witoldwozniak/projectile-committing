//! CSV and JSON files as tables.

use std::fs;
use std::path::Path;

use serde_json::Value;
use serde_json::value::RawValue;

use super::records::{Field, Index, Record, Shape, fields, quoted, walk};
use super::{Cell, Change, Column, WRITABLE};

/// The first records decide what the columns of a JSON file are.
const LOOKED_AT: usize = 1000;
/// The name of the only column when the values aren't objects.
const VALUE: &str = "value";
const KEY: &str = "key";

#[derive(Debug)]
pub struct Text {
    index: Index,
    columns: Vec<String>,
}

type Entries<'a> = Vec<(String, &'a RawValue)>;

impl Text {
    pub fn open(path: &Path) -> Result<Text, String> {
        let say = |error: std::io::Error| error.to_string();
        let mut head = vec![0; 1 << 16];
        let read = std::io::Read::read(&mut fs::File::open(path).map_err(say)?, &mut head).map_err(say)?;
        head.truncate(read);
        let mark = if head.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
        let name = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let (start, shape) = match name.as_str() {
            "csv" | "tsv" | "tab" => (mark, Shape::Csv(between(&head[mark..], name == "csv"))),
            "jsonl" | "ndjson" => (mark, Shape::Lines),
            _ => {
                let first = head.iter().skip(mark).position(|byte| !byte.is_ascii_whitespace()).map(|at| at + mark);
                match first.map(|at| (at + 1, head[at])) {
                    Some((after, b'[')) => (after, Shape::Array),
                    Some((after, b'{')) => (after, Shape::Object),
                    _ => return Err("This JSON is neither a list nor an object, so there is no table in it.".into()),
                }
            }
        };
        let index = Index::of(path, start as u64, shape).map_err(say)?;
        let columns = match shape {
            Shape::Csv(between) => {
                let first = index.read(path, 0, 1).map_err(say)?;
                first.first().map(|row| fields(&row.bytes, between).into_iter().map(|field| field.text).collect())
            }
            Shape::Object => Some(vec![KEY.to_owned(), VALUE.to_owned()]),
            Shape::Array | Shape::Lines => {
                let mut columns: Vec<String> = Vec::new();
                let mut bare = false;
                for record in index.read(path, 0, LOOKED_AT).map_err(say)? {
                    match entries(&record.bytes) {
                        Some(entries) => {
                            for (key, _) in entries {
                                if !columns.contains(&key) {
                                    columns.push(key);
                                }
                            }
                        }
                        None => bare |= !record.cut,
                    }
                }
                if (bare || columns.is_empty()) && !columns.iter().any(|name| name == VALUE) {
                    columns.push(VALUE.to_owned());
                }
                Some(columns)
            }
        };
        Ok(Text { index, columns: columns.unwrap_or_default() })
    }

    pub fn columns(&self) -> Vec<Column> {
        self.columns.iter().map(|name| Column { name: name.clone(), kind: String::new() }).collect()
    }

    pub fn count(&self) -> u64 {
        self.index.count.saturating_sub(self.names())
    }

    /// The row of names is a record too.
    fn names(&self) -> u64 {
        u64::from(matches!(self.index.shape, Shape::Csv(_)))
    }

    pub fn rows(&self, path: &Path, first: u64, count: usize) -> Result<Vec<Vec<Cell>>, String> {
        if first >= self.count() {
            return Ok(Vec::new());
        }
        let records = self.index.read(path, first + self.names(), count).map_err(|error| error.to_string())?;
        Ok(records.iter().map(|record| self.cells(record)).collect())
    }

    /// Hands every row to `take`, one at a time.
    pub fn each(&self, path: &Path, take: &mut dyn FnMut(Vec<Cell>) -> Result<(), String>) -> Result<(), String> {
        let Some(first) = self.index.read(path, self.names(), 1).map_err(|error| error.to_string())?.first().cloned()
        else {
            return Ok(());
        };
        let mut walk = walk(path, first.at, self.index.shape).map_err(|error| error.to_string())?;
        while let Some(record) = walk.next(true).map_err(|error| error.to_string())? {
            take(self.cells(&record))?;
        }
        Ok(())
    }

    fn cells(&self, record: &Record) -> Vec<Cell> {
        if record.cut {
            let mut cells = vec![Cell::Null; self.columns.len()];
            if let Some(first) = cells.first_mut() {
                *first = Cell::Odd(String::from_utf8_lossy(&record.bytes).chars().take(500).collect());
            }
            return cells;
        }
        match self.index.shape {
            Shape::Csv(between) => {
                let mut fields = fields(&record.bytes, between).into_iter();
                let mut cells: Vec<Cell> = self
                    .columns
                    .iter()
                    .map(|_| fields.next().map_or(Cell::Null, |field| Cell::said(field.text)))
                    .collect();
                // A row that is longer than the names shows what it has more at its end.
                let more = fields.map(|field| field.text).collect::<Vec<_>>();
                if let Some(last) = cells.last_mut().filter(|_| !more.is_empty()) {
                    *last = Cell::Odd(
                        [vec![last.words().to_owned()], more].concat().join(&char::from(between).to_string()),
                    );
                }
                cells
            }
            Shape::Object => match entry(&record.bytes) {
                Some((key, _, value)) => vec![Cell::Text(key), Cell::json(value)],
                None => vec![Cell::Odd(String::from_utf8_lossy(&record.bytes).into_owned()), Cell::Null],
            },
            Shape::Array | Shape::Lines => match entries(&record.bytes) {
                Some(entries) => (self.columns.iter())
                    .map(|name| {
                        entries.iter().find(|(key, _)| key == name).map_or(Cell::Null, |(_, raw)| Cell::json(raw.get()))
                    })
                    .collect(),
                None => {
                    let whole = String::from_utf8_lossy(&record.bytes);
                    let value = serde_json::from_str::<&RawValue>(&whole).map(|raw| Cell::json(raw.get()));
                    let value = value.unwrap_or_else(|_| Cell::Odd(whole.into_owned()));
                    self.columns.iter().map(|name| if name == VALUE { value.clone() } else { Cell::Null }).collect()
                }
            },
        }
    }

    /// The whole file as it is after `change`. Only for a file that is small enough.
    pub fn changed(&self, path: &Path, change: &Change) -> Result<String, String> {
        let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
        if size > WRITABLE {
            let limit = WRITABLE >> 20;
            return Err(format!("This file is larger than {limit} MB, so it can't be changed here. Ask the agent."));
        }
        let text = String::from_utf8(fs::read(path).map_err(|error| error.to_string())?);
        let mut text = text.map_err(|_| "This file isn't UTF-8, so changing it here would damage it.".to_owned())?;
        if let Change::Set { row: Some(row), column, was, .. } = change {
            let now = self.cells(&self.record(path, row + self.names())?);
            if now.get(*column) != Some(was) {
                return Err("This cell isn't what it was any more, so it was left as it is.".into());
            }
        }
        match (self.index.shape, change) {
            (Shape::Csv(between), Change::Set { row, column, to, .. }) => {
                let number = row.map_or(0, |row| row + 1);
                self.replace_field(path, &mut text, between, number, *column, to)?;
            }
            (Shape::Csv(between), Change::AddRow) => {
                let between = char::from(between).to_string();
                // A row of one empty field would be an empty line, which is no row.
                let row =
                    if self.columns.len() < 2 { "\"\"".to_owned() } else { between.repeat(self.columns.len() - 1) };
                put_line(&mut text, &row);
            }
            (Shape::Csv(between), Change::AddColumn { name }) => {
                let mut whole = String::with_capacity(text.len());
                let mut from = 0;
                let all = self.index.read(path, 0, usize::MAX).map_err(|error| error.to_string())?;
                for (at, record) in all.iter().enumerate() {
                    let start = record.at as usize;
                    let end = start + record.bytes.len();
                    whole.push_str(&text[from..end]);
                    // A row that is too short gets the fields it lacks, so that the new one stands in its own column.
                    let has = fields(&record.bytes, between).len();
                    (has..=self.columns.len().max(1)).for_each(|_| whole.push(char::from(between)));
                    if at == 0 {
                        whole.push_str(&quoted(name, between));
                    }
                    from = end;
                }
                whole.push_str(&text[from..]);
                if all.is_empty() {
                    put_line(&mut whole, &quoted(name, between));
                }
                text = whole;
            }
            (Shape::Array | Shape::Lines | Shape::Object, Change::AddColumn { .. }) => {
                return Err("A JSON file has no columns of its own: each entry has the names it has.".into());
            }
            (Shape::Lines, Change::AddRow) => put_line(&mut text, "{}"),
            (Shape::Array, Change::AddRow) => {
                let end = text.rfind(']').ok_or("the JSON ends in the middle")?;
                let last = text[..end].trim_end().len();
                // The new one is laid out like the one before it.
                let before = self.last(path)?.map(|last| {
                    let start = last.at as usize;
                    let line = text[..start].rfind(|c: char| !c.is_whitespace()).map_or(0, |at| at + 1);
                    text[line..start].to_owned()
                });
                let new = before.map_or_else(|| "\n  {}\n".to_owned(), |space| format!(",{space}{{}}"));
                text.insert_str(last, &new);
            }
            (Shape::Object, Change::AddRow) => {
                return Err("Ask the agent to add an entry: it needs a name of its own.".into());
            }
            (shape, Change::RemoveRow { row }) => {
                let record = self.record(path, row + self.names())?;
                let (mut start, mut end) = (record.at as usize, record.at as usize + record.bytes.len());
                if matches!(shape, Shape::Array | Shape::Object) {
                    let after = text[end..].len() - text[end..].trim_start().len();
                    if text[end + after..].starts_with(',') {
                        end += after + 1;
                        end += text[end..].len() - text[end..].trim_start().len();
                    } else {
                        start = text[..start].trim_end().trim_end_matches(',').len();
                    }
                } else {
                    end += if text[end..].starts_with("\r\n") { 2 } else { usize::from(end < text.len()) };
                }
                text.replace_range(start..end, "");
            }
            (_, Change::Set { row: None, .. }) => {
                return Err("The names in a JSON file are changed by the agent.".into());
            }
            (shape, Change::Set { row: Some(row), column, to, .. }) => {
                let record = self.record(path, *row)?;
                let bytes = String::from_utf8_lossy(&record.bytes).into_owned();
                let start = record.at as usize;
                let name = self.columns.get(*column).ok_or("There is no such column.")?;
                let (from, until, new) = if shape == Shape::Object {
                    let (key, at, value) = entry(&record.bytes).ok_or("This entry isn't valid JSON.")?;
                    if *column == 0 {
                        let end = bytes[..at].rfind(':').ok_or("This entry isn't valid JSON.")?;
                        let end = bytes[..end].trim_end().len();
                        debug_assert!(!key.is_empty() || bytes.starts_with("\"\""));
                        (0, end, Value::from(to.as_str()).to_string())
                    } else {
                        (at, at + value.len(), as_json(to, Some(value)))
                    }
                } else if let Some(entries) = entries(&record.bytes) {
                    match entries.iter().find(|(key, _)| key == name) {
                        Some((_, raw)) => {
                            // The value is a part of the record's own bytes.
                            let at = raw.get().as_ptr() as usize - record.bytes.as_ptr() as usize;
                            (at, at + raw.get().len(), as_json(to, Some(raw.get())))
                        }
                        None => {
                            let end = bytes.rfind('}').ok_or("This entry isn't valid JSON.")?;
                            let end = bytes[..end].trim_end().len();
                            let comma = if entries.is_empty() { "" } else { ", " };
                            (end, end, format!("{comma}{}: {}", Value::from(name.as_str()), as_json(to, None)))
                        }
                    }
                } else if name == VALUE {
                    (0, bytes.len(), as_json(to, Some(&bytes)))
                } else {
                    return Err("This entry has no names, so nothing can be put there.".into());
                };
                text.replace_range(start + from..start + until, &new);
            }
        }
        Ok(text)
    }

    fn replace_field(
        &self,
        path: &Path,
        text: &mut String,
        between: u8,
        number: u64,
        column: usize,
        to: &str,
    ) -> Result<(), String> {
        let record = self.record(path, number)?;
        let all = fields(&record.bytes, between);
        let start = record.at as usize;
        let mut new = quoted(to, between);
        // An empty line would be no row.
        if new.is_empty() && all.len() == 1 {
            new = "\"\"".to_owned();
        }
        match all.get(column) {
            Some(Field { from, to, .. }) => text.replace_range(start + from..start + to, &new),
            None => {
                let missing = char::from(between).to_string().repeat(column + 1 - all.len());
                text.insert_str(start + record.bytes.len(), &(missing + &new));
            }
        }
        Ok(())
    }

    fn record(&self, path: &Path, number: u64) -> Result<Record, String> {
        let found = self.index.read(path, number, 1).map_err(|error| error.to_string())?.into_iter().next();
        let record = found.ok_or("This row isn't there any more.")?;
        if record.cut {
            return Err("This row is too long to be changed here. Ask the agent.".into());
        }
        Ok(record)
    }

    fn last(&self, path: &Path) -> Result<Option<Record>, String> {
        if self.count() == 0 { Ok(None) } else { self.record(path, self.count() - 1).map(Some) }
    }
}

/// Adds `line` at the end, with the line ends that the file has.
fn put_line(text: &mut String, line: &str) {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(end);
    }
    text.push_str(line);
    text.push_str(end);
}

/// What separates the fields: whichever of the usual ones the first line has most.
fn between(head: &[u8], comma: bool) -> u8 {
    if !comma {
        return b'\t';
    }
    let line = head.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let count = |one: u8| {
        let mut quoted = false;
        line.iter()
            .filter(|byte| {
                quoted ^= **byte == b'"';
                !quoted && **byte == one
            })
            .count()
    };
    // The last of those that are equal wins, so the comma stands last.
    b"|\t;,".iter().copied().max_by_key(|one| count(*one)).expect("the list isn't empty")
}

/// The names and values of an object, or `None` for any other value.
fn entries(bytes: &[u8]) -> Option<Entries<'_>> {
    struct All<'a>(Entries<'a>);
    impl<'de: 'a, 'a> serde::Deserialize<'de> for All<'a> {
        fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
            struct Take;
            impl<'de> serde::de::Visitor<'de> for Take {
                type Value = Entries<'de>;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("an object")
                }
                fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                    let mut all = Vec::new();
                    while let Some(entry) = map.next_entry()? {
                        all.push(entry);
                    }
                    Ok(all)
                }
            }
            from.deserialize_map(Take).map(All)
        }
    }
    serde_json::from_slice::<All>(bytes).ok().map(|all| all.0)
}

/// An entry of an object as it stands in the file, `"key": value`: the key, and where the value starts and what it is.
fn entry(bytes: &[u8]) -> Option<(String, usize, &str)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut keys = serde_json::Deserializer::from_str(text).into_iter::<String>();
    let key = keys.next()?.ok()?;
    let rest = &text[keys.byte_offset()..];
    let value = rest.trim_start().strip_prefix(':')?.trim_start();
    serde_json::from_str::<&RawValue>(value).ok()?;
    Some((key, text.len() - value.len(), value))
}

/// What a person typed as a JSON value. A text stays a text, also when it looks like a number.
fn as_json(typed: &str, before: Option<&str>) -> String {
    let was_text = before.is_some_and(|before| before.starts_with('"'));
    // Emptying a number or a list leaves nothing, and not a text.
    if typed.is_empty() && before.is_some() && !was_text {
        return "null".to_owned();
    }
    match serde_json::from_str::<&RawValue>(typed) {
        Ok(raw) if !was_text => raw.get().to_owned(),
        _ => Value::from(typed).to_string(),
    }
}
