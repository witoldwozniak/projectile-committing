//! Alone in its process, because it measures the memory of all of it.
#![cfg(target_os = "linux")]

use std::fs::{self, File};
use std::io::{BufWriter, Write};

use editors::data::{Ask, Reader};
use serde_json::{Value, json};

fn most_memory() -> u64 {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with("VmHWM")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() * 1024
}

fn ask(ask: Value) -> Ask {
    serde_json::from_value(ask).unwrap()
}

/// Looking at a large file, its end and a chart of all of it, keeps nearly nothing of it in memory.
#[test]
fn a_large_file_is_never_in_memory() {
    let path = std::env::temp_dir().join(format!("editors-large-{}.csv", std::process::id()));
    let mut out = BufWriter::new(File::create(&path).unwrap());
    writeln!(out, "number,words").unwrap();
    let words = "some words ".repeat(20);
    (0..450_000).for_each(|at| writeln!(out, "{at},{words}").unwrap());
    out.flush().unwrap();
    // The program itself takes 2 to 3 MB for that, however large the file is. So the file has to be much larger than that.
    let size = fs::metadata(&path).unwrap().len();
    let before = most_memory();
    let mut reader = Reader::open(&path).unwrap();
    let last = reader.answer(&ask(json!({"ask": "rows", "table": "", "first": 449_999, "count": 5})));
    let chart = json!({"form": "line", "x": "number", "y": ["number"], "how": "mean"});
    let line = reader.answer(&ask(json!({"ask": "chart", "table": "", "chart": chart})));
    let used = most_memory() - before;
    fs::remove_file(&path).unwrap();
    assert_eq!(last.unwrap()["rows"][0][0], json!({"number": "449999"}));
    assert_eq!(line.unwrap()["points"].as_array().unwrap().len(), 400);
    assert!(used < size / 10, "{used} of {size}");
}
