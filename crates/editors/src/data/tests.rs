use super::*;
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

/// A file that is gone after the test.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str, text: impl AsRef<[u8]>) -> Temp {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "editors-data-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        fs::write(&path, text).unwrap();
        Temp(path)
    }
    fn reader(&self) -> Reader {
        Reader::open(&self.0).unwrap()
    }
    /// The words of all cells, as the page gets them.
    fn rows(&self, first: u64, count: usize) -> Vec<Vec<String>> {
        let rows = self.reader().answer(&Ask::Rows { table: String::new(), first, count }).unwrap();
        let rows: Vec<Vec<Cell>> = serde_json::from_value(rows["rows"].clone()).unwrap();
        rows.iter().map(|row| row.iter().map(|cell| cell.words().to_owned()).collect()).collect()
    }
    fn change(&self, mut change: Change) -> Result<String, String> {
        let mut reader = self.reader();
        if let Change::Set { row: Some(row), column, was, .. } = &mut change {
            let rows = reader.answer(&Ask::Rows { table: String::new(), first: *row, count: 1 })?;
            *was = serde_json::from_value(rows["rows"][0][*column].clone()).unwrap();
        }
        let stamp = reader.stamp.clone();
        // The file is as before after this, so that a test can go on from there.
        let before = fs::read(&self.0).unwrap();
        reader.answer(&Ask::Change { change, stamp })?;
        let after = fs::read_to_string(&self.0).unwrap();
        fs::write(&self.0, before).unwrap();
        Ok(after)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.parent().unwrap()).unwrap();
    }
}

fn set(row: Option<u64>, column: usize, to: &str) -> Change {
    Change::Set { row, column, was: Cell::Null, to: to.into() }
}

#[test]
fn csv_with_quotes_and_line_ends_inside_reads_right() {
    let text = "\u{feff}name;note\r\n\"Smith; Jo\";\"two\r\nlines\"\r\n\r\nplain;\"say \"\"hi\"\"\"\r\nshort\r\n";
    let file = Temp::new("a.csv", text);
    let open = file.reader().answer(&Ask::Open { table: None }).unwrap();
    assert_eq!((&open["columns"][0]["name"], &open["count"]), (&json!("name"), &json!(3)));
    assert_eq!(file.rows(0, 9), [["Smith; Jo", "two\r\nlines"], ["plain", "say \"hi\""], ["short", ""]]);
}

#[test]
fn a_change_to_csv_leaves_everything_else_as_it_was() {
    let file = Temp::new("a.csv", "a,b\n 1 ,\"x\"\n2,y");
    assert_eq!(file.change(set(Some(0), 0, "one, two")).unwrap(), "a,b\n\"one, two\",\"x\"\n2,y");
    assert_eq!(file.change(set(None, 1, "c")).unwrap(), "a,c\n 1 ,\"x\"\n2,y");
    assert_eq!(file.change(Change::AddRow).unwrap(), "a,b\n 1 ,\"x\"\n2,y\n,\n");
    assert_eq!(file.change(Change::RemoveRow { row: 0 }).unwrap(), "a,b\n2,y");
    assert_eq!(file.change(Change::AddColumn { name: "c".into() }).unwrap(), "a,b,c\n 1 ,\"x\",\n2,y,");
}

#[test]
fn a_change_to_json_leaves_everything_else_as_it_was() {
    let text = "[\n  {\"id\": 1.50, \"name\": \"A\\u0042\"},\n  {\"id\": 2, \"tags\": [1, 2]}\n]\n";
    let file = Temp::new("a.json", text);
    assert_eq!(file.rows(0, 9), [["1.50", "AB", ""], ["2", "", "[1, 2]"]]);
    assert_eq!(file.change(set(Some(0), 0, "3")).unwrap(), text.replace("1.50", "3"));
    // A text stays one.
    assert_eq!(file.change(set(Some(0), 1, "7")).unwrap(), text.replace("\"A\\u0042\"", "\"7\""));
    assert_eq!(file.change(set(Some(1), 1, "C")).unwrap(), text.replace("2]}", "2], \"name\": \"C\"}"));
    assert_eq!(file.change(Change::AddRow).unwrap(), text.replace("2]}", "2]},\n  {}"));
    assert_eq!(file.change(Change::RemoveRow { row: 0 }).unwrap(), "[\n  {\"id\": 2, \"tags\": [1, 2]}\n]\n");
    let gone = file.change(Change::RemoveRow { row: 1 }).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&gone).unwrap(), json!([{"id": 1.5, "name": "AB"}]));
}

#[test]
fn emptying_a_cell_never_takes_a_row_away_or_makes_a_text() {
    let short = Temp::new("a.csv", "a,b,c\n1,2,3\n5\n");
    assert_eq!(short.change(set(Some(1), 0, "")).unwrap(), "a,b,c\n1,2,3\n\"\"\n");
    let numbers = Temp::new("a.json", r#"[{"a": 5, "b": "x", "c": [1]}]"#);
    assert_eq!(numbers.change(set(Some(0), 0, "")).unwrap(), r#"[{"a": null, "b": "x", "c": [1]}]"#);
    assert_eq!(numbers.change(set(Some(0), 1, "")).unwrap(), r#"[{"a": 5, "b": "", "c": [1]}]"#);
    assert_eq!(numbers.change(set(Some(0), 2, "")).unwrap(), r#"[{"a": 5, "b": "x", "c": null}]"#);
}

#[test]
fn objects_and_lines_are_tables_too() {
    let object = Temp::new("a.json", "{\"a\\\"b\": {\"x\": \"}\"}, \"c\": 1}");
    assert_eq!(object.rows(0, 9), [["a\"b", "{\"x\": \"}\"}"], ["c", "1"]]);
    assert_eq!(object.change(set(Some(1), 1, "2")).unwrap(), "{\"a\\\"b\": {\"x\": \"}\"}, \"c\": 2}");
    assert_eq!(object.change(set(Some(1), 0, "d")).unwrap(), "{\"a\\\"b\": {\"x\": \"}\"}, \"d\": 1}");
    let lines = Temp::new("a.jsonl", "{\"a\": 1}\n5\nnot json\n");
    assert_eq!(lines.rows(0, 9), [["1", ""], ["", "5"], ["", "not json"]]);
}

#[test]
fn a_broken_file_says_so() {
    for (name, text) in [
        ("a.json", "[1, 2"),
        ("a.json", "12"),
        ("a.csv", "a\n\"open"),
        ("a.sqlite", "no database, but long enough to look at"),
    ] {
        let file = Temp::new(name, text);
        assert!(Reader::open(&file.0).is_err(), "{name}: {text}");
    }
}

#[test]
fn the_last_row_can_be_asked_for_alone() {
    for (name, text) in [("a.csv", "a\n1\n2\n3\n"), ("a.json", "[1, 2, 3]")] {
        let file = Temp::new(name, text);
        assert_eq!((file.rows(2, 9), file.rows(3, 9)), (vec![vec!["3".to_owned()]], Vec::new()));
    }
    assert_eq!(Temp::new("a.csv", "").rows(0, 9), Vec::<Vec<String>>::new());
}

/// Any text in any cell comes back as it was, for rows of every length and on both sides of the places that are kept.
#[test]
fn what_is_set_is_what_is_read() {
    let odd = ["", " ", "a", "\"", "\"\"", ",", "\n", "\r\n", "a\"b,c\nd", "żółw", "1e5", "\\", "]", "}", "null", "\t"];
    let mut state = 7_u64;
    let mut next = move |below: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    for (name, start) in [
        ("a.csv", String::from("x,y,z\n") + &"1,2,3\n".repeat(600)),
        ("a.json", format!("[{}]", vec!["{\"x\": \"1\", \"y\": \"2\", \"z\": \"3\"}"; 600].join(",\n"))),
    ] {
        let file = Temp::new(name, start);
        let mut wanted = file.rows(0, 500);
        wanted.extend(file.rows(500, 500));
        for _ in 0..60 {
            let (row, column, to) = (next(600), next(3), odd[next(odd.len())]);
            fs::write(&file.0, file.change(set(Some(row as u64), column, to)).unwrap()).unwrap();
            wanted[row][column] = to.to_owned();
            let from = row.saturating_sub(1);
            assert_eq!(file.rows(from as u64, 3), wanted[from..(from + 3).min(600)], "{name}, row {row}: {to:?}");
        }
        let all = [file.rows(0, 500), file.rows(500, 500)].concat();
        assert_eq!(all, wanted);
    }
}

#[test]
fn a_huge_or_odd_entry_is_cut_and_the_others_are_there() {
    let huge = "x".repeat(3 << 20);
    let deep = "[".repeat(5000) + &"]".repeat(5000);
    for (name, text) in [
        ("a.csv", format!("a,b\n1,\"{huge}\"\n2,3\n")),
        ("a.json", format!("[{{\"a\": 1, \"b\": \"{huge}\"}}, {{\"a\": 2, \"b\": 3}}]")),
        ("a.json", format!("[{{\"a\": 1, \"b\": {deep}}}, {{\"a\": 2, \"b\": 3}}]")),
        ("a.csv", format!("a,b\n{}\n2,3\n", "\0\u{1}\u{7f},".repeat(9))),
    ] {
        let file = Temp::new(name, text);
        let answer = file.reader().answer(&Ask::Rows { table: String::new(), first: 0, count: 9 }).unwrap();
        assert!(answer.to_string().len() < 20_000, "{name}: only the beginning goes to the page");
        assert_eq!(file.rows(1, 9)[0][..2], ["2", "3"], "{name}");
        let odd: Vec<Cell> = serde_json::from_value(answer["rows"][0].clone()).unwrap();
        assert!(odd.iter().any(|cell| matches!(cell, Cell::Odd(_) | Cell::Json(_))), "{name}");
    }
}

#[test]
fn a_damaged_database_says_so() {
    let file = Temp::new("a.db", "");
    let connection = rusqlite::Connection::open(&file.0).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE t (a);
             WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 2000)
             INSERT INTO t SELECT hex(randomblob(450)) FROM n;",
        )
        .unwrap();
    drop(connection);
    let mut bytes = fs::read(&file.0).unwrap();
    bytes[3 * 4096..].fill(0xa5);
    fs::write(&file.0, bytes).unwrap();
    let mut said = Vec::new();
    let mut reader = file.reader();
    for ask in [Ask::Open { table: None }, Ask::Rows { table: "t".into(), first: 0, count: 500 }] {
        said.extend(reader.answer(&ask).err());
    }
    assert!(said.iter().any(|why| why.contains("malformed")), "{said:?}");
}

fn database() -> Temp {
    let file = Temp::new("a.sqlite", "");
    let connection = rusqlite::Connection::open(&file.0).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE \"odd \"\"name\" (id INTEGER PRIMARY KEY, code TEXT, size, raw BLOB);
             INSERT INTO \"odd \"\"name\" VALUES (3, '007', 1.5, x'00ff'), (9, NULL, 2, NULL);
             CREATE VIEW small AS SELECT code FROM \"odd \"\"name\";",
        )
        .unwrap();
    file
}

#[test]
fn a_database_is_looked_at_and_never_changed() {
    let file = database();
    let before = fs::read(&file.0).unwrap();
    let mut reader = file.reader();
    let open = reader.answer(&Ask::Open { table: None }).unwrap();
    assert_eq!((&open["tables"], &open["count"]), (&json!(["odd \"name", "small"]), &json!(2)));
    assert_eq!(open["changes"], false);
    let rows = reader.answer(&Ask::Rows { table: "odd \"name".into(), first: 0, count: 9 }).unwrap();
    assert_eq!(rows["rows"][0], json!([{"number": "3"}, {"text": "007"}, {"number": "1.5"}, {"odd": "2 bytes"}]));
    assert_eq!(rows["rows"][1], json!([{"number": "9"}, "null", {"number": "2"}, "null"]));
    let view = reader.answer(&Ask::Rows { table: "small".into(), first: 1, count: 9 }).unwrap();
    assert_eq!(view["rows"], json!([["null"]]));
    let gone = Ask::Rows { table: "x; DROP TABLE y".into(), first: 0, count: 1 };
    assert!(reader.answer(&gone).unwrap_err().contains("no table"));
    let change = Ask::Change { change: Change::AddRow, stamp: reader.stamp.clone() };
    assert!(reader.answer(&change).unwrap_err().contains("only be looked at"));
    assert_eq!(fs::read(&file.0).unwrap(), before);
}

fn chart(form: &str, x: &str, y: &[&str], how: &str) -> Ask {
    let chart = json!({"ask": "chart", "table": "", "chart": {"form": form, "x": x, "y": y, "how": how}});
    serde_json::from_value(chart).unwrap()
}

#[test]
fn charts_count_up_the_whole_file() {
    let mut text = String::from("day,kind,size\n");
    for at in 0..3000 {
        text.push_str(&format!("{},k{},{}\n", at, at % 40, at % 3));
    }
    let file = Temp::new("a.csv", text);
    let mut reader = file.reader();
    let bars = reader.answer(&chart("bars", "kind", &[], "count")).unwrap();
    assert_eq!((bars["bars"].as_array().unwrap().len(), &bars["rest"]), (30, &json!({"count": 10, "y": [750.0]})));
    let line = reader.answer(&chart("line", "day", &["size"], "sum")).unwrap();
    let points = line["points"].as_array().unwrap();
    let sum: f64 = points.iter().map(|point| point["y"][0].as_f64().unwrap()).sum();
    assert_eq!((points.len(), sum, &line["joined"]), (400, 3000.0, &json!(true)));
    let dots = reader.answer(&chart("dots", "day", &["size"], "sum")).unwrap();
    assert_eq!((dots["points"].as_array().unwrap().len(), &dots["seen"]), (2000, &json!(3000)));
    assert!(reader.answer(&chart("line", "kind", &["size"], "sum")).unwrap_err().contains("no numbers or dates"));
    assert!(reader.answer(&chart("bars", "gone", &["size"], "sum")).is_err());
}

#[test]
fn an_agents_change_is_seen_and_never_overwritten() {
    let file = Temp::new("a.csv", "a,b\n1,2\n");
    let mut reader = file.reader();
    let stamp = reader.stamp.clone();
    fs::write(&file.0, "a,b\n1,2\n3,4\n").unwrap();
    let change = Ask::Change { change: set(Some(0), 0, "9"), stamp };
    assert!(reader.answer(&change).unwrap_err().contains("somebody else"));
    assert_eq!(reader.answer(&Ask::Open { table: None }).unwrap()["count"], 2);
    // Also one that asks from the file as it is, but saw something else in the cell.
    let set = Change::Set { row: Some(1), column: 0, was: Cell::Number("1".into()), to: "9".into() };
    let change = Ask::Change { change: set, stamp: reader.stamp.clone() };
    assert!(reader.answer(&change).unwrap_err().contains("isn't what it was"));
}

#[test]
fn a_pasted_table_fills_the_cells_and_adds_the_rows_that_it_needs() {
    let cells = [["7", "a;b"], ["", "two\nlines"], ["9", "z"]];
    for (name, text, column, wanted) in [
        ("a.csv", "k;v;w\r\n1;2;3\r\n4", 1, "k;v;w\r\n1;2;3\r\n4;7;\"a;b\"\r\n;;\"two\nlines\"\r\n;9;z\r\n"),
        (
            "a.json",
            "[\n  {\"k\": 1, \"v\": 2, \"w\": 3},\n  {\"k\": 4, \"w\": \"x\"}\n]\n",
            1,
            "[\n  {\"k\": 1, \"v\": 2, \"w\": 3},\n  {\"k\": 4, \"w\": \"a;b\", \"v\": 7},\n  {\"w\": \"two\\nlines\"},\n  \
             {\"v\": 9, \"w\": \"z\"}\n]\n",
        ),
        (
            "a.jsonl",
            "{\"k\": 1, \"v\": 2}\n{\"k\": 4}\n",
            0,
            "{\"k\": 1, \"v\": 2}\n{\"k\": 7, \"v\": \"a;b\"}\n{\"v\": \"two\\nlines\"}\n{\"k\": 9, \"v\": \"z\"}\n",
        ),
    ] {
        let file = Temp::new(name, text);
        let mut reader = file.reader();
        let rows: Vec<Vec<String>> = cells.iter().map(|row| row.map(str::to_owned).to_vec()).collect();
        let paste = |row, column| Change::Paste { row, column, rows: rows.clone() };
        let stamp = reader.stamp.clone();
        let narrow = reader.answer(&Ask::Change { change: paste(1, column + 1), stamp: stamp.clone() });
        assert!(narrow.unwrap_err().contains("only 1 fit"), "{name}");
        assert_eq!(fs::read_to_string(&file.0).unwrap(), text);
        let answer = reader.answer(&Ask::Change { change: paste(1, column), stamp }).unwrap();
        assert_eq!(fs::read_to_string(&file.0).unwrap(), wanted, "{name}");
        // It is one step.
        assert_eq!(answer["undo"], 1);
        reader.answer(&Ask::Travel { back: true }).unwrap();
        assert_eq!(fs::read_to_string(&file.0).unwrap(), text, "{name}");
    }
    // Into a file with nothing in it, and one whose entries have names.
    let file = Temp::new("a.json", "[]");
    let mut reader = file.reader();
    let stamp = reader.stamp.clone();
    let rows = vec![vec!["1".to_owned()], vec!["2".to_owned()]];
    let columns = reader.answer(&Ask::Open { table: None }).unwrap()["columns"].as_array().unwrap().len();
    let pasted = reader.answer(&Ask::Change { change: Change::Paste { row: 0, column: 0, rows: rows.clone() }, stamp });
    assert_eq!(pasted.is_ok(), columns > 0);
    serde_json::from_str::<Value>(&fs::read_to_string(&file.0).unwrap()).expect("it is still JSON");
    let file = Temp::new("a.json", "{\"a\": 1}");
    let mut reader = file.reader();
    let stamp = reader.stamp.clone();
    let pasted = reader.answer(&Ask::Change { change: Change::Paste { row: 0, column: 1, rows }, stamp });
    assert!(pasted.unwrap_err().contains("Ask the agent"));
}

#[test]
fn undoing_never_takes_another_row_that_looks_the_same() {
    let row = |at: usize| if at == 20 { "x,5\n" } else { "x,0\n" };
    let text: String = std::iter::once("k,v\n").chain((1..=200).map(row)).collect();
    let set = |row, was: &str, to: &str| {
        let was = Cell::Number(was.into());
        Change::Set { row: Some(row), column: 1, was, to: to.into() }
    };
    let gone = "omebody else has changed";
    for agent in [false, true] {
        let file = Temp::new("a.csv", &text);
        let mut reader = file.reader();
        let stamp = reader.stamp.clone();
        reader.answer(&Ask::Change { change: set(19, "5", "0"), stamp }).unwrap();
        if agent {
            let now = fs::read_to_string(&file.0).unwrap();
            let theirs = now.replacen("k,v\n", "k,v\nx,0\nx,0\nx,0\n", 1);
            fs::write(&file.0, &theirs).unwrap();
            assert!(reader.answer(&Ask::Travel { back: true }).unwrap_err().contains(gone));
            // What the user changes after that can be taken back, and what was before it is still refused.
            let stamp = reader.answer(&Ask::Open { table: None }).unwrap()["stamp"].as_str().unwrap().to_owned();
            reader.answer(&Ask::Change { change: set(50, "0", "7"), stamp }).unwrap();
            reader.answer(&Ask::Travel { back: true }).unwrap();
            assert!(reader.answer(&Ask::Travel { back: true }).unwrap_err().contains(gone));
            assert_eq!(fs::read_to_string(&file.0).unwrap(), theirs);
        } else {
            for (back, wanted) in [(true, text.clone()), (false, text.replace("x,5", "x,0"))] {
                reader.answer(&Ask::Travel { back }).unwrap();
                assert_eq!(fs::read_to_string(&file.0).unwrap(), wanted);
            }
        }
    }
}

#[test]
fn every_change_can_be_taken_back_and_done_again() {
    for (name, text) in [
        ("a.csv", "\u{feff}a;b\r\n1;\"x;\r\ny\"\r\n2;z"),
        ("a.json", "[\n  {\"a\": 1, \"b\": \"x\"},\n  {\"a\": 2, \"b\": \"ż\"}\n]\n"),
        ("a.jsonl", "{\"a\": 1, \"b\": \"x\"}\n{\"a\": 2, \"b\": \"y\"}\n"),
    ] {
        let file = Temp::new(name, text);
        let mut reader = file.reader();
        let mut texts = vec![text.to_owned()];
        let mut changes = vec![
            Change::RemoveRow { row: 0 },
            Change::AddRow,
            Change::AddRow,
            Change::RemoveRow { row: 1 },
            Change::Set { row: Some(0), column: 0, was: Cell::Number("2".into()), to: "7".into() },
        ];
        // JSON has no columns of its own.
        if name.ends_with("csv") {
            changes[2] = Change::AddColumn { name: "c".into() };
            changes[3] = set(None, 0, "first");
        }
        for (at, change) in changes.into_iter().enumerate() {
            let answer = reader.answer(&Ask::Change { change, stamp: reader.stamp.clone() });
            // A CSV file has numbers without a kind of their own.
            let answer = answer.unwrap_or_else(|why| panic!("{name}: {why}"));
            assert_eq!((&answer["undo"], &answer["redo"]), (&json!(at + 1), &json!(0)), "{name}");
            reader.answer(&Ask::Open { table: None }).unwrap();
            texts.push(fs::read_to_string(&file.0).unwrap());
        }
        for text in texts[..5].iter().rev() {
            reader.answer(&Ask::Travel { back: true }).unwrap();
            assert_eq!(&fs::read_to_string(&file.0).unwrap(), text, "{name}");
        }
        assert!(reader.answer(&Ask::Travel { back: true }).unwrap_err().contains("nothing to undo"));
        for (at, text) in texts[1..].iter().enumerate() {
            let answer = reader.answer(&Ask::Travel { back: false }).unwrap();
            assert_eq!((&answer["undo"], &answer["redo"]), (&json!(at + 1), &json!(4 - at)));
            assert_eq!(&fs::read_to_string(&file.0).unwrap(), text, "{name}");
        }
        // What an agent wrote elsewhere stays.
        reader.answer(&Ask::Travel { back: true }).unwrap();
        let theirs = fs::read_to_string(&file.0).unwrap() + "\n";
        fs::write(&file.0, &theirs).unwrap();
        reader.answer(&Ask::Travel { back: false }).unwrap();
        assert_eq!(fs::read_to_string(&file.0).unwrap(), texts[5].clone() + "\n", "{name}");
    }
}

#[test]
fn a_file_that_is_too_large_to_be_replaced_is_only_looked_at() {
    let file = Temp::new("a.csv", String::from("a,b\n") + &"1,2\n".repeat((WRITABLE / 4) as usize));
    assert_eq!(file.reader().answer(&Ask::Open { table: None }).unwrap()["changes"], false);
    assert!(file.change(Change::AddRow).unwrap_err().contains("larger than 8 MB"));
}

/// The page is tested against the same exchanges, in `web/data/data.test.js`.
#[test]
fn the_reader_answers_as_the_page_expects() {
    let example: Value = serde_json::from_str(include_str!("../../web/data/example.json")).unwrap();
    let states = example["states"].as_array().unwrap();
    let file = Temp::new(example["name"].as_str().unwrap(), states[0]["file"].as_str().unwrap());
    let mut reader = file.reader();
    for (at, state) in states.iter().enumerate() {
        assert_eq!(fs::read_to_string(&file.0).unwrap(), state["file"]);
        for exchange in state["answers"].as_array().unwrap() {
            let mut answer = reader.answer(&serde_json::from_value(exchange["ask"].clone()).unwrap()).unwrap();
            // The example counts what the file is, and the reader looks at its time.
            answer.as_object_mut().unwrap().entry("stamp").and_modify(|stamp| *stamp = json!((at + 1).to_string()));
            assert_eq!(answer, exchange["answer"], "{}", exchange["ask"]);
        }
        if !state["change"].is_null() {
            let mut change = state["change"].clone();
            change["stamp"] = json!(reader.stamp);
            reader.answer(&serde_json::from_value(change).unwrap()).unwrap();
        }
    }
}
