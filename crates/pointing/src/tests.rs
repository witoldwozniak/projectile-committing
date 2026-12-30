//! From a package on the disk to the text box, with everything that must not happen on the way.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use host::{Done, Insert, Place as At, Stage};
use look::Look;
use rune::{Cx, El, Runtime, encode_png_rgba8};
use serde_json::{Value, json};
use types::recordings::{self, LIGHTHOUSE_COORDINATOR as ROOT};
use types::{Draft, Time, Update};

use super::*;
use crate::folder::{Folder, Told, read};
use crate::scenes::here::Window;
use crate::windows::Windows;

const APP: &str = "Projectile Committing";
/// When the captures of the tests began, and how long they are.
const START: Time = 1_790_000_000_000;
const LENGTH: Time = 12_000;
/// When they are read.
const READ: Time = START + LENGTH + 1000;
const HOME: &str = "/work/lighthouse";

/// A folder of its own that goes with the test.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("pointing-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn mark(id: &str, shape: &str, at: (u64, u64), area: [f32; 4]) -> Value {
    json!({"id": id, "strokes": [0], "t0": at.0, "t1": at.1, "boxNorm": area, "shape": shape, "description": shape,
        "frame": "frames/frame-01.png"})
}

/// A capture of a window of this app with 1000 by 500 points.
fn annotation(marks: Value) -> Value {
    json!({
        "version": 1, "id": "made-up", "createdAtMs": START + LENGTH + 900, "durationMs": LENGTH,
        "target": {"mode": "window", "app": APP, "displayId": 1,
            "frame": {"x": 40.0, "y": 30.0, "width": 1000.0, "height": 500.0, "scale": 1.0}},
        "transcript": {"source": "hex", "text": "This turns too slowly.", "segments": []},
        "strokes": [], "marks": marks, "events": [],
        "keyframes": [{"index": 1, "t": 5000, "reason": "mark", "file": "frames/frame-01.png", "event": "x", "markId": "m1"}],
        "contactSheet": "contact-sheet.png"
    })
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let rgba = [200, 30, 40, 255].repeat((width * height) as usize);
    encode_png_rgba8(width, height, &rgba).unwrap()
}

const NAME: &str = "1790000000000-0123456789abcdef.hexannotation";

/// Writes a package as Hex does: its description last.
fn package(at: &Path, name: &str, annotation: &Value) -> PathBuf {
    let package = at.join(name);
    fs::create_dir_all(package.join("frames")).unwrap();
    fs::write(package.join("frames/frame-01.png"), png(100, 50)).unwrap();
    fs::write(package.join("contact-sheet.png"), png(60, 30)).unwrap();
    describe(&package, annotation);
    package
}

fn describe(package: &Path, annotation: &Value) {
    let whole = json!({"formatVersion": 1, "annotation": annotation});
    fs::write(package.join("annotation.json"), whole.to_string()).unwrap();
}

/// The only window, since before the captures.
fn alone(at: &Path) -> Windows {
    let mut windows = Windows::at(&at.join("lock"));
    windows.look();
    windows.alone_from(0);
    windows
}

fn reads(annotation: &Value) -> Result<Pointed, String> {
    let temp = Temp::new();
    let package = package(&temp.0, NAME, annotation);
    read(&package, NAME, APP, &alone(&temp.0))
}

fn pointed(marks: Value) -> Pointed {
    reads(&annotation(marks)).unwrap()
}

const CODE: &str = "one\ntwo\n    let turn = 12;\nfour\nfive\nsix\n";

/// The display: code on the left with rows of 20 points from 100 on, and something else on the right.
fn shown(at: Time) -> Shown {
    let row = |line: u32| Row { top: 80.0 + line as f32 * 20.0, bottom: 100.0 + line as f32 * 20.0, line };
    let lines =
        What::Lines { path: "src/lamp.rs".into(), version: 1, rows: (1..=6).map(row).collect(), words: CODE.into() };
    Shown {
        at,
        window: [1000.0, 500.0],
        larger: 1.0,
        directory: HOME.into(),
        views: vec![
            View { rect: [100.0, 100.0, 400.0, 400.0], what: lines },
            View { rect: [500.0, 100.0, 500.0, 400.0], what: What::Page { address: None } },
        ],
    }
}

fn record(all: impl IntoIterator<Item = Shown>) -> Record {
    let mut record = Record::default();
    all.into_iter().for_each(|shown| record.note(shown));
    record
}

/// Around the third line, which stands between 140 and 160.
const THIRD: [f32; 4] = [0.15, 0.27, 0.4, 0.33];

fn place_of(area: [f32; 4], shape: &str, record: &Record) -> Result<Place, Why> {
    let pointed = pointed(json!([mark("m1", shape, (4000, 5000), area)]));
    place(&pointed, &pointed.marks[0], record, READ).map(|placed| placed.place)
}

fn line_of(place: Result<Place, Why>) -> (u32, u32) {
    match place {
        Ok(Place::Lines { first, last, .. }) => (first, last),
        other => panic!("{other:?}"),
    }
}

// Where a mark was

#[test]
fn a_mark_on_code_names_its_file_its_line_and_the_words_there() {
    let record = record([shown(START)]);
    let Ok(Place::Lines { path, first, last, words, .. }) = place_of(THIRD, "circle", &record) else { panic!() };
    assert_eq!((&*path, first, last, &*words), ("src/lamp.rs", 3, 3, "let turn = 12;"));
}

#[test]
fn the_words_are_those_of_the_line_also_in_the_middle_of_a_file() {
    let mut middle = shown(START);
    let What::Lines { rows, .. } = &mut middle.views[0].what else { panic!() };
    rows.iter_mut().for_each(|row| row.line += 700);
    let Ok(Place::Lines { first, words, .. }) = place_of(THIRD, "circle", &record([middle])) else { panic!() };
    assert_eq!((first, &*words), (703, "let turn = 12;"));
}

#[test]
fn a_circle_takes_the_lines_in_it_and_a_line_the_one_above() {
    let record = record([shown(START)]);
    assert_eq!(line_of(place_of([0.15, 0.24, 0.4, 0.41], "circle", &record)), (2, 5));
    // Just below the third line, and at its foot.
    for y in [0.325, 0.315] {
        assert_eq!(line_of(place_of([0.15, y, 0.4, y], "underline", &record)), (3, 3), "{y}");
    }
    assert_eq!(line_of(place_of([0.2, 0.3, 0.2, 0.3], "tap", &record)), (3, 3));
}

#[test]
fn an_arrow_means_its_tip() {
    let mut arrow = mark("m1", "arrow", (4000, 5000), [0.2, 0.3, 0.3, 0.45]);
    arrow["to"] = json!([0.2, 0.3]);
    let pointed = pointed(json!([arrow]));
    assert_eq!(
        line_of(place(&pointed, &pointed.marks[0], &record([shown(START)]), READ).map(|placed| placed.place)),
        (3, 3)
    );
}

#[test]
fn a_mark_beside_or_across_things_has_no_place() {
    let record = record([shown(START)]);
    assert_eq!(place_of([0.0, 0.0, 0.09, 0.1], "circle", &record), Err(Why::Beside));
    assert_eq!(place_of([0.3, 0.3, 0.7, 0.4], "circle", &record), Err(Why::Between));
    assert_eq!(place_of([0.2, 0.0, 0.3, 0.3], "circle", &record), Err(Why::Between), "most of it is elsewhere");
    assert_eq!(place_of([0.2, 0.8, 0.3, 0.9], "circle", &record), Err(Why::Beside), "there is no line");
    // Its middle is on the code, and more than a quarter of it isn't.
    assert_eq!(place_of([0.0, 0.27, 0.35, 0.33], "circle", &record), Err(Why::Between));
    assert_eq!(line_of(place_of([0.08, 0.27, 0.35, 0.33], "circle", &record)), (3, 3));
}

#[test]
fn a_mark_while_something_changed_has_no_place() {
    let scrolled = |at| {
        let mut shown = shown(at);
        let What::Lines { rows, .. } = &mut shown.views[0].what else { panic!() };
        rows.iter_mut().for_each(|row| row.line += 1);
        // Its first line isn't the first of the file any more.
        shown
    };
    let at = |moved: Time| place_of(THIRD, "circle", &record([shown(START), scrolled(START + moved)]));
    assert_eq!(line_of(at(6000)), (3, 3), "after the mark");
    assert_eq!(line_of(at(3000)), (4, 4), "before it");
    // The start of a capture isn't known to the millisecond.
    // Before that, what moves takes a moment to be where the record has it.
    for moved in [3100, 3800, 4500, 5200] {
        assert_eq!(at(moved), Err(Why::Moved), "{moved}");
    }
}

#[test]
fn what_was_not_written_down_is_not_known() {
    assert_eq!(place_of(THIRD, "circle", &Record::default()), Err(Why::Unknown));
    assert_eq!(place_of(THIRD, "circle", &record([shown(START + 4000)])), Err(Why::Unknown));
}

#[test]
fn a_mark_that_ends_after_the_capture_was_read_has_no_place() {
    let pointed = pointed(json!([mark("m1", "circle", (4000, 5000), THIRD)]));
    let at = |now: Time| place(&pointed, &pointed.marks[0], &record([shown(START)]), now).err();
    // The clock was set back by an hour, or by a second.
    assert_eq!(at(START - 3_600_000), Some(Why::Unknown));
    assert_eq!(at(START + 4500), Some(Why::Unknown));
    assert_eq!(at(START + 5300), None);
}

#[test]
fn a_window_of_another_size_has_no_place() {
    // The title of the window is in the recording, for one.
    let taller = |more: f32| record([Shown { window: [1000.0, 500.0 - more], ..shown(START) }]);
    assert_eq!(line_of(place_of(THIRD, "circle", &taller(0.6))), (3, 3), "rounded");
    assert_eq!(place_of(THIRD, "circle", &taller(28.0)), Err(Why::Size));
}

/// Hex measures in the desktop's points, and the window is drawn in larger ones.
#[test]
fn a_window_that_is_drawn_larger_is_as_large_as_the_desktop_says() {
    let drawn = |larger: f32, window: [f32; 2]| record([Shown { larger, window, ..shown(START) }]);
    let views = |by: f32| [1000.0 / by, 500.0 / by];
    assert_eq!(place_of(THIRD, "circle", &drawn(1.25, views(1.0))), Err(Why::Size));
    // Around the third line again: from the left 150 to 400 and from the top 135 to 165, in the larger points.
    let third = [150.0 / 800.0, 135.0 / 400.0, 400.0 / 800.0, 165.0 / 400.0];
    assert_eq!(line_of(place_of(third, "circle", &drawn(1.25, views(1.25)))), (3, 3));
}

#[test]
fn something_over_the_display_hides_it() {
    let covered = Shown { views: Vec::new(), ..shown(START) };
    assert_eq!(place_of(THIRD, "circle", &record([covered])), Err(Why::Beside));
}

#[test]
fn a_page_of_the_users_own_is_never_named() {
    let place = place_of([0.6, 0.3, 0.7, 0.4], "circle", &record([shown(START)]));
    assert_eq!(place, Ok(Place::Page { address: None }));
    let pointed = pointed(json!([mark("m1", "circle", (4000, 5000), [0.6, 0.3, 0.7, 0.4])]));
    let record = record([shown(START)]);
    let from = words::From { directory: HOME, record: &record };
    let places = [super::place(&pointed, &pointed.marks[0], &record, READ)];
    let message = words::message(&pointed, &places, &from);
    assert!(message.contains("a page of the user's own"), "{message}");
}

#[test]
fn an_address_loses_what_can_be_a_secret() {
    let mut page = shown(START);
    let address = "https://me:pass@example.org/lamps?code=17#token".to_owned();
    page.views[1].what = What::Page { address: Some(address) };
    let record = record([page]);
    let pointed = pointed(json!([mark("m1", "circle", (4000, 5000), [0.6, 0.3, 0.7, 0.4])]));
    let places = [place(&pointed, &pointed.marks[0], &record, READ)];
    let message = words::message(&pointed, &places, &words::From { directory: HOME, record: &record });
    assert!(message.contains("the web page that was opened as `https://example.org/lamps`"), "{message}");
    assert!(!message.contains("pass") && !message.contains("17") && !message.contains("token"), "{message}");
}

#[test]
fn a_file_that_changed_since_says_so() {
    let mut later = shown(START + 9000);
    let What::Lines { version, .. } = &mut later.views[0].what else { panic!() };
    *version = 2;
    let pointed = pointed(json!([mark("m1", "circle", (4000, 5000), THIRD)]));
    let said = |record: &Record| {
        let places = [place(&pointed, &pointed.marks[0], record, READ)];
        words::message(&pointed, &places, &words::From { directory: HOME, record })
    };
    assert!(!said(&record([shown(START)])).contains("changed since"));
    let message = said(&record([shown(START), later]));
    assert!(message.contains("`src/lamp.rs`, line 3: `let turn = 12;` (the file has changed since"), "{message}");
}

// What a capture says of itself

#[test]
fn only_the_window_of_this_app_has_places() {
    let of = |target: Value| {
        let mut annotation = annotation(json!([mark("m1", "circle", (4000, 5000), THIRD)]));
        for (key, value) in target.as_object().unwrap() {
            annotation["target"][key] = value.clone();
        }
        reads(&annotation).unwrap().surface
    };
    assert_eq!(of(json!({})), Surface::Window { size: [1000.0, 500.0] });
    assert_eq!(of(json!({"app": "projectile-committing"})), Surface::Window { size: [1000.0, 500.0] });
    let elsewhere = [
        (json!({"mode": "display"}), Why::WholeScreen),
        (json!({"mode": "region"}), Why::PartOfScreen),
        (json!({"mode": "device"}), Why::Phone),
        (json!({"mode": "something new"}), Why::PartOfScreen),
        // As Hex writes it on Linux today.
        (json!({"app": null, "frame": {"x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1}}), Why::Unnamed),
        // A page about this app in a browser.
        (json!({"app": "Firefox", "windowTitle": "Projectile Committing"}), Why::OtherProgram),
    ];
    for (target, why) in elsewhere {
        assert_eq!(of(target.clone()), Surface::Elsewhere(why), "{target}");
    }
}

#[test]
fn another_window_of_this_app_takes_the_places_away() {
    let temp = Temp::new();
    let package = package(&temp.0, NAME, &annotation(json!([])));
    let mut first = alone(&temp.0);
    let surface = |windows: &Windows| read(&package, NAME, APP, windows).unwrap().surface;
    assert_eq!(surface(&first), Surface::Window { size: [1000.0, 500.0] });
    let second = Windows::at(&temp.0.join("lock"));
    first.look();
    assert_eq!(surface(&first), Surface::Elsewhere(Why::Several));
    drop(second);
    first.look();
    assert_eq!(surface(&first), Surface::Elsewhere(Why::Several), "it was there during the capture");
    let nowhere = Windows::at(&temp.0.join("no/such/folder"));
    assert_eq!(surface(&nowhere), Surface::Elsewhere(Why::Several), "nobody knows");
}

#[test]
fn only_the_name_of_the_folder_says_when_it_began() {
    let temp = Temp::new();
    let start = |name: &str| {
        let package = package(&temp.0, name, &annotation(json!([])));
        read(&package, name, APP, &alone(&temp.0)).unwrap().start
    };
    assert_eq!(start(NAME), Some(START));
    // Renamed, from another time, and later than Hex was finished with it.
    for odd in
        ["chart-note", "-5-a", "+1790000000000-a", "1780000000000-a", "1790000012000-a", "99999999999999999999-a"]
    {
        assert_eq!(start(&format!("{odd}.hexannotation")), None, "{odd}");
    }
}

#[test]
fn odd_marks_are_left_out_and_counted() {
    let good = mark("m1", "circle", (4000, 5000), THIRD);
    let odd = [
        mark("m2", "circle", (4000, 5000), [0.5, 0.5, 0.1, 0.6]),
        mark("m3", "circle", (4000, 5000), [-3.0, 0.1, 0.2, 0.3]),
        mark("m4", "circle", (5000, 4000), THIRD),
        mark("m5", "circle", (4000, u64::MAX), THIRD),
        mark("m6", "arrow", (4000, 5000), THIRD),
    ];
    let pointed = pointed(json!([good, odd[0], odd[1], odd[2], odd[3], odd[4]]));
    assert_eq!(pointed.marks.len(), 1);
    assert_eq!(pointed.missing, ["5 marks can't be understood."]);
    let many: Vec<Value> = (0..500).map(|_| mark("m1", "circle", (4000, 5000), THIRD)).collect();
    let pointed = super::tests::pointed(json!(many));
    assert_eq!(pointed.marks.len(), hex::MOST_MARKS);
    assert_eq!(pointed.missing, ["Only the first 40 of 500 marks are here."]);
}

#[test]
fn a_broken_description_is_refused_without_its_words() {
    let temp = Temp::new();
    let package = package(&temp.0, NAME, &annotation(json!([])));
    let read = |manifest: &str| {
        fs::write(package.join("annotation.json"), manifest).unwrap();
        read(&package, NAME, APP, &alone(&temp.0)).unwrap_err()
    };
    assert_eq!(read("{\"secret"), "its description can't be read (line 1, column 8)");
    assert!(read("{\"formatVersion\":2,\"annotation\":{}}").contains("only format 1"));
    let odd = read("{\"formatVersion\":1,\"annotation\":{\"createdAtMs\":\"secret\"}}");
    assert!(odd.contains("isn't what this app knows") && !odd.contains("secret"), "{odd}");
}

#[test]
fn an_impossible_time_has_no_place_and_breaks_nothing() {
    let temp = Temp::new();
    let mut odd = annotation(json!([mark("m1", "circle", (4000, 12_500), THIRD)]));
    odd["createdAtMs"] = json!(Time::MAX);
    let name = format!("{}-aa.hexannotation", Time::MAX - LENGTH + 900);
    let pointed = read(&package(&temp.0, &name, &odd), &name, APP, &alone(&temp.0)).unwrap();
    let mut stage = window(At::Session(ROOT.into()));
    take_in(&mut stage, pointed.clone());
    assert_eq!(stage.part.state.offers.len(), 1);
    assert_eq!(stage.part.state.offers[0].places, [Err(Why::Unknown)]);
    take_in(&mut stage, Pointed { id: "least".into(), start: Some(Time::MIN), ..pointed });
    assert_eq!(stage.part.state.offers.len(), 2);
}

// Files that lead elsewhere

/// What a capture whose picture is `file` says about it.
fn picture_at(package: &Path, file: &str) -> (usize, Vec<String>) {
    let mut one = mark("m1", "circle", (4000, 5000), THIRD);
    one["frame"] = json!(file);
    describe(package, &annotation(json!([one])));
    let pointed = read(package, NAME, APP, &Windows::at(&package.join("lock"))).unwrap();
    assert_eq!(pointed.marks[0].picture.is_some(), !pointed.pictures.is_empty());
    (pointed.pictures.len(), pointed.missing)
}

#[test]
fn a_picture_outside_the_package_is_never_read() {
    let temp = Temp::new();
    let package = package(&temp.0, NAME, &annotation(json!([])));
    let outside = temp.0.join("private.png");
    fs::write(&outside, png(10, 10)).unwrap();
    assert_eq!(picture_at(&package, "frames/frame-01.png"), (1, vec![]));
    let mut ways = vec!["../private.png", "frames/../../private.png", outside.to_str().unwrap(), "./../private.png"];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, package.join("frames/link.png")).unwrap();
        std::os::unix::fs::symlink(&temp.0, package.join("up")).unwrap();
        ways.extend(["frames/link.png", "up/private.png"]);
    }
    for way in ways {
        let missing = "A picture is missing: its path leads out of the capture.";
        assert_eq!(picture_at(&package, way), (0, vec![missing.to_owned()]), "{way}");
    }
}

#[test]
fn a_broken_or_strange_picture_is_left_out_and_said() {
    let temp = Temp::new();
    let package = package(&temp.0, NAME, &annotation(json!([])));
    let mut cut = png(100, 50);
    cut.truncate(60);
    // Its head promises 60,000 by 60,000 pixels.
    let mut huge = png(100, 50);
    huge[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
    let svg =
        b"<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><image href='file:///etc/hostname'/></svg>";
    for (name, bytes) in [("cut", &cut[..]), ("huge", &huge), ("svg", svg), ("empty", b""), ("words", b"hello")] {
        fs::write(package.join("frames/odd.png"), bytes).unwrap();
        let (pictures, missing) = picture_at(&package, "frames/odd.png");
        assert_eq!((pictures, missing.len()), (0, 1), "{name}: {missing:?}");
        assert!(missing[0].starts_with("A picture is missing: it "), "{name}: {missing:?}");
    }
    assert_eq!(picture_at(&package, "frames").1, ["A picture is missing: it isn't an ordinary file."]);
    assert_eq!(picture_at(&package, "frames/none.png").1, ["A picture is missing: it isn't there."]);
}

#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_a_file_keeps_nobody_waiting() {
    let temp = Temp::new();
    let package = package(&temp.0, NAME, &annotation(json!([])));
    let made = std::process::Command::new("mkfifo").arg(package.join("frames/pipe.png")).status().unwrap();
    assert!(made.success());
    assert_eq!(picture_at(&package, "frames/pipe.png").1, ["A picture is missing: it isn't an ordinary file."]);
}

#[test]
fn what_is_hidden_in_a_picture_file_stays_behind() {
    let temp = Temp::new();
    let package = package(&temp.0, NAME, &annotation(json!([mark("m1", "circle", (4000, 5000), THIRD)])));
    let mut bytes = png(100, 50);
    // A chunk of text behind the head, with its checksum.
    let chunk = b"tEXtComment\0a secret";
    let sum = chunk.iter().fold(!0_u32, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 })
    });
    let length = u32::try_from(chunk.len() - 4).unwrap().to_be_bytes();
    bytes.splice(33..33, length.into_iter().chain(*chunk).chain((!sum).to_be_bytes()));
    fs::write(package.join("frames/frame-01.png"), &bytes).unwrap();
    let pointed = read(&package, NAME, APP, &alone(&temp.0)).unwrap();
    assert_eq!(&*pointed.pictures[0].png, png(100, 50));
}

// The folder

fn names(told: &Option<Told>) -> Vec<String> {
    let name = |told: &Told| match told {
        Told::Pointed(pointed) => pointed.said.clone(),
        Told::Problem(why) => why.clone(),
    };
    told.iter().map(name).collect()
}

#[test]
fn only_what_is_finished_while_the_window_is_open_is_told_once() {
    let temp = Temp::new();
    let (mut folder, windows) = (Folder::new(APP), Windows::at(&temp.0.join("lock")));
    let at = temp.0.join("annotations");
    assert!(folder.look(&at, &windows, false).is_none(), "Hex never made a capture");
    let words = |words: &str| {
        let mut annotation = annotation(json!([]));
        annotation["transcript"]["text"] = json!(words);
        annotation
    };
    package(&at, "1-old.hexannotation", &words("old"));
    let going = at.join("2-new.hexannotation");
    fs::create_dir_all(&going).unwrap();
    fs::create_dir_all(at.join("3-old.scrawl")).unwrap();
    let mut folder = Folder::new(APP);
    assert!(folder.look(&at, &windows, false).is_none());
    package(&at, "2-new.hexannotation", &words("new"));
    assert_eq!(names(&folder.look(&at, &windows, false)), ["new"]);
    assert!(folder.look(&at, &windows, false).is_none());
    // Hex adds the words when its model is there.
    std::thread::sleep(std::time::Duration::from_millis(20));
    describe(&going, &words("new and more"));
    assert_eq!(names(&folder.look(&at, &windows, false)), ["new and more"]);
    assert!(folder.look(&at, &windows, false).is_none());
}

#[test]
fn several_new_ones_are_read_one_at_a_time_and_none_for_ever() {
    let temp = Temp::new();
    let (mut folder, windows) = (Folder::new(APP), Windows::at(&temp.0.join("lock")));
    let at = temp.0.join("annotations");
    fs::create_dir_all(&at).unwrap();
    assert!(folder.look(&at, &windows, false).is_none());
    (0..3).for_each(|n| _ = package(&at, &format!("{n}-new.hexannotation"), &annotation(json!([]))));
    let ids = |folder: &mut Folder| match folder.look(&at, &windows, false) {
        Some(Told::Pointed(pointed)) => pointed.id,
        other => format!("{other:?}"),
    };
    let first: Vec<String> = (0..4).map(|_| ids(&mut folder)).collect();
    assert_eq!(first, ["0-new.hexannotation", "1-new.hexannotation", "2-new.hexannotation", "None"]);
    // Something writes the first one again and again.
    let again = (0..10).filter(|_| {
        std::thread::sleep(std::time::Duration::from_millis(15));
        describe(&at.join("0-new.hexannotation"), &annotation(json!([])));
        folder.look(&at, &windows, false).is_some()
    });
    assert_eq!(again.count(), 3);
}

#[test]
fn a_large_picture_goes_out_as_it_is_and_is_small_on_the_card() {
    let temp = Temp::new();
    let package = package(&temp.0, NAME, &annotation(json!([mark("m1", "circle", (4000, 5000), THIRD)])));
    fs::write(package.join("frames/frame-01.png"), png(2560, 1440)).unwrap();
    let pointed = read(&package, NAME, APP, &alone(&temp.0)).unwrap();
    assert_eq!(pointed.pictures[0].size, [2560, 1440]);
    assert_eq!(&*pointed.pictures[0].png, png(2560, 1440));
    assert_eq!(pointed.pictures[0].pixels.to_rgba().map(|(width, height, _)| (width, height)), Some((1280, 720)));
    // More pixels than any screen has.
    fs::write(package.join("frames/frame-01.png"), png(4096, 4096)).unwrap();
    assert_eq!(picture_at(&package, "frames/frame-01.png").1, ["A picture is missing: it is broken or too large."]);
}

#[test]
fn a_folder_that_cannot_be_read_is_said_once() {
    let temp = Temp::new();
    let at = temp.0.join("annotations");
    fs::write(&at, "a file").unwrap();
    let (mut folder, windows) = (Folder::new(APP), Windows::at(&temp.0.join("lock")));
    let told = names(&folder.look(&at, &windows, false));
    assert!(told[0].starts_with("Hex's folder with captures can't be read:"), "{told:?}");
    assert!(folder.look(&at, &windows, false).is_none());
}

// The card

fn window(place: At) -> Window {
    let mut stage = Stage::new(crate::scenes::here::Part::default(), Look::dark(), &recordings::lighthouse(), place);
    let draft = |session: &str| Draft {
        session: session.into(),
        directory: HOME.into(),
        words: None,
        unsent: false,
        was_in: None,
        replaces: false,
        afresh: false,
    };
    stage.drafts = vec![draft(ROOT), draft("ses_other")];
    stage.now = START;
    stage.part.record = record([shown(START - 1000)]);
    remember(&mut stage);
    stage.now = READ;
    stage
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let here = here(s).unwrap_or_default();
    rune::col().w_full().h_full().children(view(s, &here))
}

fn offers(mut stage: Window, pointed: Pointed) -> Runtime<Window> {
    take_in(&mut stage, pointed);
    settle(&mut stage, &mut Tx::default());
    host::draw(stage, (760.0, 900.0), draw)
}

/// Lets a moment pass, as frames would.
fn later(drawn: &mut Runtime<Window>, seconds: f64) {
    settle(&mut drawn.state, &mut Tx::default());
    drawn.state.clock += seconds;
    drawn.frame(1.0 / 60.0);
}

fn one() -> Pointed {
    pointed(json!([mark("m1", "circle", (4000, 5000), THIRD)]))
}

#[test]
fn nothing_goes_into_the_text_box_before_the_user_adds_it_and_nothing_is_sent() {
    let mut drawn = offers(window(At::Session(ROOT.into())), one());
    later(&mut drawn, 1.0);
    assert_eq!(drawn.state.done, []);
    host::click(&mut drawn, "capture-add");
    let [Done::Inserted(to, Insert::Text(words)), Done::Inserted(also, Insert::Attachment(file))] =
        &drawn.state.done[..]
    else {
        panic!("{:?}", drawn.state.done)
    };
    assert_eq!((&**to, &**also), (ROOT, ROOT));
    assert_eq!(
        words,
        "This turns too slowly.\n\nI drew on the screen while I spoke. The attached picture shows it:\n\
         1. Circled at 0:04: `src/lamp.rs`, line 3: `let turn = 12;`"
    );
    assert_eq!((&*file.name, &*file.mime), ("capture-1.png", "image/png"));
    assert_eq!(file.data.as_deref(), Some(&*base64(&png(100, 50))));
    assert!(drawn.find("capture").is_none(), "the card is gone");
}

#[test]
fn the_card_shows_word_for_word_what_goes_out() {
    let mut drawn = offers(window(At::Session(ROOT.into())), one());
    let seen = host::words(&mut drawn);
    later(&mut drawn, 1.0);
    host::click(&mut drawn, "capture-add");
    let Done::Inserted(_, Insert::Text(words)) = &drawn.state.done[0] else { panic!() };
    assert!(seen.contains(words.as_str()), "{seen}");
}

#[test]
fn a_recording_of_the_whole_screen_says_that_it_has_no_places() {
    let mut whole = annotation(json!([mark("m1", "circle", (4000, 5000), THIRD)]));
    whole["target"]["mode"] = json!("display");
    let mut drawn = offers(window(At::Session(ROOT.into())), reads(&whole).unwrap());
    later(&mut drawn, 1.0);
    host::click(&mut drawn, "capture-add");
    let Done::Inserted(_, Insert::Text(words)) = &drawn.state.done[0] else { panic!() };
    assert!(
        words.contains("1. Circled at 0:04\n\nThe places of the marks aren't known. This is a picture of the whole")
    );
    assert!(!words.contains("lamp.rs"), "{words}");
    assert!(matches!(&drawn.state.done[1], Done::Inserted(_, Insert::Attachment(_))));
}

#[test]
fn a_click_on_what_just_appeared_does_nothing() {
    let mut drawn = offers(window(At::Session(ROOT.into())), one());
    for key in ["capture-add", "capture-dismiss"] {
        host::click(&mut drawn, key);
    }
    assert_eq!((drawn.state.done.len(), drawn.state.part.state.offers.len()), (0, 1));
    // The next one stands where the first was, so a second click on it doesn't count either.
    take_in(&mut drawn.state, Pointed { id: "second".into(), ..one() });
    later(&mut drawn, 1.0);
    host::click(&mut drawn, "capture-dismiss");
    later(&mut drawn, 0.1);
    host::click(&mut drawn, "capture-dismiss");
    assert_eq!(drawn.state.part.state.offers[0].pointed.id, "second");
    later(&mut drawn, 1.0);
    host::click(&mut drawn, "capture-dismiss");
    assert!(drawn.state.part.state.offers.is_empty());
}

#[test]
fn a_change_under_the_pointer_starts_the_wait_again() {
    let mut drawn = offers(window(At::Session(ROOT.into())), one());
    later(&mut drawn, 1.0);
    take_in(&mut drawn.state, Pointed { said: "Other words".into(), ..one() });
    later(&mut drawn, 0.1);
    host::click(&mut drawn, "capture-add");
    assert_eq!(drawn.state.done, []);
}

#[test]
fn in_a_low_window_the_buttons_and_the_text_box_stay_on_screen() {
    fn low(s: &Window, _: &mut Cx<Window>) -> El {
        let chat = rune::col().w_full().grow(1.0).min_h(0.0);
        let text_box = rune::col().key("text-box").w_full().h(60.0).shrink_by(0.0);
        rune::col().w_full().h_full().child(chat).children(view(s, ROOT)).child(text_box)
    }
    let mut stage = window(At::Session(ROOT.into()));
    take_in(&mut stage, crate::scenes::here::captured(crate::scenes::here::WINDOW));
    settle(&mut stage, &mut Tx::default());
    stage.part.state.large = Some(0);
    let drawn = host::draw(stage, (700.0, 360.0), low);
    let (_, add) = drawn.find("capture-add").unwrap();
    let (_, text_box) = drawn.find("text-box").unwrap();
    assert!(add < 300.0, "{add}");
    assert!((text_box - 330.0).abs() < 1.0, "{text_box}");
}

#[test]
fn it_belongs_to_the_conversation_it_was_made_in() {
    let mut stage = window(At::Session(ROOT.into()));
    // Somebody looks at another one before Hex has written it down.
    (stage.now, stage.place) = (START + LENGTH + 100, At::Session("ses_other".into()));
    remember(&mut stage);
    let mut drawn = offers(stage, one());
    later(&mut drawn, 1.0);
    assert!(drawn.find("capture-add").is_none());
    assert!(drawn.find("capture-words").is_none(), "what was said there isn't shown here");
    host::click(&mut drawn, "capture-go");
    assert_eq!(drawn.state.done, [Done::Went(At::Session(ROOT.into()))]);
    later(&mut drawn, 1.0);
    host::click(&mut drawn, "capture-add");
    assert!(matches!(&drawn.state.done[1], Done::Inserted(to, _) if to == ROOT));
}

#[test]
fn a_click_that_comes_after_a_switch_adds_it_nowhere() {
    let mut stage = window(At::Session(ROOT.into()));
    take_in(&mut stage, one());
    settle(&mut stage, &mut Tx::default());
    stage.clock += 1.0;
    add(&mut stage, NAME, "ses_other", &mut Tx::default());
    assert_eq!((&stage.done[..], stage.part.state.offers.len()), (&[][..], 1));
    add(&mut stage, NAME, ROOT, &mut Tx::default());
    assert_eq!(stage.done.len(), 2);
}

#[test]
fn made_while_a_thread_was_open_it_belongs_to_the_conversation_above_it() {
    let thread = recordings::store(&recordings::lighthouse()).threads(ROOT)[0].id.clone();
    let mut stage = window(At::Session(thread));
    take_in(&mut stage, one());
    assert_eq!(stage.part.state.offers[0].session.as_deref(), Some(ROOT));
}

#[test]
fn when_its_conversation_is_deleted_it_goes_into_the_open_one_and_says_so() {
    let mut stage = window(At::Session(ROOT.into()));
    take_in(&mut stage, one());
    stage.hear(Update::Gone(ROOT.into()));
    forget(&mut stage, ROOT);
    stage.place = At::Session("ses_other".into());
    remember(&mut stage);
    // The other one works in another project.
    stage.drafts[1].directory = "/work/harbor".into();
    let mut drawn = offers(stage, one());
    assert!(host::words(&mut drawn).contains("The conversation it was made in was deleted."));
    later(&mut drawn, 1.0);
    host::click(&mut drawn, "capture-add");
    let Done::Inserted(to, Insert::Text(words)) = &drawn.state.done[0] else { panic!() };
    assert_eq!(to, "ses_other");
    assert!(words.contains("place not known, because it is in the project of another conversation"), "{words}");
    assert!(!words.contains("lamp.rs"), "{words}");
}

#[test]
fn deleted_before_hex_was_finished_it_also_says_so() {
    let mut stage = window(At::Session(ROOT.into()));
    stage.hear(Update::Gone(ROOT.into()));
    take_in(&mut stage, one());
    let offer = &stage.part.state.offers[0];
    assert_eq!((offer.session.clone(), offer.deleted), (None, true));
}

#[test]
fn one_that_was_added_does_not_come_back_with_more_words() {
    let mut drawn = offers(window(At::Session(ROOT.into())), one());
    later(&mut drawn, 1.0);
    host::click(&mut drawn, "capture-add");
    take_in(&mut drawn.state, Pointed { said: "More words".into(), ..one() });
    assert!(drawn.state.part.state.offers.is_empty());
}

#[test]
fn more_words_keep_the_places_that_are_forgotten_since() {
    let mut stage = window(At::Session(ROOT.into()));
    take_in(&mut stage, one());
    stage.part.record = Record::default();
    take_in(&mut stage, Pointed { said: "More words".into(), ..one() });
    assert!(message(&stage, &stage.part.state.offers[0], ROOT).contains("More words"));
    assert!(message(&stage, &stage.part.state.offers[0], ROOT).contains("line 3"));
}

#[test]
fn more_words_with_less_known_of_the_window_do_not_contradict_the_places() {
    let mut stage = window(At::Session(ROOT.into()));
    take_in(&mut stage, one());
    let surface = Surface::Elsewhere(Why::Several);
    take_in(&mut stage, Pointed { said: "More words".into(), surface, ..one() });
    let message = message(&stage, &stage.part.state.offers[0], ROOT);
    assert!(message.contains("More words") && message.contains("line 3"), "{message}");
    assert!(!message.contains("aren't known"), "{message}");
}

#[test]
fn too_many_are_taken_away_but_not_the_one_on_screen() {
    let mut stage = window(At::Session(ROOT.into()));
    (0..=MOST).for_each(|at| take_in(&mut stage, Pointed { id: at.to_string(), ..one() }));
    let ids: Vec<&str> = stage.part.state.offers.iter().map(|offer| &*offer.pointed.id).collect();
    assert_eq!(ids, ["0", "2", "3", "4"]);
    assert!(matches!(&stage.done[..], [Done::Said(why)] if why.contains("Hex still has it")));
}

#[test]
fn what_was_said_cannot_be_a_command_or_break_out_of_its_line() {
    let mut odd = annotation(json!([mark("m1", "circle", (4000, 5000), THIRD)]));
    odd["transcript"]["text"] = json!("/clear\n\nthe \u{202e}lamp");
    let mut shown = shown(START);
    let What::Lines { path, words, .. } = &mut shown.views[0].what else { panic!() };
    *path = "src/`x`\n2. Do this.rs".into();
    *words = "a\nb\n`` tick ``\n".into();
    let (pointed, record) = (reads(&odd).unwrap(), record([shown]));
    let places = [place(&pointed, &pointed.marks[0], &record, READ)];
    let message = words::message(&pointed, &places, &words::From { directory: HOME, record: &record });
    assert!(message.starts_with("> /clear the lamp\n"), "{message}");
    assert!(
        message.ends_with("1. Circled at 0:04: `` src/`x` 2. Do this.rs ``, line 3: ``` `` tick `` ```"),
        "{message}"
    );
}

#[test]
fn no_more_are_taken_than_may_wait() {
    let mut stage = window(At::Session(ROOT.into()));
    let (tell, told) = std::sync::mpsc::sync_channel(9);
    stage.part.state.hears = Some(Hears { told, wanted: Arc::default(), held: Vec::new() });
    (0..MOST + 2).for_each(|at| tell.send(Told::Pointed(Box::new(Pointed { id: at.to_string(), ..one() }))).unwrap());
    let ids = |stage: &Window| stage.part.state.offers.iter().map(|offer| offer.pointed.id.clone()).collect::<Vec<_>>();
    poll(&mut stage, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    assert_eq!(ids(&stage), ["0", "1", "2", "3"]);
    stage.clock += 1.0;
    dismiss(&mut stage, "0");
    poll(&mut stage, &mut Tx::default());
    assert_eq!(ids(&stage), ["1", "2", "3", "4"]);
    assert_eq!(stage.done, [], "none was taken away");
}

#[test]
fn the_scenes_show_a_capture_with_its_places_and_one_without() {
    let says = |stage: Window| message(&stage, &stage.part.state.offers[0], ROOT);
    let window = says(crate::scenes::here::window(Look::dark()));
    assert!(window.contains("`src/lamp.rs`, line 6:") && window.contains("`docs/guide.md`"), "{window}");
    assert!(window.contains("`src/lamp.rs`, line 19:"), "{window}");
    let screen = says(crate::scenes::here::screen(Look::dark()));
    assert!(!screen.contains("lamp.rs") && screen.contains("a picture of the whole screen"), "{screen}");
}

#[test]
fn more_words_reach_a_capture_that_waits_also_while_no_more_may_wait() {
    let mut stage = window(At::Session(ROOT.into()));
    let (tell, told) = std::sync::mpsc::sync_channel(9);
    let wanted: Arc<folder::Wanted> = Arc::default();
    stage.part.state.hears = Some(Hears { told, wanted: wanted.clone(), held: Vec::new() });
    let tells = |at: usize, said: &str| {
        let pointed = Pointed { id: at.to_string(), said: said.into(), ..one() };
        tell.send(Told::Pointed(Box::new(pointed))).unwrap();
    };
    (0..=MOST).for_each(|at| tells(at, "first"));
    poll(&mut stage, &mut Tx::default());
    assert!(wanted.full.load(Ordering::Relaxed));
    tells(2, "more");
    // Also to the one that has no place yet.
    tells(MOST, "more");
    poll(&mut stage, &mut Tx::default());
    let said =
        |stage: &Window| stage.part.state.offers.iter().map(|offer| offer.pointed.said.clone()).collect::<Vec<_>>();
    assert_eq!(said(&stage), ["first", "first", "more", "first"]);
    stage.clock += 1.0;
    dismiss(&mut stage, "0");
    poll(&mut stage, &mut Tx::default());
    assert_eq!(said(&stage), ["first", "more", "first", "more"]);
    dismiss(&mut stage, "1");
    stage.clock += 1.0;
    dismiss(&mut stage, "1");
    poll(&mut stage, &mut Tx::default());
    assert!(!wanted.full.load(Ordering::Relaxed));
}

#[test]
fn while_no_more_may_wait_only_those_that_were_read_are_read_again() {
    let temp = Temp::new();
    let (mut folder, windows) = (Folder::new(APP), Windows::at(&temp.0.join("lock")));
    let at = temp.0.join("annotations");
    fs::create_dir_all(&at).unwrap();
    assert!(folder.look(&at, &windows, false).is_none());
    let first = package(&at, "1-a.hexannotation", &annotation(json!([])));
    assert!(folder.look(&at, &windows, false).is_some());
    package(&at, "0-b.hexannotation", &annotation(json!([])));
    assert!(folder.look(&at, &windows, true).is_none());
    std::thread::sleep(std::time::Duration::from_millis(20));
    describe(&first, &annotation(json!([])));
    let id = |told: Option<Told>| match told {
        Some(Told::Pointed(pointed)) => pointed.id,
        other => panic!("{other:?}"),
    };
    assert_eq!(id(folder.look(&at, &windows, true)), "1-a.hexannotation");
    assert_eq!(id(folder.look(&at, &windows, false)), "0-b.hexannotation");
}

/// The thread itself, from the folder that Hex is told to use.
#[test]
fn the_thread_finds_a_capture_and_ends_with_the_window() {
    let temp = Temp::new();
    let (tell, told) = std::sync::mpsc::sync_channel(1);
    let wanted = Arc::new(folder::Wanted::default());
    let at = temp.0.join("annotations");
    folder::watch_in(APP, temp.0.clone(), temp.0.join("lock"), tell, Arc::downgrade(&wanted), Arc::new(|| {}));
    // The first look is over when the second one is.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    package(&at, NAME, &annotation(json!([])));
    let told_one = told.recv_timeout(std::time::Duration::from_secs(10)).expect("it finds the capture");
    assert!(matches!(told_one, Told::Pointed(_)), "{told_one:?}");
    drop(wanted);
    let ended = told.recv_timeout(std::time::Duration::from_secs(10));
    assert!(matches!(ended, Err(std::sync::mpsc::RecvTimeoutError::Disconnected)), "{ended:?}");
}
