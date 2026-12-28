//! Walks through a file one record at a time, without ever holding more than one: a row of a CSV file, an element of a
//! JSON array, an entry of a JSON object, or a line.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

/// More of one record than this isn't kept.
pub const LONGEST: usize = 1 << 20;
/// The place of every such record is remembered. The rest is found by reading on from there.
const EVERY: u64 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// With what separates its fields.
    Csv(u8),
    /// A JSON value on each line.
    Lines,
    Array,
    Object,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    /// Where it starts in the file.
    pub at: u64,
    pub bytes: Vec<u8>,
    /// It is longer than [`LONGEST`], and `bytes` is its beginning.
    pub cut: bool,
}

pub struct Walk<R> {
    input: R,
    at: u64,
    shape: Shape,
}

impl<R: BufRead> Walk<R> {
    pub fn new(input: R, at: u64, shape: Shape) -> Walk<R> {
        Walk { input, at, shape }
    }

    /// The next record, or `None` at the end. With `keep` off, only its place is right.
    pub fn next(&mut self, keep: bool) -> io::Result<Option<Record>> {
        let json = matches!(self.shape, Shape::Array | Shape::Object);
        // What stands between two records.
        loop {
            match self.peek()? {
                Some(b'\n' | b'\r') => self.skip(1),
                Some(b' ' | b'\t' | b',') if json => self.skip(1),
                Some(b']' | b'}') if json => return Ok(None),
                Some(_) => break,
                None if json => return Err(io::Error::other("the JSON ends in the middle")),
                None => return Ok(None),
            }
        }
        let mut record = Record { at: self.at, ..Record::default() };
        let mut ends = End::new(self.shape);
        loop {
            let chunk = self.input.fill_buf()?;
            if chunk.is_empty() {
                if json || ends.quoted {
                    return Err(io::Error::other(if json {
                        "the JSON ends in the middle"
                    } else {
                        "a quote that was opened is never closed"
                    }));
                }
                break;
            }
            let end = chunk.iter().position(|byte| ends.at(*byte));
            let used = end.unwrap_or(chunk.len());
            if keep {
                let room = LONGEST - record.bytes.len();
                record.bytes.extend_from_slice(&chunk[..used.min(room)]);
                record.cut |= used > room;
            }
            self.skip(used);
            if end.is_some() {
                break;
            }
        }
        while !record.cut && record.bytes.last().is_some_and(|last| last.is_ascii_whitespace() && *last != b'\t') {
            // A space at the end of a CSV row belongs to its last field.
            if matches!(self.shape, Shape::Csv(_)) && record.bytes.last() == Some(&b' ') {
                break;
            }
            record.bytes.pop();
        }
        Ok(Some(record))
    }

    fn peek(&mut self) -> io::Result<Option<u8>> {
        Ok(self.input.fill_buf()?.first().copied())
    }

    fn skip(&mut self, count: usize) {
        self.input.consume(count);
        self.at += count as u64;
    }
}

/// Finds the end of a record byte by byte.
struct End {
    shape: Shape,
    quoted: bool,
    escaped: bool,
    /// A field starts here, so a quote opens one that is quoted.
    fresh: bool,
    depth: u32,
}

impl End {
    fn new(shape: Shape) -> End {
        End { shape, quoted: false, escaped: false, fresh: true, depth: 0 }
    }

    /// Whether the record ends before `byte`.
    fn at(&mut self, byte: u8) -> bool {
        match self.shape {
            Shape::Csv(between) => {
                if self.quoted {
                    self.quoted = byte != b'"';
                    // Two quotes stand for one: the second opens again.
                    self.fresh = !self.quoted;
                    return false;
                }
                self.quoted = byte == b'"' && self.fresh;
                self.fresh = byte == between;
                byte == b'\n'
            }
            Shape::Lines => byte == b'\n',
            Shape::Array | Shape::Object => {
                if self.quoted {
                    self.quoted = self.escaped || byte != b'"';
                    self.escaped = byte == b'\\' && !self.escaped;
                    return false;
                }
                match byte {
                    b'"' => self.quoted = true,
                    b'[' | b'{' => self.depth += 1,
                    b']' | b'}' if self.depth == 0 => return true,
                    b']' | b'}' => self.depth -= 1,
                    b',' => return self.depth == 0,
                    _ => {}
                }
                false
            }
        }
    }
}

/// Where the records of a file are.
#[derive(Debug)]
pub struct Index {
    pub shape: Shape,
    pub count: u64,
    marks: Vec<u64>,
}

impl Index {
    /// Goes through the whole file once.
    pub fn of(path: &Path, start: u64, shape: Shape) -> io::Result<Index> {
        let mut index = Index { shape, count: 0, marks: Vec::new() };
        let mut walk = walk(path, start, shape)?;
        while let Some(record) = walk.next(false)? {
            if index.count.is_multiple_of(EVERY) {
                index.marks.push(record.at);
            }
            index.count += 1;
        }
        Ok(index)
    }

    /// The records from number `first` on, at most `count`.
    pub fn read(&self, path: &Path, first: u64, count: usize) -> io::Result<Vec<Record>> {
        let Some(mark) = self.marks.get((first / EVERY) as usize).filter(|_| first < self.count) else {
            return Ok(Vec::new());
        };
        let mut walk = walk(path, *mark, self.shape)?;
        for _ in 0..first % EVERY {
            walk.next(false)?;
        }
        let mut records = Vec::new();
        while records.len() < count {
            match walk.next(true)? {
                Some(record) => records.push(record),
                None => break,
            }
        }
        Ok(records)
    }
}

pub fn walk(path: &Path, start: u64, shape: Shape) -> io::Result<Walk<BufReader<File>>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    Ok(Walk::new(BufReader::with_capacity(1 << 16, file), start, shape))
}

/// A field of a CSV row: where it is in the row, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

pub fn fields(row: &[u8], between: u8) -> Vec<Field> {
    let mut fields = Vec::new();
    let mut at = 0;
    loop {
        let from = at;
        let mut text = Vec::new();
        if row.get(at) == Some(&b'"') {
            at += 1;
            while at < row.len() {
                if row[at] != b'"' {
                    text.push(row[at]);
                } else if row.get(at + 1) == Some(&b'"') {
                    text.push(b'"');
                    at += 1;
                } else {
                    at += 1;
                    break;
                }
                at += 1;
            }
        }
        while at < row.len() && row[at] != between {
            text.push(row[at]);
            at += 1;
        }
        fields.push(Field { from, to: at, text: String::from_utf8_lossy(&text).into_owned() });
        if at >= row.len() {
            return fields;
        }
        at += 1;
    }
}

/// `text` as a field, with quotes where it needs them.
pub fn quoted(text: &str, between: u8) -> String {
    let odd = |c: char| c == char::from(between) || matches!(c, '"' | '\n' | '\r');
    if text.contains(odd) || text.starts_with(' ') || text.ends_with(' ') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}
